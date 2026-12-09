//! Hybrid logical clock stamps, `<ms:012x>-<ctr:04x>-<device>`: they sort as text, never go
//! backwards on one device, and never fall behind a stamp this device has seen, so a wrong
//! system clock only decides truly simultaneous edits.

/// Milliseconds and counter of a stamp; `(0, 0)` for an empty or unreadable one.
fn parts(stamp: &str) -> (u64, u64) {
    let mut it = stamp.split('-');
    let ms = it
        .next()
        .and_then(|s| u64::from_str_radix(s, 16).ok())
        .unwrap_or(0);
    let ctr = it
        .next()
        .and_then(|s| u64::from_str_radix(s, 16).ok())
        .unwrap_or(0);
    (ms, ctr)
}

fn make(ms: u64, ctr: u64, device: &str) -> String {
    format!("{ms:012x}-{:04x}-{device}", ctr.min(0xffff))
}

/// The next stamp for a local change, after `last` (this device's latest, local or seen).
pub fn next(last: &str, now_ms: u64, device: &str) -> String {
    let (ms, ctr) = parts(last);
    if now_ms > ms {
        make(now_ms, 0, device)
    } else {
        make(ms, ctr + 1, device)
    }
}

/// `last` moved past a stamp seen from a peer (ignores the peer's device part).
pub fn observe(last: &str, seen: &str, device: &str) -> String {
    if parts(seen) > parts(last) {
        let (ms, ctr) = parts(seen);
        make(ms, ctr, device)
    } else {
        last.to_string()
    }
}

/// The device that wrote a stamp.
pub fn device(stamp: &str) -> &str {
    stamp.splitn(3, '-').nth(2).unwrap_or("")
}

/// Milliseconds a stamp is ahead of `now_ms` (for "a peer's clock is ahead" warnings).
pub fn ahead_ms(stamp: &str, now_ms: u64) -> u64 {
    parts(stamp).0.saturating_sub(now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_sort_and_never_go_back() {
        let a = next("", 1_000, "aaaa");
        let b = next(&a, 900, "aaaa"); // clock went back
        assert!(b > a);
        let seen = next("", 5_000, "bbbb"); // a peer a little ahead
        let c = next(&observe(&b, &seen, "aaaa"), 1_001, "aaaa");
        assert!(c > seen, "a later local edit beats what was seen");
        assert_eq!(device(&c), "aaaa");
        assert_eq!(ahead_ms(&seen, 1_000), 4_000);
    }
}
