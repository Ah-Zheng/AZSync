//! Local A1/A2 harness. Only stdin carries credentials and record contents.
use azsync_engine::{Error, Result, provider::LocalFolder, vault::{Header, Recovery}};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value,json};
use std::{collections::BTreeSet,fs,io::Write,path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    #[cfg(feature="webdav")]
    webdav: Option<(String, String, String)>,
    vault: PathBuf,
    local: PathBuf,
    password: Option<String>,
    recovery: Option<PathBuf>,
    record: Option<String>,
    value: Option<String>,
    version: Option<String>,
    expected: Option<BTreeSet<String>>,
}

fn save(path: PathBuf, data: &[u8]) -> Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}

fn run(req: Request) -> Result<Value> {
    let header_path = req.vault.join("vault-v1");
    let objects = req.vault.join("objects");
    let password = req.password.as_deref().unwrap_or_default().as_bytes();
    let cache = req.local.join("vault-v1");
    if req.op == "init" {
        let recovery = req.recovery.ok_or(Error::Invalid)?;
        let vault_parent = req.vault.parent().ok_or(Error::Invalid)?.canonicalize()?;
        let planned = vault_parent.join(req.vault.file_name().ok_or(Error::Invalid)?);
        let recovery_dir = recovery.parent().ok_or(Error::Invalid)?.canonicalize()?;
        if recovery_dir.starts_with(&planned) || req.local.exists() || recovery.exists() ||
            req.local.parent().ok_or(Error::Invalid)?.canonicalize()?.join(
                req.local.file_name().ok_or(Error::Invalid)?) == planned {
            return Err(Error::Invalid);
        }
        let (header, key) = Header::create(password)?;
        fs::create_dir(&req.vault)?;
        fs::create_dir(&objects)?;
        save(recovery,STANDARD.encode(key.export()).as_bytes())?;
        save(header_path,&header.encode()?)?;
        fs::create_dir(&req.local)?;
        save(cache,&header.encode()?)?;
        return Ok(json!({"created":true}));
    }
    let sync = req.op == "sync";
    let header_bytes = if sync {
        let vault_dir = req.vault.canonicalize()?;
        if !req.local.exists() {
            let parent = req.local.parent().ok_or(Error::Invalid)?.canonicalize()?;
            if parent.starts_with(&vault_dir) { return Err(Error::Invalid); }
            fs::create_dir(&req.local)?;
        }
        let local = req.local.canonicalize()?;
        if local.starts_with(&vault_dir) || vault_dir.starts_with(&local) ||
            !fs::symlink_metadata(&objects)?.is_dir() { return Err(Error::Invalid); }
        let bytes = fs::read(header_path)?;
        if cache.exists() && fs::read(&cache)? != bytes { return Err(Error::Integrity); }
        bytes
    } else {
        fs::read(&cache)?
    };
    let header = Header::decode(&header_bytes)?;
    let unlocked = if let Some(path) = req.recovery {
        let encoded = fs::read_to_string(path)?;
        let raw = STANDARD.decode(encoded.trim()).map_err(|_|Error::Invalid)?;
        header.recover(&Recovery::from_bytes(raw.try_into().map_err(|_|Error::Invalid)?))?
    } else {
        header.unlock(password)?
    };
    let local = req.local.canonicalize()?;
    if sync && !cache.exists() { save(cache,&header_bytes)?; }
    let mut engine = unlocked.replica(&local,"azsync.lab","default","records")?;
    let record = req.record.as_deref().unwrap_or_default();
    let mut changed = None;
    match req.op.as_str() {
        "sync" => {
            #[cfg(feature="webdav")]
            if let Some((region, user, password)) = req.webdav {
                use azsync_webdav::{EngineCollection,Region};
                let region = match region.as_str() {
                    "us" => Region::Us,
                    "eu" => Region::Eu,
                    _ => return Err(Error::Invalid),
                };
                let remote = EngineCollection::new(region,user,password).map_err(Error::WebDav)?;
                engine.sync(&remote)?;
            } else {
                engine.sync(&LocalFolder::open(&objects)?)?;
            }
            #[cfg(not(feature="webdav"))]
            engine.sync(&LocalFolder::open(&objects)?)?;
        }
        "status" => (),
        "retry" => engine.requeue(req.version.as_deref().ok_or(Error::Invalid)?)?,
        "put" | "delete" | "restore" => {
            let current = engine.heads(record);
            let expected = req.expected.unwrap_or_default();
            if expected != current { return Err(Error::Stale); }
            let value = match req.op.as_str() {
                "put" => Some(req.value.ok_or(Error::Invalid)?),
                "restore" => {
                    let id = req.version.as_deref().ok_or(Error::Invalid)?;
                    if !engine.history(record).iter().any(|v|v==id) { return Err(Error::Invalid); }
                    Some(engine.read(id)?.ok_or(Error::Invalid)?.to_owned())
                }
                _ => None,
            };
            changed = Some(engine.edit(record,&expected,value.as_deref())?);
        }
        _ => return Err(Error::Invalid),
    }
    let progress = engine.progress();
    let heads = engine.heads(record);
    let mut versions = vec![];
    for id in engine.history(record) {
        versions.push(json!({"id":id,"head":heads.contains(&id),"value":engine.read(&id)?}));
    }
    Ok(json!({"created":changed,"heads":heads,"history":versions,"records":engine.records(),
        "verified":progress.verified,"conflicts":progress.conflicts,
        "queued":progress.queued,"pending":engine.pending_ids()}))
}

fn main() {
    let request = serde_json::from_reader(std::io::stdin().lock()).map_err(|_|Error::Invalid);
    match request.and_then(run) {
        Ok(result) => println!("{result}"),
        Err(e) => {
            eprintln!("AZSync: {e:?}");
            std::process::exit(1)
        }
    }
}
