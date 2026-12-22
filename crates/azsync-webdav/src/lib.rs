//! Native, blocking Phase 0 provider for one dedicated pCloud test collection.
//! Supply already encrypted bytes. Never infer a deletion from a listing.
use reqwest::blocking::Client;
#[cfg(test)]
use reqwest::blocking::Request;
use ring::digest::{SHA256, digest};
use serde::Deserialize;
use std::{collections::BTreeMap, io::Read, time::Duration};

const LIMIT: usize = 32 * 1024 * 1024;
const PROPS: &str = r#"<D:propfind xmlns:D="DAV:"><D:prop><D:getetag/><D:resourcetype/></D:prop></D:propfind>"#;

#[derive(Debug, PartialEq)]
pub enum Error {
    PendingVerification(String), LocalState,
    InvalidInput, Transport, Timeout, Connect, BodyRead(std::io::ErrorKind), Http(u16), InvalidListing, Mismatch, TooLarge,
}
type Result<T> = std::result::Result<T, Error>;
type Reply = (u16, Vec<u8>);
pub type Index = BTreeMap<String, Option<String>>;

#[derive(Debug, PartialEq)]
pub enum Visibility { ExactFolder, CaseMismatch, NotFolder, NotListed }

#[derive(Debug, PartialEq)]
pub struct Discovery {
    pub target: Visibility,
    pub children: usize,
    pub folders: usize,
    pub obsidian_vault: bool,
    pub encoded_target: bool,
    pub similar_name: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Audit {
    pub listed: usize,
    pub verified_128: usize,
    pub known_fixture: bool,
    pub other_size: usize,
    pub digest_mismatch: usize,
    pub missing: usize,
    pub unavailable: usize,
}

pub enum Region { Us, Eu }

/// Pre-created, encrypted lab collection. Does not expose the legacy fixture probes.
pub struct EngineCollection(WebDav);

impl EngineCollection {
    pub fn new(region: Region, user: String, password: String) -> Result<Self> {
        let mut dav = WebDav::new(region, user, password)?;
        dav.base = format!("{}AZSync-Encrypted-v1/", dav.base.trim_end_matches("AZSync-PoC/"));
        Ok(Self(dav))
    }

    pub fn list(&self) -> Result<Index> { self.0.list() }
    pub fn get(&self, id: &str) -> Result<Vec<u8>> { self.0.get(id) }
    pub fn publish(&self, bytes: &[u8]) -> Result<String> { self.0.put_checked(bytes) }
}

pub struct WebDav {
    client: Client,
    trace: bool,
    journal: Option<std::path::PathBuf>,
    base: String,
    username: String,
    password: String,
    #[cfg(test)]
    mock: Option<Box<dyn Fn(Request) -> Result<Reply> + Send + Sync>>,
}

pub fn object_id(ciphertext: &[u8]) -> String {
    digest(&SHA256, ciphertext).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn valid(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

impl WebDav {
    pub fn new(region: Region, username: String, password: String) -> Result<Self> {
        let host = match region {
            Region::Us => "webdav.pcloud.com",
            Region::Eu => "ewebdav.pcloud.com",
        };
        if username.is_empty() || username.contains(':') || password.is_empty() {
            return Err(Error::InvalidInput);
        }
        let client = Self::http().build().map_err(|_| Error::Transport)?;
        Ok(Self {
            trace: false, journal: None, client, username, password, base: format!("https://{host}/AZSync-PoC/"),
            #[cfg(test)]
            mock: None,
        })
    }

    fn http() -> reqwest::blocking::ClientBuilder {
        Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
    }

    pub fn diagnostics(mut self) -> Result<Self> {
        // Isolate each diagnostic request from stale keep-alive connections.
        self.client = Self::http().pool_max_idle_per_host(0)
            .build().map_err(|_| Error::Transport)?;
        self.trace = true;
        Ok(self)
    }

    /// Store one receipt per attempted object, never the password or file content.
    pub fn with_receipts(mut self, directory: &std::path::Path) -> Self {
        let scope = object_id(format!("{}\0{}", self.base, self.username).as_bytes());
        self.journal = Some(directory.join(scope));
        self
    }

    fn remember(&self, id: &str) -> Result<()> {
        if let Some(dir) = &self.journal {
            if !valid(id) { return Err(Error::InvalidInput); }
            std::fs::create_dir_all(dir).map_err(|_| Error::LocalState)?;
            let file = std::fs::File::create_new(dir.join(id)).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Error::PendingVerification(id.to_owned())
                } else { Error::LocalState }
            })?;
            file.sync_all().map_err(|_| Error::LocalState)?;
        }
        Ok(())
    }

    fn forget(&self, id: &str) -> Result<()> {
        if let Some(dir) = &self.journal {
            match std::fs::remove_file(dir.join(id)) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err(Error::LocalState),
            }
        }
        Ok(())
    }

    /// Read-only on the remote. Missing objects remain pending across restarts.
    pub fn pending(&self) -> Result<Vec<String>> {
        let dir = self.journal.as_ref().ok_or(Error::LocalState)?;
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(_) => return Err(Error::LocalState),
        };
        let mut ids = vec![];
        for entry in entries {
            let id = entry.map_err(|_| Error::LocalState)?.file_name()
                .into_string().map_err(|_| Error::LocalState)?;
            if !valid(&id) { return Err(Error::LocalState); }
            ids.push(id);
        }
        Ok(ids)
    }

    pub fn verify_pending(&self, id: &str) -> Result<()> {
        match self.get(id) {
            Ok(_) => self.forget(id),
            Err(Error::Http(404 | 408 | 429 | 500..=599) | Error::Timeout |
                Error::Connect | Error::Transport | Error::BodyRead(_)) =>
                Err(Error::PendingVerification(id.to_owned())),
            Err(e) => Err(e),
        }
    }

    fn send(&self, method: &str, id: &str, data: &[u8]) -> Result<Reply> {
        self.send_mode(method, id, data, false)
    }

    fn send_mode(&self, method: &str, id: &str, data: &[u8], plain_fixture: bool) -> Result<Reply> {
        let start = std::time::Instant::now();
        let seconds = self.timeout_seconds(method);
        if self.trace { eprintln!("--> {method} (timeout {seconds}s)"); }
        let result = self.exchange(method, id, data, plain_fixture);
        if self.trace {
            let elapsed = start.elapsed().as_millis();
            match &result {
                Ok((status, _)) => eprintln!("<-- {method} HTTP {status} ({elapsed} ms)"),
                Err(reason) => eprintln!("<-- {method} {reason:?} ({elapsed} ms)"),
            }
        }
        result
    }

    fn timeout_seconds(&self, method: &str) -> u64 {
        if self.trace && method == "PUT" { 90 } else { 30 }
    }

    fn exchange(&self, method: &str, id: &str, data: &[u8], plain_fixture: bool) -> Result<Reply> {
        if !id.is_empty() && !valid(id) && !(method == "PROPFIND" && matches!(id, "/" | "/children" | "/bare")) { return Err(Error::InvalidInput); }
        if data.len() > LIMIT { return Err(Error::TooLarge); }
        let verb = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| Error::InvalidInput)?;
        let root = method == "PROPFIND" && matches!(id, "/" | "/children");
        let url = if root {
            self.base.trim_end_matches("AZSync-PoC/").to_owned()
        } else if method == "MKCOL" || id == "/bare" {
            self.base.trim_end_matches('/').to_owned()
        } else {
            format!("{}{id}", self.base)
        };
        let mut builder = self.client.request(verb, url)
            .basic_auth(&self.username, Some(&self.password))
            .timeout(Duration::from_secs(self.timeout_seconds(method)));
        if method == "PROPFIND" {
            builder = builder.header("Depth", if id == "/" { "0" } else { "1" })
                .header("Content-Type", "application/xml")
                .body(if id == "/children" {
                    r#"<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#
                } else { PROPS });
        }
        if method == "MKCOL" {
            builder = builder.header("Content-Length", "0");
        }
        if method == "PUT" {
            if !plain_fixture { builder = builder.header("If-None-Match", "*"); }
            builder = builder
                .header("Content-Type", "application/octet-stream")
                .header("Content-Length", data.len())
                .body(data.to_vec());
        }
        let req = builder.build().map_err(|_| Error::InvalidInput)?;
        #[cfg(test)]
        if let Some(mock) = &self.mock { return mock(req); }
        let res = self.client.execute(req).map_err(|e| {
            if e.is_timeout() { Error::Timeout }
            else if e.is_connect() { Error::Connect }
            else { Error::Transport }
        })?;
        let status = res.status().as_u16();
        if self.trace && method == "OPTIONS" {
            eprintln!("Protocol {:?}", res.version());
            let allow: Vec<_> = res.headers().get_all("allow").iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|line| line.split(',').map(str::trim)).collect();
            if allow.is_empty() {
                eprintln!("Collection Allow not supplied");
            } else {
                let has = |name: &str| allow.iter().any(|m| m.eq_ignore_ascii_case(name));
                eprintln!("Collection Allow: PUT={} MKCOL={} (not a child write check)",
                    has("PUT"), has("MKCOL"));
            }
        }
        // Only successful reads need a body. Never wait for optional error
        // pages or a server's unfinished MKCOL acknowledgement.
        if !matches!((method, status), ("PROPFIND", 207) | ("GET", 200)) {
            return Ok((status, Vec::new()));
        }
        if self.trace { eprintln!("    HTTP {status}, reading body"); }
        let mut bytes = Vec::new();
        res.take(LIMIT as u64 + 1).read_to_end(&mut bytes)
            .map_err(|e| Error::BodyRead(e.kind()))?;
        if bytes.len() > LIMIT { return Err(Error::TooLarge); }
        Ok((status, bytes))
    }

    pub fn options(&self) -> Result<()> {
        match self.send("OPTIONS", "", &[])?.0 {
            200 | 204 => Ok(()),
            status => Err(Error::Http(status)),
        }
    }

    pub fn create_collection(&self) -> Result<()> {
        if self.trace { eprintln!("Creating /AZSync-PoC (no trailing slash)"); }
        match self.send("MKCOL", "", &[])?.0 {
            201 => Ok(()),
            405 => self.list().map(|_| ()),
            status => Err(Error::Http(status)),
        }
    }

    /// Never replay an ambiguous write. Only proceed with a verified collection.
    pub fn create_and_check(&self) -> Result<Index> {
        match self.create_collection() {
            Ok(()) => self.list(),
            Err(e @ (Error::Timeout | Error::Transport | Error::Connect)) => {
                if self.trace {
                    eprintln!("MKCOL outcome unknown; checking once with PROPFIND");
                }
                match self.list() {
                    Err(Error::Http(404)) => Err(e),
                    result => result,
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Query only the root resource. Never request the names of its children.
    pub fn check_root(&self) -> Result<()> {
        if self.trace { eprintln!("Checking / (Depth 0)"); }
        let (status, body) = self.send("PROPFIND", "/", &[])?;
        if status != 207 { return Err(Error::Http(status)); }
        let root = self.base.trim_end_matches("AZSync-PoC/");
        if !parse_listing(root, &body)?.is_empty() { return Err(Error::InvalidListing); }
        Ok(())
    }

    /// Opt-in only. Discard all unrelated root metadata without printing it.
    pub fn locate(&self) -> Result<Discovery> {
        let (status, body) = self.send("PROPFIND", "/children", &[])?;
        if status != 207 { return Err(Error::Http(status)); }
        let multi: Multi = quick_xml::de::from_reader(body.as_slice()).map_err(|_| Error::InvalidListing)?;
        let origin = self.base.trim_end_matches("AZSync-PoC/");
        let mut root = false;
        let mut report = Discovery {
            target: Visibility::NotListed, children: 0, folders: 0,
            obsidian_vault: false, encoded_target: false, similar_name: false,
        };
        for entry in multi.response {
            let path = entry.href.strip_prefix(origin).or_else(|| entry.href.strip_prefix('/'))
                .ok_or(Error::InvalidListing)?;
            let path = path.strip_suffix('/').unwrap_or(path);
            let kind = entry.propstat.iter().filter(|s| s.status.split_whitespace().nth(1) == Some("200"))
                .find_map(|s| s.prop.resourcetype.as_ref());
            if path.is_empty() {
                root = kind.is_some_and(|k| k.collection.is_some());
                continue;
            }
            report.children += 1;
            let folder = kind.is_some_and(|k| k.collection.is_some());
            report.folders += usize::from(folder);
            let decoded = percent_encoding::percent_decode_str(path).decode_utf8_lossy();
            report.obsidian_vault |= folder && decoded.eq_ignore_ascii_case("ObsidianVault");
            if decoded == "AZSync-PoC" {
                if kind.is_none() { return Err(Error::InvalidListing); }
                report.encoded_target = decoded != path;
                report.target = if folder { Visibility::ExactFolder } else { Visibility::NotFolder };
            } else if decoded.eq_ignore_ascii_case("AZSync-PoC") {
                if report.target == Visibility::NotListed { report.target = Visibility::CaseMismatch; }
            } else if decoded.trim().to_ascii_lowercase().starts_with("azsync") {
                report.similar_name = true;
            }
        }
        if !root { return Err(Error::InvalidListing); }
        Ok(report)
    }

    pub fn list(&self) -> Result<Index> {
        if self.trace { eprintln!("Checking /AZSync-PoC/ (Depth 1)"); }
        let first = self.send("PROPFIND", "", &[])?;
        let (status, body) = if first.0 == 404 {
            if self.trace { eprintln!("Checking /AZSync-PoC (Depth 1, no trailing slash)"); }
            self.send("PROPFIND", "/bare", &[])?
        } else { first };
        if status != 207 { return Err(Error::Http(status)); }
        parse_listing(&self.base, &body)
    }

    /// Only the dedicated test collection. Never create, repair or remove objects.
    pub fn audit(&self) -> Result<Audit> {
        let list = self.list()?;
        if list.len() > 32 { return Err(Error::TooLarge); }
        let mut report = Audit { listed: list.len(), ..Audit::default() };
        for (i, id) in list.keys().enumerate() {
            let (status, bytes) = match self.send("GET", id, &[]) {
                Ok(reply) => reply,
                Err(Error::Transport | Error::Connect | Error::Timeout | Error::BodyRead(_)) => {
                    report.unavailable = list.len() - i;
                    break;
                }
                Err(e) => return Err(e),
            };
            if status == 404 {
                report.missing += 1;
                continue;
            }
            if status != 200 { return Err(Error::Http(status)); }
            let matches = object_id(&bytes) == *id;
            if self.trace {
                eprintln!("Object {} bytes={} digest_match={matches}", i+1, bytes.len());
            }
            if !matches {
                report.digest_mismatch += 1;
            } else if bytes.len() == 128 {
                report.verified_128 += 1;
                report.known_fixture |= bytes == [0x5a; 128];
            } else {
                report.other_size += 1;
            }
        }
        Ok(report)
    }

    pub fn get(&self, id: &str) -> Result<Vec<u8>> {
        if !valid(id) { return Err(Error::InvalidInput); }
        let (status, bytes) = self.send("GET", id, &[])?;
        if status != 200 { return Err(Error::Http(status)); }
        if object_id(&bytes) != id { return Err(Error::Mismatch); }
        Ok(bytes)
    }

    /// Diagnostic control only. No caller-supplied destination or bytes.
    pub fn probe_plain_fixture(&self) -> Result<&'static str> {
        use ring::rand::{SecureRandom, SystemRandom};
        if !self.trace { return Err(Error::InvalidInput); }
        if !self.list()?.is_empty() {
            return Ok("Folder no longer empty; no PUT. Use --check-upload to verify.");
        }
        let mut data = [0; 128];
        SystemRandom::new().fill(&mut data).map_err(|_| Error::InvalidInput)?;
        let id = object_id(&data);
        match self.get(&id) {
            Err(Error::Http(404)) => (),
            Ok(_) => return Ok("Already present; no PUT"),
            Err(e) => return Err(e),
        }
        eprintln!("Control: single PUT without If-None-Match, random 128-byte fixture");
        self.remember(&id)?;
        let sent = self.send_mode("PUT", &id, &data, true);
        let outcome = match sent {
            Ok((201, _)) => Ok("Plain PUT 201 verified by GET"),
            Ok((status, _)) => return Err(Error::Http(status)),
            Err(e @ (Error::Timeout | Error::Transport | Error::Connect)) => Err(e),
            Err(e) => return Err(e),
        };
        match self.get(&id) {
            Ok(bytes) if bytes == data => {
                self.forget(&id)?;
                Ok(outcome.unwrap_or("Plain PUT reply lost, GET verified"))
            }
            Ok(_) => Err(Error::Mismatch),
            Err(Error::Http(404)) => Err(Error::PendingVerification(id)),
            Err(e) => Err(e),
        }
    }

    /// Dedicated test folder only. Never publish when the listing is nonempty.
    pub fn check_upload(&self) -> Result<&'static str> {
        let listing = self.list()?;
        let fixture = [0x5a; 128];
        let id = object_id(&fixture);
        if self.trace { eprintln!("PROPFIND entries={}", listing.len()); }
        if !listing.is_empty() {
            if listing.contains_key(&id) {
                self.get(&id)?;
                return Ok("Known fixture verified by GET; no PUT");
            }
            if listing.len() == 1 {
                let existing = self.get(listing.keys().next().unwrap())?;
                return Ok(if existing.len() == 128 {
                    "Unidentified 128-byte object passed digest check; no PUT"
                } else { "Other object passed digest check; no PUT" });
            }
            return Ok("Multiple other objects present; no PUT");
        }
        // A listing may lag a direct GET. Do not send a PUT if GET is uncertain.
        match self.get(&id) {
            Ok(_) => return Ok("Known fixture readable but absent from listing; no PUT"),
            Err(Error::Http(404)) => (),
            Err(e) => return Err(e),
        }
        match self.put_checked(&fixture) {
            Ok(_) => (),
            Err(e @ Error::PendingVerification(_)) => {
                for delay in [2, 5, 10] {
                    if self.trace { eprintln!("Still unconfirmed; GET in {delay}s (no PUT)"); }
                    #[cfg(not(test))]
                    std::thread::sleep(Duration::from_secs(delay));
                    match self.verify_pending(&id) {
                        Ok(_) => return Ok("Known fixture verified by delayed GET"),
                        Err(Error::PendingVerification(_)) => (),
                        Err(other) => return Err(other),
                    }
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
        Ok(if self.list()?.contains_key(&id) {
            "Known fixture verified by GET and listing"
        } else { "Known fixture verified by GET; listing not yet confirmed" })
    }

    /// Recover an ambiguous PUT with a single read, without resending the body.
    pub fn put_checked(&self, ciphertext: &[u8]) -> Result<String> {
        let id = object_id(ciphertext);
        if ciphertext.len() > LIMIT { return Err(Error::TooLarge); }
        self.remember(&id)?;
        match self.send("PUT", &id, ciphertext) {
            Ok((201 | 412 | 408 | 429 | 500..=599, _)) |
            Err(Error::Timeout | Error::Transport | Error::Connect) => {
                self.verify_pending(&id)?;
                Ok(id)
            }
            Ok((status, _)) => {
                if (400..500).contains(&status) { self.forget(&id)?; }
                Err(Error::Http(status))
            }
            Err(e) => Err(e),
        }
    }

    pub fn put(&self, ciphertext: &[u8]) -> Result<String> {
        self.put_checked(ciphertext)
    }
}

#[derive(Deserialize)]
struct Multi { response: Vec<Entry> }
#[derive(Deserialize)]
struct Entry { href: String, propstat: Vec<Stat> }
#[derive(Deserialize)]
struct Stat { status: String, prop: Properties }
#[derive(Deserialize)]
struct Properties { getetag: Option<String>, resourcetype: Option<Resource> }
#[derive(Deserialize)]
struct Resource { collection: Option<()> }

fn parse_listing(base: &str, body: &[u8]) -> Result<Index> {
    let multi: Multi = quick_xml::de::from_reader(body).map_err(|_| Error::InvalidListing)?;
    let mut index = Index::new();
    let mut root = false;
    for entry in multi.response {
        let path = if base.ends_with("/AZSync-PoC/") {
            "/AZSync-PoC/"
        } else if base.ends_with("/AZSync-Encrypted-v1/") {
            "/AZSync-Encrypted-v1/"
        } else { "/" };
        let id = if entry.href == base.trim_end_matches('/') ||
            (path != "/" && entry.href == path.trim_end_matches('/')) {
            ""
        } else {
            entry.href.strip_prefix(base).or_else(|| entry.href.strip_prefix(path))
                .ok_or(Error::InvalidListing)?
        };
        let mut ok = false;
        let mut collection = false;
        let mut tag = None;
        for stat in entry.propstat {
            match stat.status.split_whitespace().nth(1) {
                Some("200") => {
                    ok = true;
                    collection |= stat.prop.resourcetype.is_some_and(|r| r.collection.is_some());
                    if let Some(t) = stat.prop.getetag { tag = Some(t); }
                }
                Some("404") => (),
                _ => return Err(Error::InvalidListing),
            }
        }
        if !ok { return Err(Error::InvalidListing); }
        if id.is_empty() && collection && !root {
            root = true;
        } else if collection || !valid(id) || index.insert(id.to_owned(), tag).is_some() {
            return Err(Error::InvalidListing);
        }
    }
    if !root { return Err(Error::InvalidListing); }
    Ok(index)
}

pub fn changed<'a>(before: &Index, after: &'a Index) -> Vec<&'a str> {
    after.iter().filter(|(id, tag)| {
        tag.as_ref().is_none_or(|t| !t.starts_with('"') || !t.ends_with('"'))
            || before.get(*id) != Some(*tag)
    }).map(|(id, _)| id.as_str()).collect()
}

#[cfg(test)]
mod tests;
