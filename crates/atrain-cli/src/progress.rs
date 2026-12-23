//! stderr progress rendering for long-running CLI operations.
//!
//! On a TTY a single self-updating line prefixed with a Braille-dot spinner
//! glyph (`⠹ scan: 12/134 (9%) — file.jsonl`) is written to stderr and
//! cleared when the operation finishes. A background ticker advances the
//! glyph while the line is active, so it keeps spinning even when an
//! operation goes quiet between progress updates. When output is redirected,
//! or `--quiet`/`--json` is passed, progress is suppressed so it never
//! pollutes piped/JSON output.
//!
//! The renderer is generic over the writer so it can be unit-tested without
//! a real terminal.

use std::io::{IsTerminal, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use atrain_core::progress::{Progress, ProgressSink};

/// Braille-dot spinner frames, cycled in order (the classic
/// `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏` animation).
const SPINNER_FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// Delay between spinner frames while progress is active.
const SPINNER_TICK: Duration = Duration::from_millis(80);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Mutable rendering state shared between foreground progress updates and the
/// background spinner ticker.
struct RenderCore<W: Write> {
    out: W,
    /// Terminal width, used to pad the line so remnants of a longer previous
    /// update are erased.
    width: u16,
    /// Display width of the last line written (for clearing on finish).
    last_len: usize,
    started: bool,
    /// Index of the next Braille spinner frame.
    frame: usize,
    /// Most recent progress update to redraw on spinner ticks.
    current: Option<Progress>,
}

impl<W: Write> RenderCore<W> {
    fn draw(&mut self) {
        let Some(p) = self.current.as_ref() else {
            return;
        };
        let glyph = SPINNER_FRAMES[self.frame % SPINNER_FRAMES.len()];
        self.frame += 1;
        let line = format!("{glyph} {}: {} — {}", p.op, p.counter(), p.item);
        let pad = (self.width as usize).saturating_sub(line.chars().count());
        let padded = format!("{line}{}", " ".repeat(pad));
        // `\r` returns to column 0; no trailing newline keeps it on one line.
        let _ = write!(self.out, "\r{padded}");
        let _ = self.out.flush();
        self.last_len = line.chars().count();
        self.started = true;
    }

    fn finish(&mut self) {
        if self.started {
            let _ = write!(self.out, "\r{}\r", " ".repeat(self.last_len));
            let _ = self.out.flush();
            self.started = false;
            self.current = None;
        }
    }
}

struct Animator {
    stop: mpsc::Sender<()>,
    handle: JoinHandle<()>,
}

/// Renders progress updates as a single self-updating line.
pub struct ProgressWriter<W: Write> {
    core: Arc<Mutex<RenderCore<W>>>,
    animator: Option<Animator>,
}

impl<W: Write> ProgressWriter<W> {
    /// Construct a synchronous writer: the spinner advances once per
    /// [`render`](Self::render) call. Use [`animated`](Self::animated) for
    /// the CLI's continuously spinning line.
    pub fn new(out: W, width: u16) -> Self {
        Self {
            core: Arc::new(Mutex::new(RenderCore {
                out,
                width: width.max(1),
                last_len: 0,
                started: false,
                frame: 0,
                current: None,
            })),
            animator: None,
        }
    }

    /// Construct a writer whose spinner keeps advancing on a background
    /// ticker while a progress line is displayed, even when no new progress
    /// updates arrive.
    pub fn animated(out: W, width: u16) -> Self
    where
        W: Write + Send + 'static,
    {
        let mut writer = Self::new(out, width);
        let core = Arc::clone(&writer.core);
        let (stop, wake) = mpsc::channel();
        let handle = thread::spawn(move || {
            loop {
                match wake.recv_timeout(SPINNER_TICK) {
                    Err(RecvTimeoutError::Timeout) => {
                        let mut core = lock(&core);
                        if core.started {
                            core.draw();
                        }
                    }
                    _ => break,
                }
            }
        });
        writer.animator = Some(Animator { stop, handle });
        writer
    }

    /// Render one update, overwriting the previous line in place.
    pub fn render(&mut self, p: &Progress) {
        let mut core = lock(&self.core);
        core.current = Some(p.clone());
        core.draw();
    }

    /// Stop the spinner and clear the progress line (call once when the
    /// operation completes).
    pub fn finish(&mut self) {
        self.stop_animation();
        let mut core = lock(&self.core);
        core.finish();
    }

    fn stop_animation(&mut self) {
        if let Some(animator) = self.animator.take() {
            let _ = animator.stop.send(());
            let _ = animator.handle.join();
        }
    }
}

impl<W: Write> Drop for ProgressWriter<W> {
    fn drop(&mut self) {
        self.stop_animation();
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
    Some(ProgressWriter::animated(std::io::stderr(), width))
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
        // Each update is prefixed with \r and a spinner glyph, and contains
        // the counter; the glyph advances with every update.
        assert!(s.contains("\r⠋ scan: 1/2 (50%)"));
        assert!(s.contains("\r⠙ scan: 2/2 (100%)"));
        // finish() clears the line (carriage returns + spaces).
        assert!(s.ends_with("\r"));
        // No trailing newline was ever emitted (single-line updater).
        assert!(!s.contains('\n'));
    }

    #[test]
    fn unknown_total_shows_bare_count() {
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut w = ProgressWriter::new(&mut buf, 40);
            w.render(&prog(7, None));
            w.finish();
        }
        let s = String::from_utf8(buf).unwrap();
        assert!(s.contains("scan: 7 —"));
    }

    #[test]
    fn spinner_frames_cycle_with_each_update() {
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut w = ProgressWriter::new(&mut buf, 60);
            for i in 0..12 {
                w.render(&prog(i, None));
            }
        }
        let s = String::from_utf8(buf).unwrap();
        // The first ten updates use the ten distinct frames in order; the
        // eleventh wraps around to the first frame again.
        for (i, frame) in SPINNER_FRAMES.iter().enumerate() {
            assert!(s.contains(&format!("\r{frame} scan: {i} —")));
        }
        assert!(s.contains(&format!("\r{} scan: 10 —", SPINNER_FRAMES[0])));
        assert!(s.contains(&format!("\r{} scan: 11 —", SPINNER_FRAMES[1])));
    }

    #[test]
    fn finish_without_start_writes_nothing() {
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut w = ProgressWriter::new(&mut buf, 40);
            w.finish();
        }
        assert!(buf.is_empty());
    }

    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn animated_progress_spins_between_updates() {
        let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        let mut w = ProgressWriter::animated(SharedBuf(Arc::clone(&buf)), 60);

        // The ticker must not draw anything before the first update.
        thread::sleep(SPINNER_TICK * 2);
        assert!(lock(&buf).is_empty());

        w.render(&prog(1, Some(2)));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let s = String::from_utf8(lock(&buf).clone()).unwrap();
            if s.contains(&format!("\r{} scan: 1/2 (50%)", SPINNER_FRAMES[1])) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "spinner did not advance without a new progress update: {s:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }

        w.finish();
        let after_finish = lock(&buf).len();
        thread::sleep(SPINNER_TICK * 2);
        assert_eq!(
            lock(&buf).len(),
            after_finish,
            "ticker kept drawing after finish"
        );
    }
}
