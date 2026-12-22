// Isolated ABI probe. Each poll processes one deterministic graph.
use std::sync::Mutex;

#[path = "../../crates/azsync-core/src/lib.rs"]
mod core;

static JOB: Mutex<Option<u32>> = Mutex::new(None);

#[unsafe(no_mangle)]
pub extern "C" fn start() -> i32 {
    let mut slot = JOB.lock().unwrap();
    if slot.is_some() {
        return -2;
    }
    *slot = Some(0);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn step(cancel: i32) -> i32 {
    let mut slot = JOB.lock().unwrap();
    let Some(n) = *slot else { return -1 };
    if cancel != 0 {
        *slot = None;
        return -3;
    }
    if core::plan(0x110, 3, 5) != 0x1426 {
        *slot = None;
        return -4;
    }
    *slot = (n < 2).then_some(n + 1);
    (n + 1) as i32
}

#[test]
fn cancel_and_restart() {
    assert_eq!(step(0), -1);
    assert_eq!(start(), 0);
    assert_eq!(start(), -2);
    assert_eq!(step(0), 1);
    assert_eq!(step(1), -3);
    assert_eq!(step(0), -1);
    assert_eq!(start(), 0);
    assert_eq!([step(0), step(0), step(0), step(0)], [1, 2, 3, -1]);
}
