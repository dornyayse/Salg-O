//! **What a request cost the store**: storage calls and the time spent in them, counted per
//! request for the usage statistics (`steel_event::stats`). Every [`crate::Database`] method
//! starts a [`Call`]; it adds itself, on drop, to the tally of the task it runs in — when that
//! task was started inside [`counted`], and to nothing otherwise. A task spawned from a request
//! is not counted against it: its work outlives the answer.

use std::cell::Cell;
use std::future::Future;
use std::time::Instant;

/// What the store was asked within one [`counted`] scope.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tally {
    pub calls: u64,
    pub ms: f64,
}

#[derive(Default)]
struct Cells {
    calls: Cell<u64>,
    ms: Cell<f64>,
}

tokio::task_local! {
    static CURRENT: Cells;
}

/// Runs `work`, counting the storage calls it makes; returns its output and what they cost.
pub async fn counted<F: Future>(work: F) -> (F::Output, Tally) {
    CURRENT
        .scope(Cells::default(), async move {
            let out = work.await;
            let tally = CURRENT.with(|c| Tally { calls: c.calls.get(), ms: c.ms.get() });
            (out, tally)
        })
        .await
}

/// One storage call, from its start until it is dropped.
pub(crate) struct Call(Instant);

impl Call {
    pub(crate) fn start() -> Self {
        Call(Instant::now())
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let ms = self.0.elapsed().as_secs_f64() * 1000.0;
        let _ = CURRENT.try_with(|c| {
            c.calls.set(c.calls.get() + 1);
            c.ms.set(c.ms.get() + ms);
        });
    }
}
