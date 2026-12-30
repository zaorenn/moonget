//! A limit on how fast all downloads together may go (bytes a second, none by default): set while a focus session runs in the
//! launcher (foolmoon_core::focus), so a call, a game or the work at hand keeps the line. One bucket for every connection of
//! every download: a read takes its bytes from it, and waits while it is empty. Without a limit a read costs one atomic load.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static USER_LIMIT: AtomicU64 = AtomicU64::new(0);
static FOCUS_LIMIT: AtomicU64 = AtomicU64::new(0);
static LIMIT: AtomicU64 = AtomicU64::new(0);
/// (when it was last filled, what it holds): it holds at most a quarter second's worth, so a burst stays small.
static BUCKET: Mutex<Option<(Instant, f64)>> = Mutex::new(None);

fn effective_limit(user: u64, focus: u64) -> u64 {
    match (user, focus) {
        (0, f) => f,
        (u, 0) => u,
        (u, f) => u.min(f),
    }
}

fn recompute() {
    let eff = effective_limit(USER_LIMIT.load(Ordering::Relaxed), FOCUS_LIMIT.load(Ordering::Relaxed));
    LIMIT.store(if HALVED.load(Ordering::Relaxed) && eff > 0 { (eff / 2).max(1) } else { eff }, Ordering::Relaxed);
    *BUCKET.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// User-configured limit in bytes a second for all downloads together; 0 for none.
pub fn set_limit(bytes_a_second: u64) {
    USER_LIMIT.store(bytes_a_second, Ordering::Relaxed);
    recompute();
}

/// Focus-session limit in bytes a second; 0 when no focus session slows downloads down.
/// Combined with the user limit via `min_nonzero`, so ending Focus never wipes the user's cap.
pub fn set_focus_limit(bytes_a_second: u64) {
    FOCUS_LIMIT.store(bytes_a_second, Ordering::Relaxed);
    recompute();
}

pub fn user_limit() -> u64 {
    USER_LIMIT.load(Ordering::Relaxed)
}

pub fn focus_limit() -> u64 {
    FOCUS_LIMIT.load(Ordering::Relaxed)
}

/// The limit that counts now, for everything together.
pub fn limit() -> u64 {
    effective_limit(user_limit(), focus_limit())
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

/// The part of the limit that is for the downloads here: half of it while torrents run too (they keep to the other half).
static HALVED: AtomicBool = AtomicBool::new(false);
pub fn halve(on: bool) {
    if HALVED.swap(on, Ordering::Relaxed) != on {
        recompute();
    }
}

/// Takes `n` bytes read from the bucket, waiting as long as the limit asks; not longer than the download runs, nor once the limit is
/// another one.
pub fn take(n: usize, stopped: &impl Fn() -> bool) {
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
    let until = Instant::now() + wait;
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
        if stopped() || LIMIT.load(Ordering::Relaxed) != limit {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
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

    #[test]
    fn focus_limit_never_overwrites_user_limit() {
        assert_eq!(effective_limit(0, 0), 0);
        assert_eq!(effective_limit(0, 512), 512);
        assert_eq!(effective_limit(1024, 0), 1024);
        assert_eq!(effective_limit(1024, 512), 512);
        assert_eq!(effective_limit(256, 512), 256);

        set_limit(1000);
        assert_eq!(limit(), 1000);
        set_focus_limit(400);
        assert_eq!(limit(), 400);
        set_focus_limit(2000);
        assert_eq!(limit(), 1000);
        set_focus_limit(0);
        assert_eq!(limit(), 1000);
        set_limit(0);
        assert_eq!(limit(), 0);
    }
}
