// SPDX-License-Identifier: Apache-2.0
//! How many threads to draw 3D with on this computer, as busy as it is now.
//!
//! The count of cores does not tell: a frame waits for its slowest thread, and on a computer whose
//! cores other programs keep busy one of many threads is nearly always late. So a few counts are
//! timed on work of a frame's size when ninge starts ([`Measuring`]), and [`recommended`] picks from
//! the slow end of the times, which is what one sees as a stutter.

use super::{FrameExecutor, default_threads};
use ninge_core::gpu3d::ScanlineExecutor;
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The counts that are timed, as far as the host has the cores for them.
const COUNTS: [usize; 6] = [1, 2, 3, 4, 6, 8];
/// The lines of a frame.
const LINES: usize = 192;
/// The steps of work in a line: about 12 microseconds on an Apple M-series core, so a frame's lines
/// take one thread about 2.3 ms, close to a frame of our 3D test ROMs.
const STEPS: u64 = 8_000;
/// The most times each count is timed, and the fewest, whatever [`LIMIT`] says.
const ROUNDS: usize = 20;
const MIN_ROUNDS: usize = 8;
/// No round starts later than this after the first, once there are [`MIN_ROUNDS`].
const LIMIT: Duration = Duration::from_millis(500);
/// No round starts later than this after the first, however few there are.
const LAST: Duration = Duration::from_millis(1500);
/// The rest before each timing, as the threads of a run rest between two frames.
const REST: Duration = Duration::from_millis(1);
/// What more threads must save of a frame's 16.7 ms to be worth them.
const WORTH: Duration = Duration::from_micros(500);

/// How long a frame's lines took with a count of threads, once for each round.
type Times = (usize, Vec<Duration>);

/// The time that nine of ten frames keep to.
fn slow(times: &[Duration]) -> Duration {
    let mut sorted = times.to_vec();
    sorted.sort_unstable();
    let at = (sorted.len() * 9).div_ceil(10).saturating_sub(1);
    sorted.get(at).copied().unwrap_or(Duration::MAX)
}

/// The fewest threads whose slow frames ([`slow`]) are within [`WORTH`] of the best count's; 1
/// without any times. `times` goes from the fewest threads to the most.
fn recommended(times: &[Times]) -> usize {
    let best = times.iter().map(|(_, times)| slow(times)).min();
    let enough = best.unwrap_or_default().saturating_add(WORTH);
    times
        .iter()
        .find(|(_, times)| slow(times) <= enough)
        .map_or(1, |(threads, _)| *threads)
}

/// The counts to time on a host with `available` cores.
fn counts(available: usize) -> Vec<usize> {
    let most = default_threads(available);
    COUNTS.into_iter().filter(|count| *count <= most).collect()
}

/// The work of one line.
fn work(line: &mut u64) {
    (0..STEPS).for_each(|step| *line = black_box(line.wrapping_mul(31).wrapping_add(step)));
}

/// Times every count of `counts` in turn, round after round, so that what else the computer does
/// meets them all alike, until `stop` is set. A count whose pool does not start is left out.
fn measure(counts: &[usize], stop: &AtomicBool, now: impl Fn() -> Instant) -> Vec<Times> {
    let mut runs: Vec<(FrameExecutor, Times)> = counts
        .iter()
        .filter_map(|&count| {
            let executor = FrameExecutor::with_threads(count).ok()?;
            Some((executor, (count, Vec::with_capacity(ROUNDS))))
        })
        .collect();
    let mut lines = [1u64; LINES];
    // Once untimed: the first use of a pool waits for its threads to start.
    runs.iter()
        .for_each(|(executor, _)| executor.for_each_line(&mut lines, |_, line| work(line)));
    let started = now();
    for round in 0..ROUNDS {
        let limit = if round < MIN_ROUNDS { LAST } else { LIMIT };
        let late = now().saturating_duration_since(started) >= limit;
        if late || stop.load(Ordering::Relaxed) {
            break;
        }
        for (executor, (_, times)) in &mut runs {
            thread::sleep(REST);
            let from = now();
            executor.for_each_line(&mut lines, |_, line| work(line));
            times.push(now().saturating_duration_since(from));
        }
    }
    runs.into_iter().map(|(_, times)| times).collect()
}

/// The measurement, on a thread of its own so nothing waits for it that does not need it. Dropping
/// it ends the timing, so that it takes nothing from a run that has its count already.
#[derive(Debug)]
pub struct Measuring {
    state: State,
    stop: Arc<AtomicBool>,
}

#[derive(Debug)]
enum State {
    /// Still timing.
    Running(JoinHandle<usize>),
    /// The recommended count.
    Done(usize),
}

impl Drop for Measuring {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Measuring {
    /// Starts timing on this host. If that cannot be done the count is [`default_threads`].
    pub fn start() -> Self {
        let available = thread::available_parallelism().map_or(1, usize::from);
        Self::of(move |stop| recommended(&measure(&counts(available), stop, Instant::now)))
    }

    /// What `find` finds, on a thread of its own. Its flag turns true when nobody waits any more.
    fn of(find: impl FnOnce(&AtomicBool) -> usize + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let state = thread::Builder::new()
            .name("measure".to_string())
            .spawn(move || find(&flag))
            .map_or_else(|_| State::Done(fallback()), State::Running);
        Self { state, stop }
    }

    /// The recommended count, once it is known. Never waits.
    pub fn poll(&mut self) -> Option<usize> {
        match &self.state {
            State::Running(thread) if !thread.is_finished() => None,
            _ => Some(self.wait()),
        }
    }

    /// The recommended count, waiting for it: about half a second from the start, and up to about
    /// two on a very busy computer.
    pub fn wait(&mut self) -> usize {
        let count = match std::mem::replace(&mut self.state, State::Done(0)) {
            State::Running(thread) => thread.join().unwrap_or_else(|_| fallback()),
            State::Done(count) => count,
        };
        self.state = State::Done(count);
        count
    }
}

/// The count when nothing could be timed.
fn fallback() -> usize {
    default_threads(thread::available_parallelism().map_or(1, usize::from))
}

#[cfg(test)]
mod tests;
