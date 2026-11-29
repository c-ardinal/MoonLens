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
//! keeps its turn and calls [`Turn::between_steps`]: it gives way to a
//! waiting engine once it has had the CPU as long as that engine last
//! had it. Under a steady stream of OCR reads both then get about half
//! of the time; a turn per token would let the translation compute one
//! token per read.
//!
//! Rules for callers: hold a turn only around the computation itself,
//! never while waiting for anything else, and never take a second turn
//! while holding one (the lock is not re-entrant).

use parking_lot::{FairMutex, FairMutexGuard};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static TURN: FairMutex<()> = FairMutex::new(());

/// How long a turn lasts at least before it is shared again: checking
/// for a waiting engine costs little, handing over costs a few cache
/// misses.
const MIN_SLICE: Duration = Duration::from_millis(20);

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
        let away = Instant::now();
        FairMutexGuard::bump(&mut self.guard);
        self.slice = away.elapsed().max(MIN_SLICE);
        self.since = Instant::now();
    }
}

/// Wait for and take the CPU. See the module documentation.
pub fn turn() -> Turn {
    Turn {
        guard: TURN.lock(),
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
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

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
