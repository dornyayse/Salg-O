//! What the server is spending its time on, in a format something else can read.
//!
//! The question that produced this module was "why is the results page slow", and the
//! honest answer was a guess until it was measured. A plugin call is the one place in this
//! server where an unbounded amount of work happens on somebody else's behalf — the whole
//! event is handed to a script, which walks all of it — so that is what is counted here:
//! how often each function is called, how long it took, and **how much it was given**,
//! which is the number that explains the other two.
//!
//! # The format
//!
//! Prometheus text exposition, which is the thing every collector reads — Prometheus
//! itself, Grafana Agent, OpenTelemetry's receiver, `vmagent`. That decision is worth one
//! sentence of justification: there is no metrics *format* worth inventing, and a club
//! server that produces a file already understood by every dashboard costs nothing extra
//! and is one `curl` from a graph.
//!
//! Two ways out, because a venue machine and the cloud are not scraped the same way:
//!
//! * `GET /metrics` — for a collector that can reach the server. Open only when
//!   `STEEL_METRICS_OPEN=1`, because what a plugin is called and how often is not a secret
//!   but it is a description of somebody's race, and a route that publishes it by default
//!   is a decision taken on their behalf.
//! * `STEEL_METRICS_FILE` — appended on a timer, for a machine at a venue that nothing can
//!   reach. A file is what an operator can send afterwards when somebody asks why the
//!   afternoon was slow.
//!
//! # Why hand-rolled
//!
//! A histogram, a counter and a text renderer are eighty lines. The `metrics` crate and an
//! exporter are a dependency tree, a registry to initialise and a second way to be wrong
//! about what a bucket means — for a server whose entire metric surface is "plugin calls,
//! and how big they were".

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Bucket bounds in seconds, as a race actually behaves.
///
/// Sub-millisecond at one end because most calls are a validation on one document, and a
/// full minute at the other because a results view over a championship field genuinely
/// takes that long — a histogram whose top bucket is "1s and over" would answer the
/// question with "yes, slow" and nothing else.
const BUCKETS: [f64; 12] = [
    0.001, 0.005, 0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 15.0, 60.0,
];

#[derive(Debug, Default, Clone)]
struct Histogram {
    counts: [u64; BUCKETS.len()],
    /// Everything, including what fell past the last bound — Prometheus's `+Inf`.
    total: u64,
    sum: f64,
}

impl Histogram {
    fn observe(&mut self, value: f64) {
        for (index, bound) in BUCKETS.iter().enumerate() {
            if value <= *bound {
                self.counts[index] += 1;
            }
        }
        self.total += 1;
        self.sum += value;
    }
}

/// One format function, as seen from outside.
#[derive(Debug, Default, Clone)]
struct Call {
    duration: Histogram,
    /// How many documents the call was handed. The number that explains the duration: a
    /// function is rarely slow because it is complicated, and usually slow because it was
    /// given four thousand of something.
    documents: Histogram,
    failures: u64,
}

#[derive(Debug, Default)]
struct Registry {
    calls: BTreeMap<(String, String), Call>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

/// Times one call into a format, and counts what it was given.
///
/// Held across the call and recorded when dropped, so one that throws is counted like one
/// that returns: a function that fails slowly is the same problem as one that succeeds
/// slowly, and leaving it out of the histogram hides exactly the afternoon somebody is
/// asking about.
///
/// The metric names still say `plugin`, like the storage keys: they are what every
/// dashboard and alert already reads, and renaming a series silently empties a graph.
pub struct CallTimer {
    plugin: String,
    function: String,
    documents: usize,
    started: Instant,
    failed: bool,
    /// The event it ran for, which also counts it in that event's statistics.
    event: Option<String>,
}

impl CallTimer {
    pub fn start(plugin: &str, function: &str, documents: usize) -> Self {
        Self {
            plugin: plugin.to_owned(),
            function: function.to_owned(),
            documents,
            started: Instant::now(),
            failed: false,
            event: None,
        }
    }

    /// Counts the call in `event_id`'s statistics as well — see [`crate::stats`].
    pub fn for_event(mut self, event_id: &str) -> Self {
        self.event = Some(event_id.to_owned());
        self
    }

    /// Says this call ended in an error, so the failure counter moves with the timing.
    pub fn failed(&mut self) {
        self.failed = true;
    }
}

impl Drop for CallTimer {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed().as_secs_f64();
        let Ok(mut registry) = registry().lock() else {
            // A poisoned lock means another thread panicked mid-record. Losing a
            // measurement is not a reason to bring down the request that produced it.
            return;
        };
        let call = registry
            .calls
            .entry((self.plugin.clone(), self.function.clone()))
            .or_default();
        call.duration.observe(elapsed);
        call.documents.observe(self.documents as f64);
        if self.failed {
            call.failures += 1;
        }
        drop(registry);
        #[cfg(feature = "auth")]
        if let Some(event) = &self.event {
            crate::stats::format_call(event, &self.plugin, &self.function, elapsed * 1000.0, self.documents, self.failed);
        }
    }
}

/// Everything measured so far, in Prometheus text exposition format.
pub fn render() -> String {
    let Ok(registry) = registry().lock() else {
        return String::new();
    };
    let mut out = String::new();

    out.push_str("# HELP steel_plugin_call_seconds Time spent inside a format function.\n");
    out.push_str("# TYPE steel_plugin_call_seconds histogram\n");
    for ((plugin, function), call) in &registry.calls {
        write_histogram(&mut out, "steel_plugin_call_seconds", plugin, function, &call.duration);
    }

    out.push_str(
        "# HELP steel_plugin_call_documents How many documents the call was handed.\n",
    );
    out.push_str("# TYPE steel_plugin_call_documents histogram\n");
    for ((plugin, function), call) in &registry.calls {
        write_histogram(
            &mut out,
            "steel_plugin_call_documents",
            plugin,
            function,
            &call.documents,
        );
    }

    out.push_str("# HELP steel_plugin_call_failures_total Calls that ended in an error.\n");
    out.push_str("# TYPE steel_plugin_call_failures_total counter\n");
    for ((plugin, function), call) in &registry.calls {
        out.push_str(&format!(
            "steel_plugin_call_failures_total{{plugin=\"{plugin}\",function=\"{function}\"}} {}\n",
            call.failures
        ));
    }

    out
}

fn write_histogram(out: &mut String, name: &str, plugin: &str, function: &str, histogram: &Histogram) {
    for (index, bound) in BUCKETS.iter().enumerate() {
        out.push_str(&format!(
            "{name}_bucket{{plugin=\"{plugin}\",function=\"{function}\",le=\"{bound}\"}} {}\n",
            histogram.counts[index]
        ));
    }
    out.push_str(&format!(
        "{name}_bucket{{plugin=\"{plugin}\",function=\"{function}\",le=\"+Inf\"}} {}\n",
        histogram.total
    ));
    out.push_str(&format!(
        "{name}_sum{{plugin=\"{plugin}\",function=\"{function}\"}} {}\n",
        histogram.sum
    ));
    out.push_str(&format!(
        "{name}_count{{plugin=\"{plugin}\",function=\"{function}\"}} {}\n",
        histogram.total
    ));
}

/// Writes the current readings to `STEEL_METRICS_FILE`, if one is named.
///
/// The whole exposition each time, replacing what was there: a metrics file is a snapshot
/// of counters that only go up, and appending would produce a file that says the same
/// thing a hundred times and cannot be read by anything.
pub fn write_to_file() -> std::io::Result<()> {
    let Ok(path) = std::env::var("STEEL_METRICS_FILE") else {
        return Ok(());
    };
    if path.trim().is_empty() {
        return Ok(());
    }
    std::fs::write(path, render())
}

/// Writes the readings to `STEEL_METRICS_FILE` every minute, for as long as the process
/// runs.
///
/// A minute because these are counters: a collector scraping the endpoint decides its own
/// rate, and a file is read afterwards by somebody asking why the afternoon was slow. It
/// does nothing at all unless the file is named, so a machine that was never asked for
/// metrics does not acquire a background task.
#[cfg(feature = "http")]
pub fn spawn_file_writer() {
    if std::env::var("STEEL_METRICS_FILE").map(|p| p.trim().is_empty()).unwrap_or(true) {
        return;
    }
    tokio::spawn(async {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            if let Err(e) = write_to_file() {
                // Worth saying once per failure and no more: a full disk should not fill
                // the log with it, and the thing that failed is the *reporting*.
                tracing::warn!(error = %e, "could not write the metrics file");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_counted_with_what_it_was_given() {
        {
            let mut timer = CallTimer::start("test_plugin", "compute", 3594);
            timer.failed();
        }
        let text = render();
        assert!(
            text.contains("steel_plugin_call_seconds_count{plugin=\"test_plugin\",function=\"compute\"} 1"),
            "the call is timed: {text}",
        );
        // The size is what explains the duration, so it is a measurement rather than a
        // note in a log line.
        assert!(
            text.contains(
                "steel_plugin_call_documents_bucket{plugin=\"test_plugin\",function=\"compute\",le=\"+Inf\"} 1"
            ),
            "the size is counted: {text}",
        );
        assert!(
            text.contains("steel_plugin_call_failures_total{plugin=\"test_plugin\",function=\"compute\"} 1"),
            "a call that threw is still a call: {text}",
        );
    }
}
