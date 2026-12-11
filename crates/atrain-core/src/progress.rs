//! Progress reporting for long-running operations (scan, seal, query
//! rebuild, verify).
//!
//! Operations accept an optional `&mut dyn ProgressSink` and report one
//! [`Progress`] update per unit of work (file, shard, …). The CLI renders
//! updates as a single self-updating stderr line; the TUI forwards them
//! from its worker thread into the status line. Callers that pass `None`
//! get the plain, silent behaviour.

/// One progress update for a long-running operation.
#[derive(Debug, Clone)]
pub struct Progress {
    /// Operation name: `"scan"`, `"seal"`, `"rebuild"`, `"verify"`, …
    pub op: &'static str,
    /// Human-readable description of the current unit of work (file name,
    /// shard id, …).
    pub item: String,
    /// Units completed so far.
    pub done: u64,
    /// Total units, when known up front.
    pub total: Option<u64>,
}

impl Progress {
    /// Completion fraction in `0.0..=1.0`, or `None` when the total is
    /// unknown or zero.
    pub fn fraction(&self) -> Option<f64> {
        self.total
            .filter(|t| *t > 0)
            .map(|t| (self.done as f64 / t as f64).min(1.0))
    }

    /// The `12/134 (9%)` counter part of a progress line.
    pub fn counter(&self) -> String {
        match self.fraction() {
            Some(f) => format!(
                "{}/{} ({:.0}%)",
                self.done,
                self.total.unwrap_or(0),
                f * 100.0
            ),
            None => format!("{}", self.done),
        }
    }
}

/// Sink for progress updates. Implemented for every `FnMut(&Progress)`,
/// so closures work directly:
///
/// ```
/// use atrain_core::progress::ProgressSink;
/// let mut seen = 0;
/// let mut sink = |p: &atrain_core::progress::Progress| seen = p.done;
/// sink.report(&atrain_core::progress::Progress {
///     op: "scan",
///     item: "a.jsonl".into(),
///     done: 1,
///     total: Some(2),
/// });
/// assert_eq!(seen, 1);
/// ```
pub trait ProgressSink {
    fn report(&mut self, p: &Progress);
}

impl<F> ProgressSink for F
where
    F: FnMut(&Progress),
{
    fn report(&mut self, p: &Progress) {
        self(p)
    }
}

/// Sink that drops every update (used when progress is disabled).
#[derive(Debug, Default)]
pub struct NullSink;

impl ProgressSink for NullSink {
    fn report(&mut self, _p: &Progress) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_and_fraction() {
        let p = Progress {
            op: "scan",
            item: "a".into(),
            done: 12,
            total: Some(134),
        };
        assert_eq!(p.counter(), "12/134 (9%)");
        assert!((p.fraction().unwrap() - 12.0 / 134.0).abs() < 1e-9);

        let unknown = Progress {
            op: "scan",
            item: "a".into(),
            done: 7,
            total: None,
        };
        assert_eq!(unknown.counter(), "7");
        assert_eq!(unknown.fraction(), None);

        let zero = Progress {
            op: "scan",
            item: "a".into(),
            done: 0,
            total: Some(0),
        };
        assert_eq!(zero.fraction(), None);
    }

    #[test]
    fn closure_and_null_sinks() {
        let mut last = String::new();
        {
            let mut sink = |p: &Progress| last = p.item.clone();
            sink.report(&Progress {
                op: "seal",
                item: "shard-1".into(),
                done: 1,
                total: Some(1),
            });
        }
        assert_eq!(last, "shard-1");
        let mut null = NullSink;
        null.report(&Progress {
            op: "seal",
            item: "x".into(),
            done: 1,
            total: None,
        });
    }
}
