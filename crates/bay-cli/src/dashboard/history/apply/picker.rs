use super::super::review_key;
use super::{Clear, ClearType, KeyCode, Result, Write, cursor, execute, io, terminal};

pub(super) fn choose(
    title: &str,
    effect: &str,
    paths: bay_reconcile::Result<Vec<String>>,
) -> Result<Option<String>> {
    // A single unrelated unsafe file can prevent inventory. Exact review
    // still checks the selected path independently, as it did before.
    let mut paths = match paths {
        Ok(paths) if !paths.is_empty() => paths,
        Ok(_) => {
            return super::recovery::prompt(
                title,
                effect,
                "No changed paths. Project-relative path",
            );
        }
        Err(bay_reconcile::Error::Inventory(_)) => {
            return super::recovery::prompt(
                title,
                effect,
                "List unavailable. Project-relative path",
            );
        }
        Err(e) => return Err(e.into()),
    };
    let size @ (width, height) = terminal::size()?;
    require!(
        width >= 79 && height >= 8,
        "Enlarge terminal for path selection"
    );
    let page = usize::from(height - 6);
    let mut selected = 0usize;
    let mut input = String::new();
    let mut overflow = false;
    let mut out = io::stdout().lock();
    loop {
        execute!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        writeln!(out, " BAY / {title}\r\n {effect}\r")?;
        writeln!(
            out,
            " Changed paths ({}) / Up, Down or type an exact project-relative path\r",
            paths.len()
        )?;
        writeln!(out, " Enter previews / Esc cancels\r")?;
        if overflow {
            write!(out, " Input too long. Esc or Enter cancels.")?;
        } else if input.is_empty() {
            let start = selected / page * page;
            for (i, path) in paths.iter().enumerate().skip(start).take(page) {
                let mark = if i == selected { '>' } else { ' ' };
                let room = usize::from(width - 4);
                let escaped = path.escape_default().to_string();
                if escaped.len() > room {
                    writeln!(
                        out,
                        " {mark} ...{}\r",
                        &escaped[escaped.len() - (room - 3)..]
                    )?;
                } else {
                    writeln!(out, " {mark} {escaped}\r")?;
                }
            }
        } else {
            let escaped = input.escape_default();
            let skip = escaped
                .clone()
                .count()
                .saturating_sub(usize::from(width - 8));
            write!(out, " > {}", if skip > 0 { "..." } else { "" })?;
            for c in escaped.skip(skip) {
                write!(out, "{c}")?;
            }
        }
        out.flush()?;
        match review_key(size)? {
            Some(KeyCode::Enter) if !overflow => {
                return Ok(Some(if input.is_empty() {
                    paths.swap_remove(selected)
                } else {
                    input
                }));
            }
            Some(KeyCode::Up) if input.is_empty() => selected = selected.saturating_sub(1),
            Some(KeyCode::Down) if input.is_empty() => {
                selected = (selected + 1).min(paths.len() - 1)
            }
            Some(KeyCode::PageUp) if input.is_empty() => selected = selected.saturating_sub(page),
            Some(KeyCode::PageDown) if input.is_empty() => {
                selected = (selected + page).min(paths.len() - 1)
            }
            Some(KeyCode::Backspace) => {
                input.pop();
            }
            Some(KeyCode::Char(c)) if !c.is_control() => {
                overflow |= input.len() + c.len_utf8() > 4096;
                if !overflow {
                    input.push(c);
                }
            }
            _ => return Ok(None),
        }
    }
}
