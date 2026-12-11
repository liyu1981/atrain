//! Screen capture and OSC 52 clipboard copy for the TUI (Ctrl-Y).
//!
//! Two pieces:
//!
//! - [`screen_text`] flattens the last drawn frame into plain text (one
//!   line per row, trailing spaces stripped, trailing blank lines dropped).
//! - [`copy_to_clipboard`] emits an OSC 52 escape sequence
//!   (`ESC ] 52 ; c ; <base64> BEL`) on stdout. The terminal emulator
//!   decodes the payload and writes it to the *local* clipboard, so the
//!   copy works over SSH and in headless sessions where no native
//!   clipboard helper (`xclip`, `wl-copy`, …) could run. The terminal may
//!   silently refuse (clipboard access disabled, multiplexer without
//!   passthrough), so success is best-effort.

use std::io::{self, Write};

use ratatui::buffer::Buffer;

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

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

/// Standard base64 (RFC 4648) encoding, hand-rolled to avoid a dependency.
pub fn b64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).map(|&b| u32::from(b)).unwrap_or(0);
        let b2 = chunk.get(2).map(|&b| u32::from(b)).unwrap_or(0);
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_ALPHABET[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// The OSC 52 escape sequence that asks the terminal to put `text` on the
/// system clipboard (`c` = clipboard; BEL-terminated for compatibility).
pub fn osc52_sequence(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", b64_encode(text.as_bytes()))
}

/// Send `text` to the terminal's clipboard via OSC 52. `Ok` only means the
/// sequence reached stdout — the terminal decides whether to honour it.
pub fn copy_to_clipboard(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(osc52_sequence(text).as_bytes())?;
    stdout.flush()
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
    fn b64_matches_rfc_4648_vectors() {
        assert_eq!(b64_encode(b""), "");
        assert_eq!(b64_encode(b"f"), "Zg==");
        assert_eq!(b64_encode(b"fo"), "Zm8=");
        assert_eq!(b64_encode(b"foo"), "Zm9v");
        assert_eq!(b64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(b64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn b64_encodes_utf8_bytes() {
        // "é" is 0xC3 0xA9 in UTF-8.
        assert_eq!(b64_encode("é".as_bytes()), "w6k=");
    }

    #[test]
    fn osc52_sequence_is_bel_terminated_and_b64_encoded() {
        assert_eq!(osc52_sequence("hi"), "\x1b]52;c;aGk=\x07");
        // Multi-line text is encoded as one unbroken payload (no wrapping).
        let seq = osc52_sequence("a\nb");
        assert!(seq.starts_with("\x1b]52;c;") && seq.ends_with('\x07'));
        let payload: String = seq["\x1b]52;c;".len()..seq.len() - 1].chars().collect();
        assert!(!payload.contains('\n'), "{seq:?}");
        assert_eq!(payload, b64_encode("a\nb".as_bytes()));
    }
}
