//! Keep a workspace label even when an agent rewrites its title each frame.
//! Preserve the OMP state glyph only; titles can otherwise contain prompts,
//! provider names or private paths. Other OSC operations pass through.
use std::io::{self, Write};

pub(super) struct Title {
    label: String,
    state: State,
    glyph: [u8; 16],
    used: usize,
}

#[derive(Clone, Copy)]
enum State {
    Text,
    Escape,
    Osc,
    Selector(u8),
    Csi,
    Two,
    Stack(u8),
    StackArg,
    Title,
    End,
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
            glyph: [0; 16],
            used: 0,
        }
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
            self.state = match (self.state, byte) {
                (Escape, b']') => Osc,
                (Escape, b'[') => Csi,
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
