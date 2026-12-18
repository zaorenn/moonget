//! A limit on how fast all downloads together may go (bytes a second, none by default): set while a focus session runs in the
//! launcher (foolmoon_core::focus), so a call, a game or the work at hand keeps the line. One bucket for every connection of
//! every download: a read takes its bytes from it, and waits while it is empty. Without a limit a read costs one atomic load.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static LIMIT: AtomicU64 = AtomicU64::new(0);
/// (when it was last filled, what it holds): it holds at most a quarter second's worth, so a burst stays small.
static BUCKET: Mutex<Option<(Instant, f64)>> = Mutex::new(None);

/// Bytes a second for all downloads together; 0 for none.
pub fn set_limit(bytes_a_second: u64) {
    LIMIT.store(bytes_a_second, Ordering::Relaxed);
    *BUCKET.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn limit() -> u64 {
    LIMIT.load(Ordering::Relaxed)
}

/// How long to wait before `n` more bytes, with the bucket as it is: and the bucket after. Pure.
fn owed(bucket: Option<(Instant, f64)>, limit: u64, n: usize, now: Instant) -> (Duration, (Instant, f64)) {
    let rate = limit as f64;
    let most = rate / 4.0;
    let (at, held) = bucket.unwrap_or((now, most));
    let held = (held + now.saturating_duration_since(at).as_secs_f64() * rate).min(most) - n as f64;
    if held >= 0.0 {
        (Duration::ZERO, (now, held))
    } else {
        (Duration::from_secs_f64(-held / rate), (now, held))
    }
}

/// Takes `n` bytes read from the bucket, waiting as long as the limit asks.
pub fn take(n: usize) {
    let limit = LIMIT.load(Ordering::Relaxed);
    if limit == 0 || n == 0 {
        return;
    }
    let wait = {
        let mut b = BUCKET.lock().unwrap_or_else(|e| e.into_inner());
        let (wait, next) = owed(*b, limit, n, Instant::now());
        *b = Some(next);
        wait
    };
    if !wait.is_zero() {
        std::thread::sleep(wait.min(Duration::from_secs(2)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_bucket_lets_a_little_through_then_paces_the_rest() {
        let t = Instant::now();
        // 1 MB/s: a quarter second's worth goes at once
        let (w, b) = owed(None, 1 << 20, 200 << 10, t);
        assert_eq!(w, Duration::ZERO);
        // the next 512 KB owe about the half second the bucket lacks
        let (w, b) = owed(Some(b), 1 << 20, 512 << 10, t);
        assert!((w.as_secs_f64() - 0.445).abs() < 0.01, "{w:?}");
        // half a second later it is paid
        let (w, _) = owed(Some(b), 1 << 20, 1, t + Duration::from_millis(500));
        assert_eq!(w, Duration::ZERO);
    }

    #[test]
    fn many_reads_go_at_the_limit() {
        // 10 seconds of 64 KB reads at 256 KB/s: what went through over the time the waits add up to
        let (mut b, mut t, mut sent) = (None, Instant::now(), 0usize);
        let start = t;
        for _ in 0..100 {
            let (w, next) = owed(b, 256 << 10, 64 << 10, t);
            b = Some(next);
            t += w;
            sent += 64 << 10;
        }
        let rate = sent as f64 / t.duration_since(start).as_secs_f64();
        assert!((rate / (256u64 << 10) as f64 - 1.0).abs() < 0.05, "{rate}");
    }
}
