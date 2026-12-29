//! Keep a workspace label even when an agent rewrites its title each frame.
//! Preserve the OMP state glyph only; titles can otherwise contain prompts,
//! provider names or private paths. Viewers omit terminal string operations.
use std::io::{self, Write};

pub(super) struct Title {
    label: String,
    state: State,
    watching: bool,
    pub(super) modes: InputModes,
    glyph: [u8; 16],
    used: usize,
}

/// DEC input modes belong to the attached program between host reviews.
#[derive(Default, Clone, Copy)]
pub(crate) struct InputModes {
    pub paste: bool,
    pub focus: bool,
}

impl InputModes {
    pub(super) fn update(&mut self, params: &[u8], enabled: bool) {
        for param in params.split(|&b| b == b';') {
            match param
                .split_at(param.iter().take_while(|&&b| b == b'0').count())
                .1
            {
                b"2004" => self.paste = enabled,
                b"1004" => self.focus = enabled,
                _ => (),
            }
        }
    }
}

#[derive(Clone, Copy)]
enum State {
    Text,
    Escape,
    Osc,
    Selector(u8),
    Csi,
    Private,
    Two,
    Stack(u8),
    StackArg,
    Title,
    End,
    OmitString { osc: bool },
    OmitEscape,
}

pub(super) fn activity(prefix: &[u8]) -> Option<char> {
    // An incomplete selector in a repaint is wrapped in a title so its
    // continuation can never issue a query on the newly attached terminal.
    let prefix = match prefix {
        [b';', b'0'..=b'2', b';', rest @ ..] | [b';', b';', rest @ ..] => rest,
        _ => prefix,
    };
    let tail = prefix.strip_prefix("π ".as_bytes())?;
    let end = tail.iter().position(|&x| x == b' ')?;
    let item = std::str::from_utf8(&tail[..end]).ok()?;
    let glyph = item.chars().next()?;
    matches!(glyph, '>' | '!' | ':' | '\u{2800}'..='\u{28ff}').then_some(glyph)
}

// Reconstruct only the public part of an unfinished title. In particular, a
// join after the marker needs no bytes from the prompt that follows it.
pub(super) fn resume(osc: &[u8], out: &mut impl Write) -> io::Result<()> {
    let prefix = match osc {
        [] | [b'0'..=b'2'] => {
            out.write_all(b"\x1b]2;;")?;
            return out.write_all(osc);
        }
        [b'0'..=b'2', b';', rest @ ..] | [b';', rest @ ..] => rest,
        _ => return out.write_all(b"\x1b]99999;"),
    };
    out.write_all(b"\x1b]2;")?;
    if let Some(marker) = activity(prefix) {
        return write!(out, "π {marker} ");
    }
    if "π ".as_bytes().starts_with(prefix)
        || matches!(
            prefix.strip_prefix("π ".as_bytes()),
            Some(
                [b'>' | b'!' | b':']
                    | [0xe2]
                    | [0xe2, 0xa0..=0xa3]
                    | [0xe2, 0xa0..=0xa3, 0x80..=0xbf]
            )
        )
    {
        return out.write_all(prefix);
    }
    out.write_all(b"|")
}

impl Title {
    pub fn new(label: String) -> Self {
        Self {
            label,
            state: State::Text,
            watching: false,
            modes: InputModes::default(),
            glyph: [0; 16],
            used: 0,
        }
    }

    pub(super) fn viewer(label: &str) -> Self {
        let mut title = Self::new(format!("Watching · input disabled / {label}"));
        title.watching = true;
        title
    }

    pub fn set(&self, out: &mut impl Write) -> io::Result<()> {
        let prefix = &self.glyph[..self.used];
        // A pending selector recovered as a wrapped title can turn out to
        // be a query (e.g. OSC 10). Leave the previous title untouched.
        if prefix.starts_with(b";")
            && !matches!(prefix, [b';', b'0'..=b'2', b';', ..] | [b';', b';', ..])
        {
            return Ok(());
        }
        let marker = activity(prefix);
        write!(
            out,
            "\x1b]2;{} {} Bay\x07",
            self.label,
            marker.unwrap_or('|')
        )
    }

    pub fn forward(&mut self, bytes: &[u8], out: &mut impl Write) -> io::Result<()> {
        use State::*;
        let mut start = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            if matches!(self.state, Text) {
                if byte == 0x1b {
                    out.write_all(&bytes[start..i])?;
                    self.state = Escape;
                }
                continue;
            }
            // ESC interrupts a string even when it isn't followed by ST.
            // Reprocess the new control, including any display operands.
            if matches!(self.state, OmitEscape) && byte != b'\\' {
                self.state = Escape;
            }
            self.state = match (self.state, byte) {
                // A second terminal should not inherit clipboard, hyperlink,
                // image or title operations from the writer. Keep no payload,
                // even when one operation spans many reads.
                (Escape, b']' | b'P' | b'_' | b'^' | b'X') if self.watching => {
                    // The removed ESC would cancel an unfinished display
                    // sequence, possibly already sent in a previous read.
                    out.write_all(b"\x18")?;
                    OmitString { osc: byte == b']' }
                }
                (OmitString { osc: true }, 7) | (OmitString { .. }, 0x18 | 0x1a) => Text,
                (OmitString { .. }, 0x1b) => OmitEscape,
                (OmitString { .. }, _) => self.state,
                (OmitEscape, b'\\') => Text,
                (Escape, b']') => Osc,
                (Escape, b'[') => Csi,
                (Escape | End, b'c') => {
                    self.modes = InputModes::default();
                    // RIS can clear the terminal title as well as the screen.
                    // Do not carry a partial selector or stale activity across it.
                    self.used = 0;
                    out.write_all(b"\x1bc")?;
                    self.set(out)?;
                    Text
                }
                // Hold the prefix until the final byte. Host review cancels
                // incomplete terminal operations before drawing its question.
                (Csi, b'?') => {
                    self.used = 0;
                    Private
                }
                (Private, b'0'..=b'9' | b';') if self.used < self.glyph.len() => {
                    self.glyph[self.used] = byte;
                    self.used += 1;
                    Private
                }
                (Csi, b'2') => Two,
                (Two, op @ (b'2' | b'3')) => Stack(op),
                // Save/pop operations belong to the host client's lifetime,
                // not to programs that may outlive their current client.
                (Stack(_), b't') => Text,
                (Stack(op), b';') => {
                    self.glyph[0] = op;
                    self.used = 0;
                    StackArg
                }
                (StackArg, b't') => Text,
                (StackArg, b'0'..=b'9' | b';') if self.used < self.glyph.len() - 1 => {
                    self.used += 1;
                    self.glyph[self.used] = byte;
                    StackArg
                }
                (Osc, b'0'..=b'2') => Selector(byte),
                (Selector(_), b';') | (Osc, b';') => {
                    self.used = 0;
                    Title
                }
                (Title, 7) | (End, b'\\') => {
                    self.set(out)?;
                    Text
                }
                (Title, 0x18 | 0x1a) => Text,
                (Title, 0x1b) => End,
                (Title, _) => {
                    if self.used < self.glyph.len() {
                        self.glyph[self.used] = byte;
                        self.used += 1;
                    }
                    Title
                }
                (End, b']') => Osc,
                (state, _) => {
                    match state {
                        Escape | End => out.write_all(b"\x1b")?,
                        Osc => out.write_all(b"\x1b]")?,
                        Csi => out.write_all(b"\x1b[")?,
                        Private => {
                            let params = &self.glyph[..self.used];
                            if matches!(byte, b'h' | b'l') {
                                self.modes.update(params, byte == b'h');
                            }
                            out.write_all(b"\x1b[?")?;
                            out.write_all(params)?;
                        }
                        Two => out.write_all(b"\x1b[2")?,
                        Stack(op) => out.write_all(&[0x1b, b'[', b'2', op])?,
                        StackArg => {
                            out.write_all(&[0x1b, b'[', b'2', self.glyph[0], b';'])?;
                            out.write_all(&self.glyph[1..1 + self.used])?;
                        }
                        Selector(d) => out.write_all(&[0x1b, b']', d])?,
                        _ => unreachable!(),
                    }
                    if byte == 0x1b {
                        Escape
                    } else {
                        out.write_all(&[byte])?;
                        Text
                    }
                }
            };
            start = i + 1;
        }
        if matches!(self.state, Text) {
            out.write_all(&bytes[start..])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_review_can_restore_split_application_input_modes() {
        for mode in [b"\x1b[?2004h", b"\x1b[?1004h"] {
            for split in 1..mode.len() {
                let mut title = Title::new("work".into());
                let mut out = Vec::new();
                title.forward(&mode[..split], &mut out).unwrap();
                assert!(out.is_empty());
                title.forward(&mode[split..], &mut out).unwrap();
                assert_eq!(out, mode);
            }
        }
        let stream = b"\x1b[?1004;2004;25h\x1b[?1004l";
        for width in 1..=stream.len() {
            let mut title = Title::new("work".into());
            let mut out = Vec::new();
            for part in stream.chunks(width) {
                title.forward(part, &mut out).unwrap();
            }
            assert_eq!(out, stream);
            assert!(title.modes.paste && !title.modes.focus);
            title.forward(b"\x1b[?2004l\x1b[?1004h", &mut out).unwrap();
            assert!(!title.modes.paste && title.modes.focus);
            title.forward(b"\x1bc", &mut out).unwrap();
            assert!(!title.modes.paste && !title.modes.focus);
        }
    }

    #[test]
    fn watch_omits_terminal_strings_without_losing_adjacent_display_bytes() {
        let stream = b"before\x1b]52;c;YWJj\x07\x1bPfoo\x07bar\x1b\\\x1b]2;private\x1b\\\x1b_Gimage\x1b\\\x1b]8;;url\x1b\\label\x1b]8;;\x07\x1b]52;c;cancel\x18\x1b]0;unfinished\x1b[31mafter";
        for width in 1..=stream.len() {
            let mut title = Title::viewer("work / LIVE");
            let mut out = Vec::new();
            title.set(&mut out).unwrap();
            for part in stream.chunks(width) {
                title.forward(part, &mut out).unwrap();
            }
            out.retain(|&b| b != 0x18);
            assert_eq!(
                out,
                "\x1b]2;Watching · input disabled / work / LIVE | Bay\x07beforelabel\x1b[31mafter"
                    .as_bytes()
            );
        }
    }

    #[test]
    fn watch_preserves_display_controls_when_strings_interrupt_or_are_interrupted() {
        let stream = b"a\x1b[31;\x1b]0;title\x07visible\x1b]52;c;x\x1b7xx\x1b]0;title\x1b8!\x1b]0;x\x1b(0\x1b(B";
        for split in 0..=stream.len() {
            let mut title = Title::viewer("work");
            let mut out = Vec::new();
            title.forward(&stream[..split], &mut out).unwrap();
            title.forward(&stream[split..], &mut out).unwrap();
            assert!(out.ends_with(b"\x1b(0\x1b(B"));
            let mut display = vt100::Parser::default();
            display.process(&out);
            assert_eq!(display.screen().contents(), "avisible!x");
        }
    }

    #[test]
    fn reset_restores_identity_even_inside_an_unfinished_title() {
        for (watch, label) in [
            (false, "work / LIVE"),
            (true, "Watching · input disabled / work / LIVE"),
        ] {
            let stream = "a\x1b]2;π ! private\x07\x1b[?2004h\x1bcx\x1b]2;;pending\x1bcy".as_bytes();
            for split in 0..=stream.len() {
                let mut title = if watch {
                    Title::viewer("work / LIVE")
                } else {
                    Title::new(label.into())
                };
                let mut out = Vec::new();
                title.forward(&stream[..split], &mut out).unwrap();
                title.forward(&stream[split..], &mut out).unwrap();
                assert!(!title.modes.paste);
                let text = String::from_utf8(out).unwrap();
                assert!(!text.contains("private") && !text.contains("pending"));
                let mut resets = text.split("\x1bc").skip(1);
                for next in ['x', 'y'] {
                    assert!(
                        resets
                            .next()
                            .unwrap()
                            .starts_with(&format!("\x1b]2;{label} | Bay\x07{next}"))
                    );
                }
            }
        }
    }

    #[test]
    fn titles_keep_distinct_labels_across_arbitrary_fragmentation() {
        let stream = "before\x1b[22;2t\x1b]2;π ⠶ /private/path\x07\x1b[2Jafter\x1b[23;0t\x1b]0;question\x1b\\\x1b]10;?\x07\x1b[22t\x1b[23t".as_bytes();
        for name in ["amber / Draft", "birch / Draft", "cobalt / LIVE"] {
            for split in 0..=stream.len() {
                let mut title = Title::new(name.into());
                let mut bytes = Vec::new();
                title.forward(&stream[..split], &mut bytes).unwrap();
                title.forward(&stream[split..], &mut bytes).unwrap();
                assert_eq!(
                    String::from_utf8(bytes).unwrap(),
                    format!(
                        "before\x1b]2;{name} ⠶ Bay\x07\x1b[2Jafter\x1b]2;{name} | Bay\x07\x1b]10;?\x07"
                    )
                );
            }
        }
    }
}
