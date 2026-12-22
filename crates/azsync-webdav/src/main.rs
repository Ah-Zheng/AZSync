// Run via poc/webdav.py. Credentials arrive only over stdin.
use azsync_webdav::{Error, Region, WebDav};
use ring::rand::{SecureRandom, SystemRandom};
use std::io::{self, BufRead};

fn probe() -> Result<(), Error> {
    let mut args = std::env::args().skip(1);
    let region = match args.next().as_deref() {
        Some("us") => Region::Us,
        Some("eu") => Region::Eu,
        _ => return Err(Error::InvalidInput),
    };
    let mode = args.next();
    let (write, create) = match mode.as_deref() {
        Some("--write-fixture") => (true, true),
        Some("--existing-only") => (true, false),
        None | Some("--verify-pending") | Some("--audit") | Some("--plain-fixture") | Some("--check-upload") | Some("--diagnose") => (false, false),
        _ => return Err(Error::InvalidInput),
    };
    if args.next().is_some() { return Err(Error::InvalidInput); }
    let mut lines = io::stdin().lock().lines();
    let mut field = || lines.next().and_then(Result::ok).ok_or(Error::InvalidInput);
    let dav = WebDav::new(region, field()?, field()?)?.diagnostics()?
        .with_receipts(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.poc-receipts").as_path());
    if mode.as_deref() == Some("--audit") {
        let summary = dav.audit()?;
        println!("Read-only audit: {summary:?}");
        if summary.digest_mismatch + summary.missing + summary.unavailable > 0 {
            return Err(Error::Mismatch);
        }
        return Ok(());
    }
    if write || matches!(mode.as_deref(), Some("--verify-pending" | "--plain-fixture" | "--check-upload")) {
        let pending = dav.pending()?;
        if !pending.is_empty() || mode.as_deref() == Some("--verify-pending") {
            let mut remaining = 0;
            for id in &pending {
                match dav.verify_pending(id) {
                    Ok(()) => (),
                    Err(Error::PendingVerification(_)) => remaining += 1,
                    Err(e) => return Err(e),
                }
            }
            println!("No PUT. Verified={} pending={remaining}", pending.len()-remaining);
            if remaining > 0 { std::process::exit(2); }
            return Ok(());
        }
    }
    if let Err(e) = dav.options() {
        if !matches!(e, Error::Http(404 | 405 | 501)) { return Err(e); }
    }
    dav.check_root()?;
    if mode.as_deref() == Some("--diagnose") {
        eprintln!("Checking / (Depth 1, redacted summary)");
        println!("Root summary: {:?}", dav.locate()?);
        return Ok(());
    }
    if mode.as_deref() == Some("--plain-fixture") {
        println!("{}", dav.probe_plain_fixture()?);
        return Ok(());
    }
    if mode.as_deref() == Some("--check-upload") {
        println!("{}", dav.check_upload()?);
        return Ok(());
    }
    let list = match dav.list() {
        Ok(index) => index,
        Err(Error::Http(404)) if create => {
            dav.create_and_check()?
        }
        Err(e) => return Err(e),
    };
    println!("PROPFIND entries={}", list.len());
    if write && !list.is_empty() {
        eprintln!("Nonempty collection: no PUT. Use --audit for read-only verification.");
        return Ok(());
    }
    if write {
        let mut fixture = [0; 128];
        SystemRandom::new().fill(&mut fixture).map_err(|_| Error::InvalidInput)?;
        let id = dav.put_checked(&fixture)?;
        println!("First fixture upload verified by GET");
        if !dav.list()?.contains_key(&id) {
            println!("Verified by GET; directory listing pending");
            return Ok(());
        }
        println!("Random fixture verified and retained");
    }
    Ok(())
}

fn main() {
    if let Err(e) = probe() {
        if matches!(e, Error::PendingVerification(_)) {
            eprintln!("PendingVerification: receipt saved; use --verify-pending later.");
            std::process::exit(2);
        }
        eprintln!("WebDAV probe failed: {e:?}");
        std::process::exit(1)
    }
}
