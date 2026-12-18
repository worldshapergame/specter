//! Sleeping until a moment, to a tenth of a millisecond: a high-resolution waitable timer for most of the way, then a
//! short spin, since a timer may wake a little late but never early enough to matter.

use std::time::{Duration, Instant};

/// What is left to the spin.
const SPIN: Duration = Duration::from_micros(500);

/// Sleeps until `when`; at once if that is past.
pub fn sleep_until(when: Instant) {
    let now = Instant::now();
    if when <= now {
        return;
    }
    let left = when - now;
    if left > SPIN {
        coarse(left - SPIN);
    }
    while Instant::now() < when {
        std::hint::spin_loop();
        std::thread::yield_now();
    }
}

#[cfg(windows)]
fn coarse(span: Duration) {
    use std::cell::Cell;
    use windows_sys::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
        TIMER_ALL_ACCESS, WaitForSingleObject,
    };
    thread_local! {
        /// This thread's timer; null where the system has none (before Windows 10 1803, or Wine without).
        static TIMER: Cell<Option<isize>> = const { Cell::new(None) };
    }
    let timer = TIMER.with(|timer| {
        *timer.get().get_or_insert_with(|| {
            // SAFETY: makes a timer of this thread's, kept for its life.
            unsafe {
                CreateWaitableTimerExW(
                    std::ptr::null(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                ) as isize
            }
        })
    });
    if timer == 0 {
        std::thread::sleep(span);
        return;
    }
    // (in steps of 100 ns, negative: from now)
    let due = -((span.as_nanos() / 100).min(i64::MAX as u128) as i64);
    // SAFETY: the timer is this thread's own and live.
    unsafe {
        if SetWaitableTimer(timer as _, &due, 0, None, std::ptr::null(), 0) != 0 {
            WaitForSingleObject(timer as _, INFINITE);
        } else {
            std::thread::sleep(span);
        }
    }
}

#[cfg(not(windows))]
fn coarse(span: Duration) {
    std::thread::sleep(span);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wakes_in_time() {
        for wait in [0.0, 0.3, 2.0, 5.0] {
            let start = Instant::now();
            let when = start + Duration::from_secs_f64(wait / 1e3);
            sleep_until(when);
            let woke = Instant::now();
            assert!(woke >= when);
            // (a loaded test machine may wake late; never more than a couple of milliseconds)
            assert!(woke - when < Duration::from_millis(5), "{wait} ms: {:?} late", woke - when);
        }
    }
}
