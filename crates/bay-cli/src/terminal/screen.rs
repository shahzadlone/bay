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
    osc: [u8; 20],
    used: usize,
    activity: Option<char>,
    modes: super::InputModes,
    modified_keys: u8,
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
                    if kind == b']' && matches!(byte, 7 | 0x1b) {
                        if let [b'0'..=b'2', b';', prefix @ ..] | [b';', prefix @ ..] =
                            &self.osc[..self.used]
                        {
                            self.activity = super::title::activity(prefix);
                        }
                    }
                    self.osc[..self.used].fill(0);
                    self.used = 0;
                    self.string = None;
                    begin = i;
                } else {
                    if kind == b']' && self.used < self.osc.len() {
                        self.osc[self.used] = byte;
                        self.used += 1;
                    }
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
                    // vt100's formatted display omits focus and xterm key
                    // reporting. Retain only completed mode changes, never
                    // an arbitrary CSI body or a terminal query.
                    if !self.discard_csi {
                        match (self.partial.as_slice(), byte) {
                            (b"\x1b", b'c') => {
                                self.activity = None;
                                self.modes = super::InputModes::default();
                                self.modified_keys = 0;
                            }
                            ([0x1b, b'[', b'?', params @ ..], b'h' | b'l')
                                if params.iter().all(|b| b.is_ascii_digit() || *b == b';') =>
                            {
                                self.modes.update(params, byte == b'h');
                            }
                            (b"\x1b[>4;1", b'm') => self.modified_keys = 1,
                            (b"\x1b[>4;2", b'm') => self.modified_keys = 2,
                            // Unsupported levels supersede a saved setting
                            // too; do not re-enable an obsolete level.
                            ([0x1b, b'[', b'>', b'4', b';', ..], b'm')
                            | (b"\x1b[>4" | b"\x1b[>", b'm')
                            | (b"\x1b[>4", b'n') => self.modified_keys = 0,
                            _ => (),
                        }
                    }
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
        if let Some(glyph) = self.activity {
            // Send a synthesized marker to the client's title filter. Never
            // forward the original title, which may contain the user's text.
            write!(out, "\x1b]2;π {glyph} \x07")?;
        }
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
        if self.modes.focus {
            out.write_all(b"\x1b[?1004h")?;
        }
        if self.modified_keys != 0 {
            write!(out, "\x1b[>4;{}m", self.modified_keys)?;
        }
        match self.string {
            // An inert OSC consumes the remaining bytes through BEL or ST;
            // other strings terminate on ST only. Never replay a title/query.
            Some(b']') => super::title::resume(&self.osc[..self.used], out),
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
    fn rejoin_mid_selector_cannot_reissue_a_terminal_query() {
        for query in [b"\x1b]10;?\x07", b"\x1b]11;?\x07"] {
            for split in 2..query.len() {
                let mut screen = Screen::default();
                screen.process("\x1b]2;π ⠹ busy\x07".as_bytes());
                screen.process(&query[..split]);
                let mut frame = Vec::new();
                screen.repaint(&mut frame).unwrap();
                frame.extend_from_slice(&query[split..]);
                let mut client = super::super::title::Title::new("amber".into());
                let mut out = Vec::new();
                client.forward(&frame, &mut out).unwrap();
                assert!(!out.windows(query.len()).any(|s| s == query));
                let painted = String::from_utf8_lossy(&out);
                assert!(
                    painted
                        .rsplit_once("\x1b]2;")
                        .unwrap()
                        .1
                        .starts_with("amber ⠹ Bay\x07")
                );
            }
        }
    }

    #[test]
    fn idle_title_transition_survives_rejoin_at_every_byte() {
        for title in ["\x1b];π > private\x07", "\x1b]2;π ⠹ private\x1b\\"] {
            for split in 0..=title.len() {
                let mut screen = Screen::default();
                screen.process(b"\x1b]0;previous\x07");
                screen.process(&title.as_bytes()[..split]);
                let mut frame = Vec::new();
                screen.repaint(&mut frame).unwrap();
                assert!(!String::from_utf8_lossy(&frame).contains("private"));
                let mut client = super::super::title::Title::new("amber".into());
                let mut out = Vec::new();
                client.forward(&frame, &mut out).unwrap();
                client
                    .forward(&title.as_bytes()[split..], &mut out)
                    .unwrap();
                let expected = if title.ends_with('\x07') {
                    "amber > Bay"
                } else {
                    "amber ⠹ Bay"
                };
                let painted = String::from_utf8_lossy(&out);
                assert!(
                    painted.contains(expected) && !painted.contains("private"),
                    "{split}: {painted:?}"
                );
            }
        }
    }

    #[test]
    fn warm_rejoin_preserves_activity_without_replaying_private_titles() {
        let mut screen = Screen::default();
        for byte in "\x1b]2;π ⠹ private/path\x1b\\\x1b]10;?\x07".as_bytes() {
            screen.process(std::slice::from_ref(byte));
        }
        let mut frame = Vec::new();
        screen.repaint(&mut frame).unwrap();
        assert!(frame.starts_with("\x1b]2;π ⠹ \x07".as_bytes()));
        assert!(!String::from_utf8_lossy(&frame).contains("private"));
        screen.process(b"\x1b");
        screen.process(b"c");
        frame.clear();
        screen.repaint(&mut frame).unwrap();
        assert!(!String::from_utf8_lossy(&frame).contains('⠹'));
        screen.process("\x1b]2;π > idle\x07".as_bytes());
        frame.clear();
        screen.repaint(&mut frame).unwrap();
        assert!(frame.starts_with("\x1b]2;π > \x07".as_bytes()));
    }

    #[test]
    fn warm_input_modes_are_canonical_and_reset_without_replaying_queries() {
        let enabled = b"\x1b[?25;01004;2004h\x1b[>4;1m\x1b[>4;2m\x1b[?1004$p\x1b[?4m";
        for split in 0..=enabled.len() {
            let mut screen = Screen::default();
            screen.process(&enabled[..split]);
            screen.process(&enabled[split..]);
            let mut frame = Vec::new();
            screen.repaint(&mut frame).unwrap();
            assert!(frame.ends_with(b"\x1b[?1004h\x1b[>4;2m"));
            assert!(!frame.windows(2).any(|w| w == b"$p"));
            screen.process(b"\x1b[?1004l\x1b[>4;1m");
            frame.clear();
            screen.repaint(&mut frame).unwrap();
            assert!(frame.ends_with(b"\x1b[>4;1m"));
            assert!(!frame.windows(5).any(|w| w == b"1004h"));
            for reset in [
                &b"\x1b[>4;0m"[..],
                b"\x1b[>4;3m",
                b"\x1b[>4m",
                b"\x1b[>4n",
                b"\x1bc",
            ] {
                screen.process(b"\x1b[>4;2m");
                screen.process(reset);
                frame.clear();
                screen.repaint(&mut frame).unwrap();
                assert!(!frame.windows(4).any(|w| w == b"\x1b[>4"));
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
