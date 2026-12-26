//! Reconstruct a viewport, never a byte suffix. A writer, viewer and handoff
//! all start from the same supervisor-owned display. Live output is unchanged.
use std::io::{self, Write};

pub(crate) const INITIAL: (u16, u16) = (100, 30);

#[derive(Default)]
pub(crate) struct Screen {
    parser: Option<vt100::Parser>,
    // At most three bytes of a scalar or one incomplete escape sequence.
    partial: Vec<u8>,
    string: Option<u8>,
    discard_csi: bool,
}

impl Screen {
    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        // Bound the grid allocation even when a client sends arbitrary sizes.
        if cols == 0
            || rows == 0
            || u32::from(cols) * u32::from(rows) > 262_144
            || cols > 4096
            || rows > 4096
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsupported terminal dimensions",
            ));
        }
        if let Some(parser) = self.parser.as_mut() {
            if parser.screen().size() != (rows, cols) {
                parser.screen_mut().set_size(rows, cols);
            }
        } else {
            self.parser = Some(vt100::Parser::new(rows, cols, 0));
        }
        Ok(())
    }

    pub fn process(&mut self, bytes: &[u8]) {
        let parser = self
            .parser
            .get_or_insert_with(|| vt100::Parser::new(INITIAL.1, INITIAL.0, 0));
        let mut begin = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            if let Some(kind) = self.string {
                // OSC can grow without bound in a std-enabled VTE parser. No
                // string payload is needed to paint cells. ST starts with ESC.
                if matches!(byte, 0x18 | 0x1a | 0x1b) || (kind == b']' && byte == 7) {
                    self.string = None;
                    begin = i;
                } else {
                    continue;
                }
            }
            match (self.partial.as_slice(), byte) {
                (_, 0x1b) => {
                    self.partial.clear();
                    self.partial.push(byte);
                    self.discard_csi = false;
                }
                (_, 0x18 | 0x1a) => {
                    self.partial.clear();
                    self.discard_csi = false;
                }
                (b"\x1b", kind @ (b']' | b'P' | b'X' | b'^' | b'_')) => {
                    // The preceding ESC may have been in a previous read.
                    parser.process(&bytes[begin..i]);
                    parser.process(b"\x18");
                    self.partial.clear();
                    self.string = Some(kind);
                }
                ([0x1b, ..], 0..=0x1f | 0x7f) => (),
                (b"\x1b", b'[') => self.partial.push(byte),
                // A long run of leading zeroes is still one valid parameter.
                // Retain its canonical prefix, not the unbounded wire form.
                ([0x1b, b'[', .., b'0'], b'0'..=b'9')
                    if !self.partial[self.partial.len() - 2].is_ascii_digit() =>
                {
                    self.partial.pop();
                    self.partial.push(byte);
                }
                ([0x1b, ..], 0x20..=0x2f) | ([0x1b, b'[', ..], 0x30..=0x3f) => {
                    if self.partial.len() < 128 {
                        self.partial.push(byte);
                    } else {
                        self.discard_csi = true;
                    }
                }
                ([0x1b, ..], _) => {
                    self.partial.clear();
                    self.discard_csi = false;
                }
                (_, 0xc2..=0xf4) => {
                    self.partial.clear();
                    self.partial.push(byte);
                }
                ([lead, ..], 0x80..=0xbf)
                    if self.partial.len() + 1 < lead.leading_ones() as usize =>
                {
                    self.partial.push(byte)
                }
                _ => self.partial.clear(),
            }
        }
        if self.string.is_none() {
            parser.process(&bytes[begin..]);
        }
    }

    pub fn repaint(&self, out: &mut impl Write) -> io::Result<()> {
        let Some(parser) = &self.parser else {
            return Ok(());
        };
        let screen = parser.screen();
        if screen.alternate_screen() {
            // Exit only on a temporary copy. The actual application can switch
            // back after reattach and expects its former screen and cursor.
            let mut primary = vt100::Parser::new(1, 1, 0);
            *primary.screen_mut() = screen.clone();
            primary.process(b"\x1b[?1049l");
            out.write_all(&primary.screen().contents_formatted())?;
            out.write_all(b"\x1b[?1049h")?;
        }
        out.write_all(&screen.state_formatted())?;
        match self.string {
            // An inert OSC consumes the remaining bytes through BEL or ST;
            // other strings terminate on ST only. Never replay a title/query.
            Some(b']') => out.write_all(b"\x1b]99999;"),
            Some(_) => out.write_all(b"\x1b^"),
            None if self.discard_csi => out.write_all(b"\x1b[? ?"),
            None => out.write_all(&self.partial),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(initial: &[u8], tail: &[u8]) {
        for split in 0..=tail.len() {
            let mut display = Screen::default();
            display.resize(101, 28).unwrap();
            display.process(initial);
            display.process(&tail[..split]);
            let mut frame = Vec::new();
            display.repaint(&mut frame).unwrap();
            let mut receiver = vt100::Parser::new(28, 101, 0);
            receiver.process(&frame);
            let mut control = vt100::Parser::new(28, 101, 0);
            control.process(initial);
            control.process(&tail[..split]);
            for part in [&[][..], &tail[split..], b"\x1b[1CX", b"\x1b[?1049l!"] {
                control.process(part);
                receiver.process(part);
                let (actual, want) = (receiver.screen(), control.screen());
                assert_eq!(actual.contents(), want.contents(), "split {split}");
                assert_eq!(
                    actual.cursor_position(),
                    want.cursor_position(),
                    "split {split}"
                );
                assert_eq!(actual.alternate_screen(), want.alternate_screen());
                assert_eq!(actual.bracketed_paste(), want.bracketed_paste());
            }
        }
    }

    #[test]
    fn fragmented_stream_rejoins_the_same_frame() {
        compare(
            b"test",
            format!("\x1b[{}2;{}1HX", "0".repeat(200), "0".repeat(150)).as_bytes(),
        );
        let mut initial =
            b"shell> \x1b[?1049h\x1b[?2004h\x1b[2J\x1b[Hquestion\x1b[27;1Hinput: unsent".to_vec();
        initial.extend_from_slice("\x1b[8;2H⠹".repeat(4096).as_bytes());
        compare(&initial, "\x1b[8;2H答\x1b[27;14H".as_bytes());
        compare(b"shell> ", b"\x1b]0;title\x07visible\x1b[2;\x075Htext");
        compare(b"before", b"\x1b[1;101HXwrap");
    }
}
