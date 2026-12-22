//! A1 native engine. One local state directory per dataset and installation.
pub mod provider;
pub mod vault;
use azsync_core::history::{self, Plan};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use provider::Provider;
use ring::{aead, rand::{SecureRandom,SystemRandom}};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap,BTreeSet}, fs::{self,File}, io::Write, path::{Path,PathBuf}};

const MAX: u64 = 32 * 1024 * 1024;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error), Busy, Integrity, Invalid, Pending, Stale, MissingRemote,
    Graph(history::Invalid),
    #[cfg(feature="webdav")]
    WebDav(azsync_webdav::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self { Self::Io(e) }
}

pub fn digest(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter()
        .map(|b| format!("{b:02x}")).collect()
}
fn valid(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_digit() || matches!(c,b'a'..=b'f'))
}
fn random_id() -> Result<String> {
    let mut bytes = [0;32];
    SystemRandom::new().fill(&mut bytes).map_err(|_| Error::Invalid)?;
    Ok(digest(&bytes))
}
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}
fn flush_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    Ok(())
}

struct Codec {
    key: aead::LessSafeKey,
    scope: String,
}
impl Codec {
    fn aad(&self, kind: &str) -> Vec<u8> {
        format!("azsync-a1-v1/{kind}/{}",self.scope).into_bytes()
    }

    fn seal(&self, kind: &str, value: &impl Serialize) -> Result<Vec<u8>> {
        let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Invalid)?;
        let mut nonce = [0;12];
        SystemRandom::new().fill(&mut nonce).map_err(|_| Error::Invalid)?;
        self.key.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(self.aad(kind)), &mut bytes).map_err(|_| Error::Invalid)?;
        bytes.extend_from_slice(&nonce);
        Ok(bytes)
    }

    fn open<T: serde::de::DeserializeOwned>(&self, kind: &str, mut bytes: Vec<u8>) -> Result<T> {
        let end = bytes.len().checked_sub(12).ok_or(Error::Integrity)?;
        let (data, nonce) = bytes.split_at_mut(end);
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| Error::Integrity)?;
        let plain = self.key.open_in_place(nonce, aead::Aad::from(self.aad(kind)), data)
            .map_err(|_| Error::Integrity)?;
        serde_json::from_slice(plain).map_err(|_| Error::Invalid)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Version {
    record: String,
    parents: Vec<String>,
    device: String,
    value: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
enum Status { Queued, Verifying, Verified }

#[derive(Serialize, Deserialize, Clone)]
struct Stored { bytes: String, status: Status }

#[derive(Serialize, Deserialize, Clone)]
struct State {
    device: String,
    objects: BTreeMap<String, Stored>,
}

pub struct Replica {
    _lock: File,
    dir: PathBuf,
    codec: Codec,
    state: State,
    versions: BTreeMap<String, Version>,
    plan: Plan,
}

#[derive(Debug, Default, PartialEq)]
pub struct Progress {
    pub verified: usize,
    pub queued: usize,
    pub verifying: usize,
    pub conflicts: usize,
}

fn graph(versions: &BTreeMap<String,Version>) -> Result<Plan> {
    history::plan(&versions.iter().map(|(id,v)|
        (id.as_str(), (v.record.as_str(), v.parents.as_slice()))).collect()).map_err(Error::Graph)
}

impl Replica {
    pub fn open(dir: &Path, scope: &str, key: &[u8;32]) -> Result<Self> {
        if scope.is_empty() { return Err(Error::Invalid); }
        fs::create_dir_all(dir)?;
        let lock = File::options().create(true).truncate(false).read(true).write(true).open(dir.join("lock"))?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::Busy,
            std::fs::TryLockError::Error(e) => Error::Io(e),
        })?;
        let codec = Codec {
            key: aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM,key)
                .map_err(|_| Error::Invalid)?),
            scope: scope.to_owned(),
        };
        let state: State = match fs::read(dir.join("state")) {
            Ok(data) => codec.open("local",data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound =>
                State { device: random_id()?, objects: BTreeMap::new() },
            Err(e) => return Err(e.into()),
        };
        let mut versions = BTreeMap::new();
        for (id, stored) in &state.objects {
            let bytes = STANDARD.decode(&stored.bytes).map_err(|_| Error::Integrity)?;
            if digest(&bytes) != *id { return Err(Error::Integrity); }
            versions.insert(id.clone(),codec.open("record",bytes)?);
        }
        let plan = graph(&versions)?;
        Ok(Self { _lock:lock, dir:dir.to_owned(),codec,state,versions,plan })
    }

    fn commit(&mut self, next: State) -> Result<()> {
        let bytes = self.codec.seal("local",&next)?;
        let stage = self.dir.join("state.next");
        if stage.exists() { fs::remove_file(&stage)?; }
        write_new(&stage,&bytes)?;
        fs::rename(stage,self.dir.join("state"))?;
        self.state = next;
        Ok(())
    }

    pub fn heads(&self, record: &str) -> BTreeSet<String> {
        self.plan.heads.get(record).cloned().unwrap_or_default()
    }

    pub fn records(&self) -> Vec<&str> {
        self.plan.heads.keys().map(String::as_str).collect()
    }

    pub fn history(&self, record: &str) -> Vec<String> {
        self.plan.order.iter().filter(|id| self.versions[*id].record == record).cloned().collect()
    }

    pub fn read(&self, id: &str) -> Result<Option<&str>> {
        self.versions.get(id).map(|v| v.value.as_deref()).ok_or(Error::Invalid)
    }

    /// Supplying multiple expected heads is an explicit conflict resolution.
    /// None is an explicit tombstone. Absence from the provider is never a tombstone.
    pub fn edit(&mut self, record: &str, expected: &BTreeSet<String>, value: Option<&str>) -> Result<String> {
        if record.is_empty() || (value.is_none() && expected.is_empty()) { return Err(Error::Invalid); }
        if self.heads(record) != *expected { return Err(Error::Stale); }
        let version = Version {
            record:record.to_owned(), parents:expected.iter().cloned().collect(),
            device:self.state.device.clone(), value:value.map(str::to_owned),
        };
        let bytes = self.codec.seal("record",&version)?;
        if bytes.len() as u64 > MAX { return Err(Error::Invalid); }
        let id = digest(&bytes);
        let mut next = self.state.clone();
        next.objects.insert(id.clone(), Stored { bytes:STANDARD.encode(bytes), status:Status::Queued });
        self.commit(next)?;
        self.versions.insert(id.clone(),version);
        self.plan = graph(&self.versions)?;
        flush_dir(&self.dir)?;
        Ok(id)
    }

    pub fn pending_ids(&self) -> Vec<String> {
        self.state.objects.iter().filter(|(_,v)| v.status == Status::Verifying)
            .map(|(id,_)| id.clone()).collect()
    }

    pub fn progress(&self) -> Progress {
        let mut p = Progress::default();
        for stored in self.state.objects.values() {
            match stored.status {
                Status::Queued => p.queued += 1,
                Status::Verifying => p.verifying += 1,
                Status::Verified => p.verified += 1,
            }
        }
        p.conflicts = self.plan.heads.values().filter(|s| s.len()>1).count();
        p
    }

    fn mark(&mut self, id: &str, status: Status) -> Result<()> {
        let mut next = self.state.clone();
        next.objects.get_mut(id).ok_or(Error::Invalid)?.status = status;
        self.commit(next)?;
        flush_dir(&self.dir)
    }

    /// Explicit recovery for a crash between persisting intent and sending PUT.
    /// Preserve the original sealed bytes and ID. Never retry on a timer.
    pub fn requeue(&mut self, id: &str) -> Result<()> {
        if self.state.objects.get(id).map(|s|s.status) != Some(Status::Verifying) {
            return Err(Error::Invalid);
        }
        self.mark(id,Status::Queued)
    }

    pub fn sync(&mut self, remote: &impl Provider) -> Result<Progress> {
        let listed: BTreeSet<_> = remote.list()?.into_iter().collect();
        for (id, stored) in &self.state.objects {
            if stored.status == Status::Verified && !listed.contains(id) {
                let found = remote.read(id)?.ok_or(Error::MissingRemote)?;
                if digest(&found) != *id { return Err(Error::Integrity); }
            }
        }
        let mut incoming = BTreeMap::new();
        let mut next = self.state.clone();
        for id in &listed {
            if !valid(id) { return Err(Error::Invalid); }
            if self.state.objects.contains_key(id) { continue; }
            let bytes = remote.read(id)?.ok_or(Error::MissingRemote)?;
            if digest(&bytes) != *id { return Err(Error::Integrity); }
            let version: Version = self.codec.open("record",bytes.clone())?;
            if version.record.is_empty() || !valid(&version.device) { return Err(Error::Invalid); }
            incoming.insert(id.clone(),version);
            next.objects.insert(id.clone(),Stored {bytes:STANDARD.encode(bytes),status:Status::Verified});
        }
        if !incoming.is_empty() {
            let mut merged = self.versions.clone();
            merged.append(&mut incoming);
            let plan = graph(&merged)?;
            self.commit(next)?;
            self.versions = merged;
            self.plan = plan;
            flush_dir(&self.dir)?;
        }
        for id in self.plan.order.clone() {
            let status = self.state.objects[&id].status;
            if status == Status::Verified { continue; }
            if !self.versions[&id].parents.iter().all(|p| self.state.objects[p].status == Status::Verified) {
                continue;
            }
            let bytes = STANDARD.decode(&self.state.objects[&id].bytes).map_err(|_| Error::Integrity)?;
            if status == Status::Queued {
                self.mark(&id,Status::Verifying)?;
                if !listed.contains(&id) {
                    match remote.publish(&bytes) {
                        Ok(()) => (),
                        Err(Error::Pending) => continue,
                        Err(e) => return Err(e),
                    }
                }
            }
            if let Some(found) = remote.read(&id)? {
                if found != bytes { return Err(Error::Integrity); }
                self.mark(&id,Status::Verified)?;
            }
        }
        Ok(self.progress())
    }
}
