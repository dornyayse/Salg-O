//! **Looking inside a running server**: where its CPU time goes, what the allocator holds,
//! and which code allocated it. `docs/BENCHMARK.md`, *Looking inside*.
//!
//! Off unless `STEEL_PROFILE_ADDR` names an address, and that address must be a loopback one:
//! these pages name the server's functions and hold it busy for as long as they are asked to,
//! so they are reached from the machine itself (`docker exec`, a console) and never from the
//! network. No sign-in, because there is nobody out there to sign in.
//!
//! | | |
//! |---|---|
//! | `/cpu?seconds=20` | the next twenty seconds as folded stacks (`a;b;c 42`), sampled by a timer — no `perf`, which a container is not given. `inferno-flamegraph`, `flamegraph.pl` or speedscope draws them |
//! | `/memory` | what the allocator has in use, has mapped and is holding back, as JSON |
//! | `/heap.pb.gz` | what is allocated now, by the code that allocated it, as a pprof profile — needs `prof:true` in `_RJEM_MALLOC_CONF` |
//!
//! Stacks, not pictures: the crate that would draw them here is under a licence this project
//! does not ship (`scripts/third-party.mjs`).

use axum::extract::Query;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::net::SocketAddr;

/// Starts the pages where `STEEL_PROFILE_ADDR` asks for them. Says why not, otherwise.
pub fn spawn() {
    let Ok(wanted) = std::env::var("STEEL_PROFILE_ADDR") else { return };
    let addr: SocketAddr = match wanted.parse() {
        Ok(addr) => addr,
        Err(e) => {
            tracing::warn!("STEEL_PROFILE_ADDR is not an address ({e}); no profiling pages");
            return;
        }
    };
    if !addr.ip().is_loopback() {
        tracing::warn!(%addr, "STEEL_PROFILE_ADDR is not a loopback address; no profiling pages");
        return;
    }
    // The sampler's working files are opened now, by starting it and stopping it: the moment
    // somebody wants a profile is the moment a server has no file descriptors to spare.
    if let Err(e) = pprof::ProfilerGuardBuilder::default().frequency(1).build() {
        tracing::warn!("the CPU sampler would not start: {e}");
    }
    tokio::spawn(async move {
        let app = axum::Router::new()
            .route("/cpu", get(cpu))
            .route("/memory", get(memory))
            .route("/heap.pb.gz", get(heap_pprof));
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                tracing::info!(%addr, "profiling pages");
                if let Err(e) = axum::serve(listener, app).await {
                    tracing::warn!("the profiling pages stopped: {e}");
                }
            }
            Err(e) => tracing::warn!(%addr, "could not serve the profiling pages: {e}"),
        }
    });
}

#[derive(serde::Deserialize)]
struct Cpu {
    seconds: Option<u64>,
    hz: Option<i32>,
}

/// The next `seconds` (twenty; a minute at most) as folded stacks, sampled `hz` times a second.
async fn cpu(Query(asked): Query<Cpu>) -> Response {
    let seconds = asked.seconds.unwrap_or(20).clamp(1, 60);
    let hz = asked.hz.unwrap_or(99).clamp(1, 999);
    // The unwinder walking through these while a sample interrupts them is how a profiler
    // hangs its own process.
    let guard = match pprof::ProfilerGuardBuilder::default().frequency(hz).blocklist(&["libc", "libgcc", "pthread", "vdso"]).build() {
        Ok(guard) => guard,
        Err(e) => return sorry(format!("the sampler would not start: {e}")),
    };
    tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
    let drawn = tokio::task::spawn_blocking(move || {
        let report = guard.report().build().map_err(|e| e.to_string())?;
        // One line a stack, outermost first, then how often it was seen.
        let mut folded = String::new();
        for (frames, count) in &report.data {
            let stack: Vec<String> = frames
                .frames
                .iter()
                .rev()
                .flat_map(|frame| frame.iter().rev().map(|symbol| symbol.name().replace([';', ' '], "_")))
                .collect();
            folded.push_str(&format!("{};{} {count}\n", frames.thread_name, stack.join(";")));
        }
        Ok::<_, String>(folded)
    })
    .await;
    match drawn {
        Ok(Ok(folded)) => ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], folded).into_response(),
        Ok(Err(e)) => sorry(format!("the samples could not be drawn: {e}")),
        Err(e) => sorry(format!("the samples could not be drawn: {e}")),
    }
}

/// What the allocator says of itself, in bytes.
///
/// `allocated` is what the program holds; `resident` is what the machine has given it, and is
/// what a container is killed for; the difference is what was freed and not yet handed back.
async fn memory() -> Response {
    use tikv_jemalloc_ctl::{epoch, stats};
    // The figures are a snapshot, taken when the epoch moves.
    if let Err(e) = epoch::advance() {
        return sorry(format!("the allocator would not say: {e}"));
    }
    let read = |value: Result<usize, tikv_jemalloc_ctl::Error>| value.unwrap_or(0);
    axum::Json(serde_json::json!({
        "allocated": read(stats::allocated::read()),
        "active": read(stats::active::read()),
        "resident": read(stats::resident::read()),
        "mapped": read(stats::mapped::read()),
        "retained": read(stats::retained::read()),
        "metadata": read(stats::metadata::read()),
    }))
    .into_response()
}

async fn heap_pprof() -> Response {
    heap(|ctl| ctl.dump_pprof(), "application/octet-stream").await
}

async fn heap(dump: impl FnOnce(&mut jemalloc_pprof::JemallocProfCtl) -> anyhow::Result<Vec<u8>>, kind: &'static str) -> Response {
    let Some(ctl) = jemalloc_pprof::PROF_CTL.as_ref() else {
        return sorry("the allocator is not sampling: start the server with prof:true,prof_active:true,lg_prof_sample:19 in _RJEM_MALLOC_CONF".to_owned());
    };
    let mut ctl = ctl.lock().await;
    if !ctl.activated() {
        return sorry("the allocator's sampling is switched off (prof_active:false)".to_owned());
    }
    match dump(&mut ctl) {
        Ok(body) => ([(header::CONTENT_TYPE, kind)], body).into_response(),
        Err(e) => sorry(format!("the heap could not be written out: {e:#}")),
    }
}

fn sorry(why: String) -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, why).into_response()
}
