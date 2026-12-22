use azsync_engine::{Replica, Error, Result, digest, provider::{Provider,LocalFolder}};
use std::{fs, path::PathBuf, sync::{Arc,Barrier}, cell::RefCell};

const SCOPE: &str = "vault/minecraft/server/locations";
const KEY: [u8;32] = [42;32]; // disposable fixtures only
struct Lab(PathBuf);
impl Lab {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("azsync-engine-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("cloud")).unwrap();
        Self(root)
    }
    fn device(&self, name: &str) -> Replica {
        Replica::open(&self.0.join(name),SCOPE,&KEY).unwrap()
    }
    fn folder(&self) -> LocalFolder { LocalFolder::open(&self.0.join("cloud")).unwrap() }
}
impl Drop for Lab {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn offline_fork_merge_restore_and_tombstone() -> Result<()> {
    let lab = Lab::new();
    let cloud = lab.folder();
    let mut a = lab.device("a");
    let mut b = lab.device("b");
    let mut c = lab.device("c");
    let first = a.edit("home",&Default::default(),Some("start"))?;
    a.sync(&cloud)?;
    b.sync(&cloud)?;
    let old = a.heads("home");
    let left = a.edit("home",&old,Some("left"))?;
    let right = b.edit("home",&old,Some("right"))?;
    a.edit("warehouse",&Default::default(),Some("secret coordinates"))?;
    b.edit("tower",&Default::default(),Some("tower"))?;
    let barrier = Arc::new(Barrier::new(2));
    std::thread::scope(|s| {
        for replica in [&mut a,&mut b] {
            let start = barrier.clone();
            let folder = lab.folder();
            s.spawn(move || { start.wait(); replica.sync(&folder).unwrap(); });
        }
    });
    assert_eq!(c.sync(&cloud)?.conflicts,1);
    assert_eq!(c.heads("home"),[left,right].into());
    assert!(matches!(c.edit("home",&old,Some("stale")),Err(Error::Stale)));
    let merged = c.edit("home",&c.heads("home"),Some("chosen"))?;
    c.sync(&cloud)?;
    for device in [&mut a,&mut b] {
        assert_eq!(device.sync(&cloud)?.verified,6);
        assert_eq!(device.heads("home"),[merged.clone()].into());
        assert_eq!(device.heads("warehouse").len(),1);
        assert_eq!(device.heads("tower").len(),1);
    }
    let deleted = a.edit("home",&a.heads("home"),None)?;
    a.sync(&cloud)?;
    b.sync(&cloud)?;
    assert_eq!(b.read(&deleted)?,None);
    let prior = b.read(&first)?.unwrap().to_owned();
    let restored = b.edit("home",&b.heads("home"),Some(&prior))?;
    b.sync(&cloud)?;
    c.sync(&cloud)?;
    assert_eq!(c.read(&restored)?,Some("start"));
    assert_eq!(c.read(&merged)?,Some("chosen"));
    assert_eq!(c.sync(&cloud)?.verified,8);
    assert_eq!(cloud.list()?.len(),8);
    Ok(())
}

#[derive(Default)]
struct Delayed {
    sent: RefCell<Vec<Vec<u8>>>,
    visible: std::cell::Cell<bool>,
}
impl Provider for Delayed {
    fn list(&self) -> Result<Vec<String>> {
        Ok(if self.visible.get() { self.sent.borrow().iter().map(|v|digest(v)).collect() } else {vec![]})
    }
    fn publish(&self, value: &[u8]) -> Result<()> {
        self.sent.borrow_mut().push(value.to_vec());
        if self.visible.get() { Ok(()) } else { Err(Error::Pending) }
    }
    fn read(&self,id:&str) -> Result<Option<Vec<u8>>> {
        if !self.visible.get() { return Ok(None); }
        Ok(self.sent.borrow().iter().find(|v|digest(v)==id).cloned())
    }
}

#[test]
fn delayed_visibility_blocks_only_descendants_without_duplicate_put() -> Result<()> {
    let lab = Lab::new();
    let cloud = Delayed::default();
    let mut a = lab.device("a");
    let id = a.edit("a",&Default::default(),Some("private text"))?;
    a.edit("a",&a.heads("a"),Some("child"))?;
    assert_eq!(a.sync(&cloud)?.queued,1);
    drop(a);
    let mut a = lab.device("a");
    for _ in 0..4 { assert_eq!(a.sync(&cloud)?.verifying,1); }
    assert_eq!(cloud.sent.borrow().len(),1);
    assert_eq!(digest(&cloud.sent.borrow()[0]),id);
    a.edit("b",&Default::default(),Some("independent"))?;
    assert_eq!(a.sync(&cloud)?.verifying,2);
    cloud.visible.set(true);
    assert_eq!(a.sync(&cloud)?.verified,3);
    assert_eq!(cloud.sent.borrow().len(),3);
    assert_eq!(lab.device("c").sync(&cloud)?.verified,3);
    Ok(())
}

#[test]
fn missing_is_not_deletion_and_tampering_is_atomic() -> Result<()> {
    let lab = Lab::new();
    let mut a = lab.device("a");
    let cloud = lab.folder();
    let parent = a.edit("k",&Default::default(),Some("super secret value"))?;
    let child = a.edit("k",&a.heads("k"),Some("second"))?;
    a.sync(&cloud)?;
    let bytes = cloud.read(&parent)?.unwrap();
    for data in [&bytes,&fs::read(lab.0.join("a/state"))?] {
        assert!(!data.windows(18).any(|b|b==b"super secret value"));
    }
    let mut b = lab.device("b");
    let path = lab.0.join("cloud").join(&parent);
    fs::remove_file(&path)?;
    assert!(matches!(a.sync(&cloud),Err(Error::MissingRemote)));
    assert_eq!(a.heads("k"),[child].into());
    assert!(matches!(b.sync(&cloud),Err(Error::Graph(_))));
    assert_eq!(b.progress().verified,0);
    fs::write(&path,b"wrong")?;
    assert!(matches!(b.sync(&cloud),Err(Error::Integrity)));
    assert!(matches!(cloud.publish(&bytes),Err(Error::Integrity)));
    assert_eq!(fs::read(&path)?,b"wrong");
    assert_eq!(b.progress().verified,0);
    fs::write(&path,bytes)?;
    b.sync(&cloud)?;
    assert_eq!(b.progress().verified,2);
    Ok(())
}

#[test]
fn lock_key_and_profile_isolation() -> Result<()> {
    let lab = Lab::new();
    let mut a = lab.device("a");
    let path = lab.0.join("a");
    assert!(matches!(Replica::open(&path,SCOPE,&KEY),Err(Error::Busy)));
    a.edit("home",&Default::default(),Some("value"))?;
    a.sync(&lab.folder())?;
    drop(a);
    assert!(matches!(Replica::open(&path,SCOPE,&[9;32]),Err(Error::Integrity)));
    let mut foreign = Replica::open(&lab.0.join("other"),"another",&KEY)?;
    assert!(matches!(foreign.sync(&lab.folder()),Err(Error::Integrity)));
    assert_eq!(foreign.progress().verified,0);
    Ok(())
}

#[test]
fn crash_worker() {
    let Some(root) = std::env::var_os("AZSYNC_A1_TEST_ROOT") else { return; };
    struct Crash(LocalFolder);
    impl Provider for Crash {
        fn list(&self)->Result<Vec<String>> { self.0.list() }
        fn read(&self,id:&str)->Result<Option<Vec<u8>>> { self.0.read(id) }
        fn publish(&self, bytes:&[u8])->Result<()> {
            if std::env::var_os("AZSYNC_A1_AFTER").is_some() { self.0.publish(bytes)?; }
            std::process::exit(73)
        }
    }
    let root = PathBuf::from(root);
    let mut a = Replica::open(&root.join("a"),SCOPE,&KEY).unwrap();
    a.sync(&Crash(LocalFolder::open(&root.join("cloud")).unwrap())).unwrap();
}

#[test]
fn process_exit_either_side_of_publish_preserves_original_bytes() -> Result<()> {
    for after in [false,true] {
        let lab = Lab::new();
        let mut a = lab.device("a");
        let id = a.edit("home",&Default::default(),Some("persist"))?;
        drop(a);
        let mut cmd = std::process::Command::new(std::env::current_exe()?);
        cmd.args(["--exact","crash_worker"]).env("AZSYNC_A1_TEST_ROOT",&lab.0).env_remove("AZSYNC_A1_AFTER");
        if after { cmd.env("AZSYNC_A1_AFTER","1"); }
        assert_eq!(cmd.status()?.code(),Some(73));
        let mut a = lab.device("a");
        let cloud = lab.folder();
        assert_eq!(a.progress().verifying,1);
        if !after {
            assert_eq!(a.sync(&cloud)?.verifying,1);
            assert!(cloud.list()?.is_empty());
            a.requeue(&id)?;
        }
        assert_eq!(a.sync(&cloud)?.verified,1);
        assert_eq!(cloud.list()?,vec![id]);
    }
    Ok(())
}

#[test]
fn recovery_on_blank_device_rewrap_and_wrong_scope() -> Result<()> {
    use azsync_engine::vault::{Header,Recovery};
    let lab = Lab::new();
    let cloud = lab.folder();
    let (mut header,recovery) = Header::create(b"fixture only")?;
    let source = header.unlock(b"fixture only")?;
    let mut a = source.replica(&lab.0.join("a"),"app","profile","places")?;
    let id = a.edit("home",&Default::default(),Some("restored"))?;
    a.sync(&cloud)?;
    drop(a);
    let encoded = header.encode()?;
    let blank = Header::decode(&encoded)?;
    assert!(matches!(blank.unlock(b"invalid"),Err(Error::Integrity)));
    assert!(matches!(blank.recover(&Recovery::from_bytes([0;32])),Err(Error::Integrity)));
    let restored = blank.recover(&Recovery::from_bytes(recovery.export()))?;
    let mut b = restored.replica(&lab.0.join("b"),"app","profile","places")?;
    b.sync(&cloud)?;
    assert_eq!(b.read(&id)?,Some("restored"));
    let mut other = restored.replica(&lab.0.join("c"),"app","profile2","places")?;
    assert!(matches!(other.sync(&cloud),Err(Error::Integrity)));
    assert_eq!(other.progress().verified,0);
    header.change_password(&restored,b"new fixture")?;
    assert!(header.unlock(b"fixture only").is_err());
    let new = header.unlock(b"new fixture")?;
    let a = new.replica(&lab.0.join("a"),"app","profile","places")?;
    assert_eq!(a.read(&id)?,Some("restored"));
    assert_eq!(cloud.list()?,vec![id]);
    Ok(())
}
