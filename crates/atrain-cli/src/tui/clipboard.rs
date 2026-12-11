//! Screen capture and clipboard copy for the TUI (Ctrl-Y).
//!
//! Two pieces:
//!
//! - [`screen_text`] flattens the last drawn frame into plain text (one
//!   line per row, trailing spaces stripped, trailing blank lines dropped).
//! - [`copy_to_clipboard`] pipes text into the first available clipboard
//!   helper (`wl-copy`, `xclip`, `xsel`, `pbcopy`, `clip`), matching the
//!   repo's shell-out style (see `atrain_core::git`) instead of pulling in
//!   a clipboard crate.

use std::io::Write;
use std::process::{Command, Stdio};

use ratatui::buffer::Buffer;

/// Flatten a terminal buffer into plain text: one line per buffer row,
/// trailing whitespace stripped per line, trailing blank lines dropped.
pub fn screen_text(buffer: &Buffer) -> String {
    let area = buffer.area();
    let mut lines: Vec<String> = Vec::with_capacity(area.height as usize);
    for y in area.top()..area.bottom() {
        let mut line = String::new();
        for x in area.left()..area.right() {
            if let Some(cell) = buffer.cell((x, y)) {
                line.push_str(cell.symbol());
            }
        }
        lines.push(line.trim_end().to_string());
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// One clipboard helper: the program plus fixed arguments.
#[derive(Debug, Clone)]
pub struct ClipboardTool {
    pub name: String,
    pub args: Vec<String>,
}

/// Clipboard helpers tried in order (Wayland, X11, macOS, WSL/Windows).
fn clipboard_tools() -> Vec<ClipboardTool> {
    vec![
        ClipboardTool {
            name: "wl-copy".into(),
            args: Vec::new(),
        },
        ClipboardTool {
            name: "xclip".into(),
            args: vec!["-selection".into(), "clipboard".into()],
        },
        ClipboardTool {
            name: "xsel".into(),
            args: vec!["--clipboard".into(), "--input".into()],
        },
        ClipboardTool {
            name: "pbcopy".into(),
            args: Vec::new(),
        },
        ClipboardTool {
            name: "clip".into(),
            args: Vec::new(),
        },
    ]
}

/// Copy `text` into the system clipboard via the first helper that works.
/// Returns the helper's name on success; otherwise an error describing
/// why nothing succeeded.
pub fn copy_to_clipboard(text: &str) -> Result<String, String> {
    copy_with(text, &clipboard_tools())
}

/// Pipe `text` into each tool's stdin until one accepts it. Tools that are
/// not installed are skipped; a tool that exits unsuccessfully (or fails
/// while reading stdin, e.g. no X display) moves on to the next.
fn copy_with(text: &str, tools: &[ClipboardTool]) -> Result<String, String> {
    let mut last_err = format!(
        "no clipboard tool found (tried {})",
        tools
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    for tool in tools {
        let spawned = Command::new(&tool.name)
            .args(&tool.args)
            .stdin(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            // Not installed (or not executable): try the next helper.
            Err(_) => continue,
        };
        let written = child
            .stdin
            .take()
            .map(|mut stdin| stdin.write_all(text.as_bytes()));
        let outcome = match written {
            Some(Ok(())) => child.wait().map(|status| status.success()),
            Some(Err(e)) => Err(e),
            None => Err(std::io::Error::other("stdin unavailable")),
        };
        match outcome {
            Ok(true) => return Ok(tool.name.clone()),
            Ok(false) => last_err = format!("{} exited unsuccessfully", tool.name),
            Err(e) => last_err = format!("{}: {e}", tool.name),
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    #[test]
    fn screen_text_joins_rows_and_strips_trailing_whitespace() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 5, 3));
        buffer.cell_mut((0, 0)).unwrap().set_symbol("h");
        buffer.cell_mut((1, 0)).unwrap().set_symbol("i");
        buffer.cell_mut((0, 1)).unwrap().set_symbol("there");
        // Row 2 stays empty; trailing blank lines are dropped entirely.
        assert_eq!(screen_text(&buffer), "hi\nthere");
    }

    #[test]
    fn screen_text_keeps_interior_blank_lines() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 3, 3));
        buffer.cell_mut((0, 0)).unwrap().set_symbol("a");
        buffer.cell_mut((0, 2)).unwrap().set_symbol("c");
        assert_eq!(screen_text(&buffer), "a\n\nc");
    }

    #[test]
    fn copy_with_pipes_text_to_the_tool_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("clip.txt");
        let tools = vec![ClipboardTool {
            name: "tee".into(),
            args: vec![out.to_string_lossy().into_owned()],
        }];
        assert_eq!(copy_with("hello clipboard", &tools).unwrap(), "tee");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "hello clipboard");
    }

    #[test]
    fn copy_with_skips_missing_tools() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("clip.txt");
        let tools = vec![
            ClipboardTool {
                name: "definitely-not-a-real-tool".into(),
                args: Vec::new(),
            },
            ClipboardTool {
                name: "tee".into(),
                args: vec![out.to_string_lossy().into_owned()],
            },
        ];
        assert_eq!(copy_with("fallback", &tools).unwrap(), "tee");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "fallback");
    }

    #[test]
    fn copy_with_reports_when_no_tool_works() {
        let tools = vec![ClipboardTool {
            name: "definitely-not-a-real-tool".into(),
            args: Vec::new(),
        }];
        let err = copy_with("x", &tools).unwrap_err();
        assert!(err.contains("no clipboard tool found"), "{err}");
        assert!(err.contains("definitely-not-a-real-tool"), "{err}");
    }
}
