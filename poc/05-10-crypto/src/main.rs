// Fixed public fixture only. Never pass secrets through argv.
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use std::io::{self, Read, Write};

fn main() {
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[7; 32]).unwrap());
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes).unwrap();
    let aad = Aad::from(b"fixture/app/profile/locations/1");
    let nonce = Nonce::assume_unique_for_key([3; 12]);
    if std::env::args().nth(1).as_deref() == Some("seal") {
        assert_eq!(bytes, "測試".as_bytes());
        key.seal_in_place_append_tag(nonce, aad, &mut bytes).unwrap();
        io::stdout().write_all(&bytes).unwrap();
    } else {
        match key.open_in_place(nonce, aad, &mut bytes) {
            Ok(data) => io::stdout().write_all(data).unwrap(),
            Err(_) => std::process::exit(1),
        }
    }
}
