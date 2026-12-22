//! A2 experimental envelope. The recovery key must be kept apart from the header.
use crate::{Codec, Error, Result, Replica, random_id};
use ring::{aead, hkdf, pbkdf2, rand::{SecureRandom,SystemRandom}};
use serde::{Deserialize,Serialize};
use std::{num::NonZeroU32, path::Path};

const ITERATIONS: u32 = 600_000;
type Key = [u8;32];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    format: u8,
    vault: String,
    salt: Key,
    password_box: Vec<u8>,
    recovery_box: Vec<u8>,
}

pub struct Recovery(Key);
pub struct Unlocked {
    vault: String,
    master: Key,
}

fn random_key() -> Result<Key> {
    let mut key = [0;32];
    SystemRandom::new().fill(&mut key).map_err(|_| Error::Invalid)?;
    Ok(key)
}

fn wrapper(id: &str, key: &Key) -> Result<Codec> {
    Ok(Codec {
        scope: id.to_owned(),
        key: aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM,key)
            .map_err(|_| Error::Invalid)?),
    })
}

fn password_key(password: &[u8], salt: &Key) -> Result<Key> {
    if password.is_empty() { return Err(Error::Invalid); }
    let mut derived = [0;32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256,NonZeroU32::new(ITERATIONS).unwrap(),
        salt,password,&mut derived);
    Ok(derived)
}

impl Recovery {
    pub fn from_bytes(key: Key) -> Self { Self(key) }
    pub fn export(&self) -> Key { self.0 }
}

impl Header {
    pub fn create(password: &[u8]) -> Result<(Self, Recovery)> {
        let master = random_key()?;
        let recovery = Recovery(random_key()?);
        let vault = random_id()?;
        let salt = random_key()?;
        let password_box = wrapper(&vault,&password_key(password,&salt)?)?.seal("password",&master)?;
        let recovery_box = wrapper(&vault,&recovery.0)?.seal("recovery",&master)?;
        Ok((Self {format:1,vault,salt,password_box,recovery_box},recovery))
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(|_| Error::Invalid)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len()>4096 { return Err(Error::Invalid); }
        let header: Self = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        if header.format != 1 || !crate::valid(&header.vault) { return Err(Error::Invalid); }
        Ok(header)
    }

    pub fn unlock(&self, password: &[u8]) -> Result<Unlocked> {
        let codec = wrapper(&self.vault,&password_key(password,&self.salt)?)?;
        let master = codec.open("password",self.password_box.clone())?;
        Ok(Unlocked { vault:self.vault.clone(),master })
    }

    pub fn recover(&self, recovery: &Recovery) -> Result<Unlocked> {
        let master = wrapper(&self.vault,&recovery.0)?.open("recovery",self.recovery_box.clone())?;
        Ok(Unlocked { vault:self.vault.clone(),master })
    }

    pub fn change_password(&mut self, unlocked: &Unlocked, password: &[u8]) -> Result<()> {
        if unlocked.vault != self.vault { return Err(Error::Integrity); }
        let salt = random_key()?;
        let next = wrapper(&self.vault,&password_key(password,&salt)?)?.seal("password",&unlocked.master)?;
        self.salt = salt;
        self.password_box = next;
        Ok(())
    }
}

impl Unlocked {
    pub fn replica(&self, dir: &Path, app: &str, profile: &str, dataset: &str) -> Result<Replica> {
        if [app,profile,dataset].iter().any(|s|s.is_empty()) { return Err(Error::Invalid); }
        let scope = serde_json::to_string(&[self.vault.as_str(),app,profile,dataset])
            .map_err(|_| Error::Invalid)?;
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256,self.vault.as_bytes());
        let prk = salt.extract(&self.master);
        let info = [b"azsync-a2-dataset".as_slice(),scope.as_bytes()];
        let mut key = [0;32];
        prk.expand(&info,hkdf::HKDF_SHA256).map_err(|_|Error::Invalid)?
            .fill(&mut key).map_err(|_|Error::Invalid)?;
        Replica::open(dir,&scope,&key)
    }
}
