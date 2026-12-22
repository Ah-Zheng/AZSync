use crate::{Error, Result, digest, valid};
use std::{fs, io::ErrorKind, path::{Path, PathBuf}};

/// A provider is bound to a single collection. No delete operation in A1.
pub trait Provider {
    fn list(&self) -> Result<Vec<String>>;
    fn read(&self, id: &str) -> Result<Option<Vec<u8>>>;
    fn publish(&self, bytes: &[u8]) -> Result<()>;
}

pub struct LocalFolder(PathBuf);

impl LocalFolder {
    /// The caller explicitly provisions the folder. A missing mount must fail.
    pub fn open(path: &Path) -> Result<Self> {
        let dir = path.canonicalize()?;
        if !dir.is_dir() { return Err(Error::Invalid); }
        Ok(Self(dir))
    }
}

impl Provider for LocalFolder {
    fn list(&self) -> Result<Vec<String>> {
        let mut ids = vec![];
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| Error::Invalid)?;
            if name == ".DS_Store" || name.starts_with(".stage-") { continue; }
            if !valid(&name) || !entry.file_type()?.is_file() { return Err(Error::Invalid); }
            ids.push(name);
        }
        ids.sort();
        Ok(ids)
    }

    fn read(&self, id: &str) -> Result<Option<Vec<u8>>> {
        if !valid(id) { return Err(Error::Invalid); }
        let path = self.0.join(id);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(meta) if !meta.is_file() || meta.len() > crate::MAX => return Err(Error::Invalid),
            Ok(_) => (),
        }
        let data = fs::read(path)?;
        if digest(&data) != id { return Err(Error::Integrity); }
        Ok(Some(data))
    }

    fn publish(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 > crate::MAX { return Err(Error::Invalid); }
        let id = digest(bytes);
        let stage = self.0.join(format!(".stage-{}", crate::random_id()?));
        crate::write_new(&stage, bytes)?;
        let link = fs::hard_link(&stage, self.0.join(&id));
        fs::remove_file(stage)?;
        match link {
            Ok(()) => crate::flush_dir(&self.0)?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
        if self.read(&id)?.as_deref() != Some(bytes) { return Err(Error::Integrity); }
        Ok(())
    }
}

#[cfg(feature = "webdav")]
impl Provider for azsync_webdav::EngineCollection {
    fn list(&self) -> Result<Vec<String>> {
        Ok(self.list().map_err(Error::WebDav)?.into_keys().collect())
    }

    fn read(&self, id: &str) -> Result<Option<Vec<u8>>> {
        match self.get(id) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(azsync_webdav::Error::Http(404)) => Ok(None),
            Err(e) => Err(Error::WebDav(e)),
        }
    }

    fn publish(&self, bytes: &[u8]) -> Result<()> {
        match azsync_webdav::EngineCollection::publish(self, bytes) {
            Ok(_) => Ok(()),
            Err(azsync_webdav::Error::PendingVerification(_)) => Err(Error::Pending),
            Err(e) => Err(Error::WebDav(e)),
        }
    }
}
