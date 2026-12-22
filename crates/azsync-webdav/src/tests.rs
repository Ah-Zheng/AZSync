use super::*;
use std::sync::{Arc, Mutex, Barrier};

fn client(region: Region, f: impl Fn(Request) -> Result<Reply> + Send + Sync + 'static) -> WebDav {
    let mut dav = WebDav::new(region, "test".into(), "fixture".into()).unwrap();
    dav.mock = Some(Box::new(f));
    dav
}

fn xml(entries: &str) -> Vec<u8> {
    format!(r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/AZSync-PoC/</D:href>
        <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
        <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>{entries}</D:multistatus>"#).into_bytes()
}

fn entry(id: &str, tag: &str) -> String {
    format!("<D:response><D:href>/AZSync-PoC/{id}</D:href><D:propstat><D:prop>
        <D:getetag>{tag}</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>")
}

#[test]
fn endpoints_auth_and_errors() {
    for (region, host) in [(Region::Us,"webdav.pcloud.com"), (Region::Eu,"ewebdav.pcloud.com")] {
        let dav = client(region, move |req| {
            assert_eq!(req.url().host_str(), Some(host));
            assert_eq!(req.url().scheme(), "https");
            assert_eq!(req.url().path(), "/AZSync-PoC/");
            assert!(req.headers()["authorization"].is_sensitive());
            assert_eq!(req.method(), "OPTIONS");
            Ok((401, vec![]))
        });
        assert_eq!(dav.options(), Err(Error::Http(401)));
        assert_eq!(dav.get("../outside"), Err(Error::InvalidInput));
    }
}

#[test]
fn collection_and_failed_listings() {
    let dav = client(Region::Us, |req| match req.method().as_str() {
        "MKCOL" => Ok((405,vec![])),
        "PROPFIND" => {
            assert_eq!(req.headers()["Depth"],"1");
            Ok((207,xml("")))
        }
        _ => panic!()
    });
    dav.create_collection().unwrap();
    for bad in [xml(&entry("../other","x")), xml(&entry(&"a".repeat(64),"x").replace("200 OK","403 Forbidden")),
                b"<truncated>".to_vec(), xml(&entry(&"a".repeat(64),"x").repeat(2))] {
        assert_eq!(parse_listing(&dav.base,&bad),Err(Error::InvalidListing));
    }
}

#[test]
fn ten_thousand_etags() {
    let base = "https://webdav.pcloud.com/AZSync-PoC/";
    let entries: String = (0..10000).map(|i| entry(&format!("{i:064x}"),"&quot;one&quot;")).collect();
    let bytes = xml(&entries);
    let old = parse_listing(base,&bytes).unwrap();
    assert_eq!(old.len(),10000);
    let mut next = old.clone();
    assert!(changed(&old,&next).is_empty());
    next.insert(format!("{:064x}",0),Some("\"two\"".into()));
    assert_eq!(changed(&old,&next).len(),1);
    next.insert(format!("{:064x}",1),None);
    next.insert(format!("{:064x}",2),Some("W/\"one\"".into()));
    next.remove(&format!("{:064x}",3));
    assert_eq!(changed(&old,&next).len(),3);
    println!("10000-entry mock XML bytes: {}",bytes.len());
}

type Store = Arc<Mutex<BTreeMap<String,Vec<u8>>>>;
fn mock(store: Store, lose_reply: bool) -> WebDav {
    client(Region::Us, move |req| {
        let id = req.url().path().split('/').next_back().unwrap().to_owned();
        let mut objects = store.lock().unwrap();
        match req.method().as_str() {
            "OPTIONS" => Ok((204,vec![])),
            "MKCOL" => Ok((201,vec![])),
            "PUT" => {
                assert_eq!(req.headers()["If-None-Match"],"*");
                if objects.contains_key(&id) { return Ok((412,vec![])); }
                objects.insert(id,req.body().unwrap().as_bytes().unwrap().to_vec());
                if lose_reply { Err(Error::Transport) } else { Ok((201,vec![])) }
            }
            "GET" => Ok((200,objects[&id].clone())),
            "PROPFIND" => Ok((207,xml(&objects.keys().map(|id|entry(id,"\"v1\"")).collect::<String>()))),
            _ => panic!()
        }
    })
}

#[test]
fn retry_response_loss_and_collision() {
    let store = Store::default();
    let dav = mock(store.clone(),true);
    dav.options().unwrap();
    dav.create_collection().unwrap();
    assert_eq!(dav.put(b"fixture"),Ok(object_id(b"fixture")));
    let id = dav.put(b"fixture").unwrap();
    assert_eq!(dav.list().unwrap().len(),1);
    store.lock().unwrap().insert(id, vec![0]);
    assert_eq!(dav.put(b"fixture"),Err(Error::Mismatch));
    let unsafe_server = client(Region::Us, |_| Ok((204,vec![])));
    assert_eq!(unsafe_server.put(b"fixture"),Err(Error::Http(204)));
}

#[test]
fn concurrent_publishers() {
    let store = Store::default();
    let barrier = Barrier::new(3);
    std::thread::scope(|s| {
        for bytes in [b"A",b"B",b"A"] {
            let dav = mock(store.clone(),false);
            let gate = &barrier;
            s.spawn(move || { gate.wait(); dav.put(bytes).unwrap(); });
        }
    });
    assert_eq!(mock(store,false).list().unwrap().len(),2);
}

#[test]
fn encrypted_roundtrip_through_independent_object_reader() {
    use ring::aead::{Aad, LessSafeKey, UnboundKey, AES_256_GCM, Nonce};
    use ring::rand::{SecureRandom,SystemRandom};
    let store = Store::default();
    let dav = mock(store.clone(),false);
    let rng = SystemRandom::new();
    let mut secret = [0;32];
    let mut nonce = [0;12];
    rng.fill(&mut secret).unwrap();
    rng.fill(&mut nonce).unwrap();
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM,&secret).unwrap());
    let mut bytes = b"private-location".to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce),Aad::from(b"vault"),&mut bytes).unwrap();
    let sealed = [nonce.as_slice(),&bytes].concat();
    let id = dav.put(&sealed).unwrap();
    let raw = store.lock().unwrap()[&id].clone();
    assert_eq!(raw,dav.get(&id).unwrap());
    assert!(!raw.windows(16).any(|w|w==b"private-location"));
    let mut copy = raw[12..].to_vec();
    let iv = Nonce::try_assume_unique_for_key(&raw[..12]).unwrap();
    assert_eq!(key.open_in_place(iv,Aad::from(b"vault"),&mut copy).unwrap(),b"private-location");
}

#[test]
fn switch_transport_preserves_existing_ids_and_checks_vault_identity() {
    // Simulated native API exposes provider file IDs independently from object names.
    let store = Store::default();
    let dav = mock(store.clone(),false);
    let header = dav.put(b"opaque vault A header").unwrap();
    let object = dav.put(b"opaque object A").unwrap();
    let original = store.lock().unwrap().clone();
    let native: BTreeMap<usize,_> = original.iter().enumerate().collect();
    let lookup = |name: &str| native.values().find(|(key,_)| key.as_str() == name)
        .map(|(_,bytes)| bytes.as_slice());
    assert!(lookup(&object_id(b"opaque vault B header")).is_none());
    assert_eq!(lookup(&header),Some(b"opaque vault A header".as_slice()));
    assert_eq!(lookup(&object).unwrap(),dav.get(&object).unwrap());
    assert_eq!(*store.lock().unwrap(),original);
    let new_bytes = b"opaque object B".to_vec();
    let id = object_id(&new_bytes);
    store.lock().unwrap().insert(id.clone(),new_bytes.clone());
    assert_eq!(dav.get(&id).unwrap(),new_bytes);
    assert_eq!(dav.list().unwrap().len(),3);
}

#[test]
fn lost_creation_reply_requires_read_only_recheck() {
    let dav = client(Region::Us, |req| match req.method().as_str() {
        "OPTIONS" => Ok((200, vec![])),
        "MKCOL" => {
            assert_eq!(req.headers()["Content-Length"], "0");
            assert!(req.body().is_none());
            Err(Error::Timeout)
        },
        "PROPFIND" => Ok((207, xml(""))),
        _ => panic!("unexpected write"),
    }).diagnostics().unwrap();
    dav.options().unwrap();
    assert!(dav.create_and_check().unwrap().is_empty());
}

#[test]
fn missing_after_timeout_does_not_repeat_mkcol() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    let dav = client(Region::Us, move |req| {
        log.lock().unwrap().push(req.method().to_string());
        match req.method().as_str() {
            "MKCOL" => Err(Error::Timeout),
            "PROPFIND" => Ok((404, vec![])),
            _ => panic!("unexpected request"),
        }
    });
    assert_eq!(dav.create_and_check(), Err(Error::Timeout));
    assert_eq!(*requests.lock().unwrap(), ["MKCOL", "PROPFIND", "PROPFIND"]);
}

#[test]
fn root_probe_and_collection_use_distinct_paths() {
    let dav = client(Region::Eu, |req| {
        assert_eq!(req.url().host_str(),Some("ewebdav.pcloud.com"));
        match (req.method().as_str(),req.url().path()) {
            ("PROPFIND","/") => {
                assert_eq!(req.headers()["Depth"],"0");
                Ok((207,String::from_utf8(xml("")).unwrap().replace("/AZSync-PoC/","/").into_bytes()))
            }
            ("MKCOL","/AZSync-PoC") => Ok((201,vec![])),
            ("PROPFIND","/AZSync-PoC/") => {
                assert_eq!(req.headers()["Depth"],"1");
                Ok((207,String::from_utf8(xml("")).unwrap().replace("/AZSync-PoC/","/AZSync-PoC").into_bytes()))
            }
            _ => panic!("unexpected path"),
        }
    });
    dav.check_root().unwrap();
    assert!(dav.create_and_check().unwrap().is_empty());
    assert_eq!(dav.get("/"),Err(Error::InvalidInput));
}

#[test]
fn root_probe_rejects_unrelated_collection_or_auth_failure() {
    let dav = client(Region::Us, |_| Ok((207,xml(""))));
    assert_eq!(dav.check_root(),Err(Error::InvalidListing));
    let denied = client(Region::Us, |_| Ok((401,vec![])));
    assert_eq!(denied.check_root(),Err(Error::Http(401)));
}

#[test]
fn ambiguous_upload_rechecks_only_the_generated_object() {
    for present in [true, false] {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dav = client(Region::Us, move |req| {
            assert_eq!(req.url().path(),format!("/AZSync-PoC/{}",object_id(b"fixture")));
            log.lock().unwrap().push(req.method().to_string());
            match req.method().as_str() {
                "PUT" => Err(Error::Timeout),
                "GET" if present => Ok((200,b"fixture".to_vec())),
                "GET" => Ok((404,vec![])),
                _ => panic!("unexpected request"),
            }
        });
        let expected = if present { Ok(object_id(b"fixture")) } else { Err(Error::PendingVerification(object_id(b"fixture"))) };
        assert_eq!(dav.put_checked(b"fixture"),expected);
        assert_eq!(*requests.lock().unwrap(), ["PUT","GET"]);
    }
}

#[test]
fn fallback_only_on_missing_collection() {
    let dav = client(Region::Us, |req| {
        assert_eq!(req.method(),"PROPFIND");
        match req.url().path() {
            "/AZSync-PoC/" => Ok((404, vec![])),
            "/AZSync-PoC" => Ok((207,xml(""))),
            _ => panic!(),
        }
    });
    assert!(dav.list().unwrap().is_empty());
    let denied = client(Region::Us, |req| {
        assert_eq!(req.url().path(),"/AZSync-PoC/");
        Ok((403,vec![]))
    });
    assert_eq!(denied.list(),Err(Error::Http(403)));
}

#[test]
fn opt_in_discovery_only_reports_target() {
    for (name,expected) in [("AZSync-PoC",Visibility::ExactFolder),
        ("azsync-poc",Visibility::CaseMismatch),("private",Visibility::NotListed), ("AZSync%2DPoC",Visibility::ExactFolder), ("ObsidianVault",Visibility::NotListed), ("AZSync-PoC%20",Visibility::NotListed)] {
        let dav = client(Region::Us, move |req| {
            assert_eq!(req.url().path(),"/");
            assert_eq!(req.headers()["Depth"],"1");
            assert_eq!(req.method(),"PROPFIND");
            let root = String::from_utf8(xml("")).unwrap().replace("/AZSync-PoC/","/");
            let child = root.split_once("<D:response>").unwrap().1.split_once("</D:response>").unwrap().0;
            let child = child.replace(">/</D:href>",&format!(">/{name}/</D:href>"));
            Ok((207,root.replace("</D:multistatus>",&format!("<D:response>{child}</D:response></D:multistatus>")).into_bytes()))
        });
        let report = dav.locate().unwrap();
        assert_eq!(report.target,expected);
        assert_eq!(report.children,1);
        assert_eq!(report.folders,1);
        assert_eq!(report.obsidian_vault,name == "ObsidianVault");
        assert_eq!(report.encoded_target,name == "AZSync%2DPoC");
        assert_eq!(report.similar_name,name == "AZSync-PoC%20");
    }
}

#[test]
fn root_only_does_not_claim_account_visibility() {
    let dav = client(Region::Us, |_| Ok((207,String::from_utf8(xml("")).unwrap()
        .replace("/AZSync-PoC/","/").into_bytes())));
    let report = dav.locate().unwrap();
    assert_eq!(report.children,0);
    assert_eq!(report.target,Visibility::NotListed);
    assert!(!report.obsidian_vault);
}

#[test]
fn stable_probe_verifies_previous_random_upload_without_writing() {
    let store = Store::default();
    store.lock().unwrap().insert(object_id(&[1;128]),vec![1;128]);
    let dav = mock(store.clone(),false);
    assert!(dav.check_upload().unwrap().starts_with("Unidentified 128-byte"));
    assert_eq!(store.lock().unwrap().len(),1);
}

#[test]
fn stable_probe_waits_for_visibility_without_republishing() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let calls = log.clone();
    let dav = client(Region::Us, move |req| {
        let mut history = calls.lock().unwrap();
        history.push(req.method().to_string());
        match req.method().as_str() {
            "PROPFIND" => Ok((207,xml(""))),
            "GET" if history.len() >= 5 => Ok((200,vec![0x5a;128])),
            "GET" => Ok((404,vec![])),
            "PUT" => {
                assert_eq!(req.headers()["If-None-Match"],"*");
                assert_eq!(req.headers()["Content-Length"],"128");
                assert_eq!(req.timeout(),Some(&Duration::from_secs(90)));
                Err(Error::Timeout)
            }
            _ => panic!(),
        }
    }).diagnostics().unwrap();
    assert!(dav.check_upload().unwrap().contains("delayed GET"));
    assert!(dav.check_upload().unwrap().contains("no PUT"));
    assert_eq!(*log.lock().unwrap(),["PROPFIND","GET","PUT","GET","GET","PROPFIND","GET"]);
}

#[test]
fn plain_control_only_writes_one_fresh_random_fixture() {
    let store = Store::default();
    let saved = store.clone();
    let dav = client(Region::Us, move |req| {
        let mut files = saved.lock().unwrap();
        let id = req.url().path().split('/').next_back().unwrap().to_owned();
        match req.method().as_str() {
            "PROPFIND" => Ok((207,xml(&files.keys().map(|k| entry(k,"\"1\"")).collect::<String>()))),
            "GET" => Ok(files.get(&id).map(|v|(200,v.clone())).unwrap_or((404,vec![]))),
            "PUT" => {
                assert!(!req.headers().contains_key("if-none-match"));
                let data = req.body().unwrap().as_bytes().unwrap();
                assert_eq!(data.len(),128);
                assert_eq!(object_id(data),id);
                assert!(files.insert(id,data.to_vec()).is_none());
                Ok((201,vec![]))
            }
            _ => panic!(),
        }
    });
    assert_eq!(dav.probe_plain_fixture(),Err(Error::InvalidInput));
    let dav = dav.diagnostics().unwrap();
    assert!(dav.probe_plain_fixture().unwrap().contains("verified"));
    assert!(dav.probe_plain_fixture().unwrap().contains("no PUT"));
    assert_eq!(store.lock().unwrap().len(),1);
}

#[test]
fn plain_control_fails_closed_on_inconclusive_preflight() {
    let dav = client(Region::Us, |req| match req.method().as_str() {
        "PROPFIND" => Ok((207,xml(""))),
        "GET" => Err(Error::Timeout),
        _ => panic!("unexpected write"),
    }).diagnostics().unwrap();
    assert_eq!(dav.probe_plain_fixture(),Err(Error::Timeout));
}

#[test]
fn audit_classifies_without_writes() {
    let dav = client(Region::Us, |req| {
        let blobs = [vec![0x5a;128], vec![1;128], vec![2;45], vec![3;128], vec![4;128]];
        match req.method().as_str() {
            "PROPFIND" => Ok((207,xml(&blobs.iter().map(|b|entry(&object_id(b), "v")).collect::<String>()))),
            "GET" => {
                let b = blobs.iter().find(|b| req.url().path().ends_with(&object_id(b))).unwrap();
                match b[0] {
                    3 => Ok((200,vec![])),
                    4 => Ok((404,vec![])),
                    _ => Ok((200,b.clone())),
                }
            }
            _ => panic!("audit must never write"),
        }
    });
    assert_eq!(dav.audit().unwrap(), Audit {listed:5, verified_128:2, known_fixture:true,
        other_size:1,digest_mismatch:1,missing:1,unavailable:0});
}

#[test]
fn audit_empty_collection_never_publishes() {
    let dav = client(Region::Us, |req| {
        assert_eq!(req.method(),"PROPFIND");
        Ok((207,xml("")))
    });
    assert_eq!(dav.audit().unwrap(), Audit::default());
}

#[test]
fn late_visibility_survives_restart_and_only_verifies_by_get() {
    let dir = std::env::temp_dir().join(format!("azsync-receipts-{}-{:?}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let bytes = [0x5a;128];
    let id = object_id(&bytes);
    let first = client(Region::Us, |req| match req.method().as_str() {
        "PUT" => Err(Error::Timeout),
        "GET" => Ok((404,vec![])),
        _ => panic!(),
    }).with_receipts(&dir);
    assert_eq!(first.put(&bytes),Err(Error::PendingVerification(id.clone())));
    drop(first);
    let other = client(Region::Eu, |_| panic!()).with_receipts(&dir);
    assert!(other.pending().unwrap().is_empty());
    for (status, body, expected) in [
        (404, vec![], Err(Error::PendingVerification(id.clone()))),
        (200, vec![0;128], Err(Error::Mismatch)),
        (200, bytes.to_vec(), Ok(())),
    ] {
        let next = client(Region::Us, move |req| {
            assert_eq!(req.method(),"GET");
            Ok((status,body.clone()))
        }).with_receipts(&dir);
        assert_eq!(next.pending().unwrap(),vec![id.clone()]);
        assert_eq!(next.put(&bytes),Err(Error::PendingVerification(id.clone())));
        assert_eq!(next.verify_pending(&id),expected);
        assert_eq!(next.pending().unwrap().is_empty(),expected.is_ok());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn encrypted_collection_never_uses_plain_fixture_namespace() {
    let mut remote = EngineCollection::new(Region::Us,"test".into(),"fixture".into()).unwrap();
    remote.0.mock = Some(Box::new(|req| {
        assert_eq!(req.url().host_str(),Some("webdav.pcloud.com"));
        assert!(req.url().path().starts_with("/AZSync-Encrypted-v1/"));
        let id = object_id(b"sealed");
        match req.method().as_str() {
            "PROPFIND" => Ok((207,String::from_utf8(xml(&entry(&id,"\"v1\""))).unwrap()
                .replace("/AZSync-PoC/","/AZSync-Encrypted-v1/").into_bytes())),
            "PUT" => {
                assert_eq!(req.headers()["If-None-Match"],"*");
                Ok((201,vec![]))
            }
            "GET" => Ok((200,b"sealed".to_vec())),
            _ => panic!(),
        }
    }));
    let id = remote.publish(b"sealed").unwrap();
    assert!(remote.list().unwrap().contains_key(&id));
    assert!(parse_listing(&remote.0.base,&xml("")).is_err());
}
