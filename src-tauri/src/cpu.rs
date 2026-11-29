//! CPU time shared by the local engines: the translation model
//! (llama.cpp), OCR (ONNX Runtime / rten) and speech recognition
//! (whisper.cpp).
//!
//! The ggml engines split every step over their threads and wait for
//! the slowest in a spin loop. A core taken by another engine stalls
//! the whole step. Measured with PLaMo 3 Translate 0.8B on 4 cores and
//! 4 threads: 38 tokens/s alone, 9.5 with one core busy elsewhere, 2.6
//! with two. Two engines on the CPU at the same time are therefore far
//! slower than the same two one after the other.
//!
//! So work on the CPU takes [`turn`]s: one engine at a time has every
//! core. Turns are fair (first come, first served). An engine that
//! computes in many short steps (the translation model, token by token)
//! keeps its turn and calls [`Turn::between_steps`]: it gives way to
//! waiting engines once it has had the CPU as long as each of them on
//! average while it waited (bounded by [`MAX_SLICE`]). Under a steady stream of OCR reads both then get about half
//! of the time; a turn per token would let the translation compute one
//! token per read.
//!
//! Rules for callers: hold a turn only around the computation itself,
//! never while waiting for anything else, and never take a second turn
//! while holding one (the lock is not re-entrant).

use parking_lot::{FairMutex, FairMutexGuard};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static TURN: FairMutex<()> = FairMutex::new(());
/// Engines waiting for [`TURN`].
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// How long a turn lasts at least before it is shared again: checking
/// for a waiting engine costs little, handing over costs a few cache
/// misses.
const MIN_SLICE: Duration = Duration::from_millis(20);
/// How long a turn lasts at most before it is shared, however long the
/// others kept the CPU.
const MAX_SLICE: Duration = Duration::from_millis(1000);

/// The right to compute on the CPU until it is dropped.
pub struct Turn {
    guard: FairMutexGuard<'static, ()>,
    since: Instant,
    slice: Duration,
}

impl Turn {
    /// Between two steps of a long computation: give the CPU to a
    /// waiting engine if this one has had it for its share, and take it
    /// back after. Without a waiting engine this returns at once.
    pub fn between_steps(&mut self) {
        if self.since.elapsed() < self.slice {
            return;
        }
        let others = WAITING.load(Ordering::SeqCst);
        if others == 0 {
            return;
        }
        let away = Instant::now();
        // Waiting to take it back counts as waiting: another long
        // computation then gives way to this one in turn.
        WAITING.fetch_add(1, Ordering::SeqCst);
        FairMutexGuard::bump(&mut self.guard);
        WAITING.fetch_sub(1, Ordering::SeqCst);
        self.slice = next_slice(away.elapsed(), others);
        self.since = Instant::now();
    }
}

/// The share of a long computation after it gave way to `others`
/// engines for `away`: as long as each of them had on average. With
/// the whole time away, two long computations beside OCR would take
/// each other's share as their own and grow without end.
fn next_slice(away: Duration, others: usize) -> Duration {
    (away / others.max(1) as u32).clamp(MIN_SLICE, MAX_SLICE)
}

/// Wait for and take the CPU. See the module documentation.
pub fn turn() -> Turn {
    WAITING.fetch_add(1, Ordering::SeqCst);
    let guard = TURN.lock();
    WAITING.fetch_sub(1, Ordering::SeqCst);
    Turn {
        guard,
        since: Instant::now(),
        slice: MIN_SLICE,
    }
}

/// Threads worth computing on: one per physical core. A second thread
/// on the same core (SMT) adds little to this kind of work and makes
/// the spin waits above longer.
pub fn compute_threads() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let logical = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        physical_or(sysinfo::System::physical_core_count(), logical)
    })
}

/// The physical core count, if the OS reported a plausible one.
fn physical_or(physical: Option<usize>, logical: usize) -> usize {
    physical
        .filter(|&p| p >= 1 && p <= logical)
        .unwrap_or(logical)
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn slices_follow_the_average_wait_and_stay_bounded() {
        let ms = Duration::from_millis;
        assert_eq!(next_slice(ms(300), 1), ms(300));
        assert_eq!(next_slice(ms(300), 2), ms(150));
        assert_eq!(next_slice(ms(5), 1), MIN_SLICE);
        assert_eq!(next_slice(ms(5000), 1), MAX_SLICE);
        // Two long computations beside reads of 30 ms: each slice is
        // half of (the other's slice + a read), which settles at 30 ms
        // instead of growing.
        let (mut a, mut b) = (MIN_SLICE, MIN_SLICE);
        for _ in 0..20 {
            a = next_slice(b + ms(30), 2);
            b = next_slice(a + ms(30), 2);
        }
        assert!(a <= ms(31) && b <= ms(31), "{a:?} {b:?}");
    }

    #[test]
    fn the_physical_core_count_is_used_when_plausible() {
        assert_eq!(physical_or(Some(6), 6), 6); // no SMT
        assert_eq!(physical_or(Some(8), 16), 8); // SMT
        assert_eq!(physical_or(Some(12), 20), 12); // hybrid
        assert_eq!(physical_or(None, 4), 4);
        assert_eq!(physical_or(Some(0), 4), 4);
        assert_eq!(physical_or(Some(32), 4), 4);
        let n = compute_threads();
        assert!(n >= 1 && n <= std::thread::available_parallelism().unwrap().get());
    }

    #[test]
    fn only_one_engine_computes_at_a_time() {
        let inside = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let (inside, most) = (inside.clone(), most.clone());
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let _turn = turn();
                        let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        std::thread::yield_now();
                        inside.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        assert_eq!(most.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_long_computation_shares_the_cpu_by_time() {
        // A translation in short steps beside reads of 30 ms each that
        // follow one another: both get about half of the time.
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reads = Arc::new(AtomicUsize::new(0));
        let reader = {
            let (stop, reads) = (stop.clone(), reads.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let _turn = turn();
                    std::thread::sleep(Duration::from_millis(30));
                    reads.fetch_add(1, Ordering::SeqCst);
                }
            })
        };
        std::thread::sleep(Duration::from_millis(5));
        let started = Instant::now();
        let mut steps = turn();
        let mut computed = Duration::ZERO;
        while computed < Duration::from_millis(300) {
            steps.between_steps();
            let step = Instant::now();
            std::thread::sleep(Duration::from_millis(1));
            computed += step.elapsed();
        }
        drop(steps);
        let took = started.elapsed();
        stop.store(true, Ordering::SeqCst);
        reader.join().unwrap();
        // One step per read would take 300 reads (9 s).
        assert!(took < Duration::from_millis(1200), "{took:?}");
        assert!(reads.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn two_long_computations_take_turns() {
        // Two computations in short steps at once (a translation and an
        // explanation): neither waits for the other to finish.
        let steps = Arc::new(AtomicUsize::new(0));
        let first_done_at = Arc::new(AtomicUsize::new(usize::MAX));
        let run = |me: usize| {
            let (steps, first_done_at) = (steps.clone(), first_done_at.clone());
            std::thread::spawn(move || {
                let mut turn = turn();
                let mut mine = Vec::new();
                for _ in 0..40 {
                    turn.between_steps();
                    std::thread::sleep(Duration::from_millis(2));
                    mine.push(steps.fetch_add(1, Ordering::SeqCst));
                }
                drop(turn);
                first_done_at.fetch_min(*mine.last().unwrap(), Ordering::SeqCst);
                (me, mine)
            })
        };
        let (a, b) = (run(0), run(1));
        let (_, a) = a.join().unwrap();
        let (_, b) = b.join().unwrap();
        // Run one after the other, the first would finish at step 39.
        let first = first_done_at.load(Ordering::SeqCst);
        assert!(first > 50, "first finished at step {first}: {a:?} {b:?}");
    }

    #[test]
    fn a_waiting_engine_gets_the_next_turn() {
        // One engine takes turns in a tight loop (the translation model
        // between tokens); another that asks once must not starve.
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let _turn = turn();
                    std::thread::sleep(Duration::from_micros(200));
                }
            })
        };
        std::thread::sleep(Duration::from_millis(5));
        let asked = Instant::now();
        drop(turn());
        let waited = asked.elapsed();
        stop.store(true, Ordering::SeqCst);
        busy.join().unwrap();
        assert!(waited < Duration::from_millis(100), "{waited:?}");
    }
}
