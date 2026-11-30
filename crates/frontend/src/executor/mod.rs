// SPDX-License-Identifier: Apache-2.0
//! How the 3D frame's scanlines are drawn: in order on the emu thread, or on a pool of threads.
//!
//! ninge-core defines [`ScanlineExecutor`] and the sequential one; the parallel one lives here
//! because `rayon` is on core's forbidden list (decided in #322, `docs/contributing/device-kinds.md`).
//! Each line reads an immutable snapshot and writes only its own slot, so the result does not
//! depend on the schedule: the output is the same for every thread count, which a test over our 3D
//! test ROMs pins (`tests.rs`). The executor is chosen at startup (`--3d-threads`) and handed to
//! each frame ([`ninge_core::Machine::run_frame_with`]); it is not part of the machine's state.

use ninge_core::gpu3d::{ScanlineExecutor, SequentialExecutor};
use rayon::iter::{IndexedParallelIterator, IntoParallelRefMutIterator, ParallelIterator};
use rayon::{ThreadPool, ThreadPoolBuilder};

/// The threads the frontend uses for itself: emu, render, input, and the sound device's callback.
/// The default pool is the cores left over (`default_threads`).
pub const FRONTEND_THREADS: usize = 4;

/// The fewest lines a pool task takes. A line is a few microseconds of work, so one task per line
/// would spend more on scheduling than on drawing, and 192 lines in tasks of this size still give a
/// pool of any size several tasks each. The `render_3d` benchmark times 1, 8 and 24 within its noise
/// (about 1 ms of an 18 ms frame, #52), so this is a middle value, not a tuned one.
const MIN_LINES_PER_TASK: usize = 8;

/// The pool size when the user does not say: the cores the host has, less [`FRONTEND_THREADS`],
/// and at least 1. One thread means no pool at all ([`FrameExecutor::with_threads`]).
pub fn default_threads(available: usize) -> usize {
    available.saturating_sub(FRONTEND_THREADS).max(1)
}

/// Draws the lines of a pass on a dedicated pool of threads, never the global one, so nothing else
/// in the process can queue work behind a frame.
pub struct RayonExecutor {
    pool: ThreadPool,
}

impl RayonExecutor {
    /// A pool of `threads` threads (at least 1).
    pub fn new(threads: usize) -> Result<Self, rayon::ThreadPoolBuildError> {
        let pool = ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|index| format!("raster-{index}"))
            .build()?;
        Ok(Self { pool })
    }
}

impl ScanlineExecutor for RayonExecutor {
    fn for_each_line<T, F>(&self, lines: &mut [T], draw: F)
    where
        T: Send,
        F: Fn(usize, &mut T) + Sync,
    {
        self.pool.install(|| {
            lines
                .par_iter_mut()
                .enumerate()
                .with_min_len(MIN_LINES_PER_TASK)
                .for_each(|(y, line)| draw(y, line));
        });
    }
}

/// The executor a run uses: the core's sequential one, or a pool. A choice made once at startup, so
/// the frame loop matches on it rather than going through a trait object.
pub enum FrameExecutor {
    /// The lines in order on the calling thread.
    Sequential(SequentialExecutor),
    /// The lines on a pool.
    Parallel(RayonExecutor),
}

impl FrameExecutor {
    /// The sequential executor: the default of an [`crate::app::App`].
    pub fn sequential() -> Self {
        Self::Sequential(SequentialExecutor)
    }

    /// An executor of `threads` threads: 1 (or 0) is the sequential one and starts no pool.
    pub fn with_threads(threads: usize) -> Result<Self, rayon::ThreadPoolBuildError> {
        if threads <= 1 {
            Ok(Self::sequential())
        } else {
            RayonExecutor::new(threads).map(Self::Parallel)
        }
    }

    /// The executor for `--3d-threads`: the number asked for, or [`default_threads`] of the cores
    /// the host has when it was not.
    pub fn from_option(threads: Option<usize>) -> Result<Self, rayon::ThreadPoolBuildError> {
        let threads = threads.unwrap_or_else(|| {
            default_threads(std::thread::available_parallelism().map_or(1, usize::from))
        });
        Self::with_threads(threads)
    }
}

impl ScanlineExecutor for FrameExecutor {
    fn for_each_line<T, F>(&self, lines: &mut [T], draw: F)
    where
        T: Send,
        F: Fn(usize, &mut T) + Sync,
    {
        match self {
            Self::Sequential(executor) => executor.for_each_line(lines, draw),
            Self::Parallel(executor) => executor.for_each_line(lines, draw),
        }
    }
}

#[cfg(test)]
mod tests;
