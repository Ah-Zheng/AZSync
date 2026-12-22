//! Phase 0 only. One record, four fixed version IDs. Each nibble is a parent set.
//! The low four bits of each replica mask describe all known versions.
pub const INVALID: u32 = 0xffff_ffff;

/// Packed result: heads | (upload << 4) | (download << 8) | (divergent << 12).
#[unsafe(no_mangle)]
pub extern "C" fn plan(graph: u32, local: u32, remote: u32) -> u32 {
    if graph > 0xffff || (local | remote) > 15 {
        return INVALID;
    }
    let all = local | remote;
    let mut remaining = all;
    let mut heads = all;
    for i in 0..4 {
        let bit = 1 << i;
        let parents = (graph >> (4 * i)) & 15;
        if (all & bit == 0 && parents != 0) ||
           [local, remote].iter().any(|mask| mask & bit != 0 && parents & !mask != 0) {
            return INVALID;
        }
        heads &= !parents;
    }
    // Remove roots repeatedly. A remaining cycle makes the history invalid.
    for _ in 0..4 {
        for i in 0..4 {
            if ((graph >> (4 * i)) & remaining) == 0 {
                remaining &= !(1 << i);
            }
        }
    }
    if remaining != 0 {
        return INVALID;
    }
    heads | ((local & !remote) << 4) | ((remote & !local) << 8) | (u32::from(heads.count_ones() > 1) << 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_and_merge() {
        assert_eq!(plan(0x110, 3, 5), 0x1426);
        assert_eq!(plan(0x6110, 15, 7), 0x88);
        assert_eq!(plan(0x6110, 15, 15), 8);
    }

    #[test]
    fn invalid_history() {
        assert_eq!(plan(0x12, 3, 3), INVALID);
        assert_eq!(plan(0x10, 2, 1), INVALID);
    }

    #[test]
    fn symmetry() {
        for graph in [0, 0x110, 0x6110, 0x842, 0x4210] {
            for a in 0..16 {
                for b in 0..16 {
                    let x = plan(graph, a, b);
                    let y = plan(graph, b, a);
                    assert_eq!(x & 0x100f, y & 0x100f);
                    assert_eq!((x >> 4) & 15, (y >> 8) & 15);
                }
            }
        }
    }
}

/// Production-sized history uses stable identifiers, independent of the four-slot FFI demo.
pub mod history;
