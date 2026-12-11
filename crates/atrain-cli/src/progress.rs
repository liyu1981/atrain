//! stderr progress rendering for long-running CLI operations.
//!
//! On a TTY a single self-updating line (`scan: 12/134 (9%) — file.jsonl`)
//! is written to stderr and cleared when the operation finishes. When output
//! is redirected, or `--quiet`/`--json` is passed, progress is suppressed so
//! it never pollutes piped/JSON output.
//!
//! The renderer is generic over the writer so it can be unit-tested without
//! a real terminal.

use std::io::{IsTerminal, Write};

use atrain_core::progress::{Progress, ProgressSink};

/// Renders progress updates as a single self-updating line.
pub struct ProgressWriter<W: Write> {
    out: W,
    /// Terminal width, used to pad the line so remnants of a longer previous
    /// update are erased.
    width: u16,
    /// Display width of the last line written (for clearing on finish).
    last_len: usize,
    started: bool,
}

impl<W: Write> ProgressWriter<W> {
    pub fn new(out: W, width: u16) -> Self {
        Self {
            out,
            width: width.max(1),
            last_len: 0,
            started: false,
        }
    }

    /// Render one update, overwriting the previous line in place.
    pub fn render(&mut self, p: &Progress) {
        let line = format!("{}: {} — {}", p.op, p.counter(), p.item);
        let pad = (self.width as usize).saturating_sub(line.chars().count());
        let padded = format!("{line}{}", " ".repeat(pad));
        // `\r` returns to column 0; no trailing newline keeps it on one line.
        let _ = write!(self.out, "\r{padded}");
        let _ = self.out.flush();
        self.last_len = line.chars().count();
        self.started = true;
    }

    /// Clear the progress line (call once when the operation completes).
    pub fn finish(&mut self) {
        if self.started {
            let _ = write!(self.out, "\r{}\r", " ".repeat(self.last_len));
            let _ = self.out.flush();
            self.started = false;
        }
    }
}

impl<W: Write> ProgressSink for ProgressWriter<W> {
    fn report(&mut self, p: &Progress) {
        self.render(p);
    }
}

/// Build a stderr progress writer when progress should be shown: only when
/// stderr is a TTY and the caller is not in quiet/JSON mode.
pub fn stderr_progress(quiet: bool, json_mode: bool) -> Option<ProgressWriter<std::io::Stderr>> {
    if quiet || json_mode || !std::io::stderr().is_terminal() {
        return None;
    }
    let width = crossterm::terminal::size().map(|(w, _)| w).unwrap_or(80);
    Some(ProgressWriter::new(std::io::stderr(), width))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prog(done: u64, total: Option<u64>) -> Progress {
        Progress {
            op: "scan",
            item: "session-01.jsonl".into(),
            done,
            total,
        }
    }

    #[test]
    fn writes_overwriting_line_and_clears_on_finish() {
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut w = ProgressWriter::new(&mut buf, 40);
            w.render(&prog(1, Some(2)));
            w.render(&prog(2, Some(2)));
            w.finish();
        }
        let s = String::from_utf8(buf).unwrap();
        // Each update is prefixed with \r and contains the counter.
        assert!(s.contains("\rscan: 1/2 (50%)"));
        assert!(s.contains("\rscan: 2/2 (100%)"));
        // finish() clears the line (carriage returns + spaces).
        assert!(s.ends_with("\r"));
        // No trailing newline was ever emitted (single-line updater).
        assert!(!s.contains('\n'));
    }

    #[test]
    fn unknown_total_shows_bare_count() {
        let mut buf: Vec<u8> = Vec::new();
        let mut w = ProgressWriter::new(&mut buf, 40);
        w.render(&prog(7, None));
        w.finish();
        let s = String::from_utf8(buf).unwrap();
        assert!(s.contains("scan: 7 —"));
    }

    #[test]
    fn finish_without_start_writes_nothing() {
        let mut buf: Vec<u8> = Vec::new();
        let mut w = ProgressWriter::new(&mut buf, 40);
        w.finish();
        assert!(buf.is_empty());
    }
}
