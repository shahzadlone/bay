//! The interactive library only. Keep styling out of list, status and JSON.
use super::{Filters, Inventory, Selection, name, text};
use crate::brand::{Harbor, MARK};
use crossterm::{
    cursor::MoveTo,
    terminal::{Clear, ClearType},
};
use std::{
    fmt::{self, Write as _},
    io::{self, Write as _},
};

pub(super) const PLAIN: &str = "";
pub(super) const CYAN: &str = "\x1b[1;38;5;45m";
const BLUE: &str = "\x1b[38;5;39m";
pub(super) const AMBER: &str = "\x1b[38;5;214m";
pub(super) const SELECTED: &str = "\x1b[1;38;2;175;255;223;48;2;24;71;83m";
const KEY: &str = "\x1b[1;30;48;5;39m";

#[derive(Clone, Copy, Default)]
pub(super) enum Detail {
    #[default]
    Overview,
    Entry,
    Saves,
}

impl Detail {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Overview => Self::Entry,
            Self::Entry => Self::Saves,
            Self::Saves => Self::Overview,
        }
    }
}

pub(super) struct View {
    pub size: (u16, u16),
    color: bool,
    frame: String,
    previous: String,
}

// Each line has its own cell budget. Names and IDs are ASCII. Escape paths at
// the call site and never let arbitrary input add controls or wide cells.
pub(super) struct Line<'a> {
    output: &'a mut String,
    left: usize,
    color: bool,
    clipped: bool,
}

pub(super) fn shorten(label: &str, width: usize) -> std::borrow::Cow<'_, str> {
    if label.chars().count() <= width {
        return label.into();
    }
    let tail = width / 2;
    let end = label.char_indices().rev().nth(tail - 1).unwrap().0;
    let head = width - tail - 1;
    format!("{label:.head$}…{}", &label[end..]).into()
}

impl fmt::Write for Line<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            if self.left == 0 {
                self.clipped = true;
                break;
            }
            self.output.push(match c {
                ' '..='~' => c,
                '·' | '—' | '…' | '≋' | '─' if self.color => c,
                '·' => '|',
                '—' | '─' => '-',
                '≋' | '…' => '~',
                _ => '?',
            });
            self.left -= 1;
        }
        Ok(())
    }
}

impl Line<'_> {
    pub(super) fn span(&mut self, style: &str, args: fmt::Arguments<'_>) {
        if self.left == 0 {
            return;
        }
        let styled = self.color && !style.is_empty();
        if styled {
            self.output.push_str(style);
        }
        self.write_fmt(args).unwrap();
        if self.clipped {
            self.output.pop();
            self.output.push(if self.color { '…' } else { '~' });
        }
        if styled {
            self.output.push_str("\x1b[0m");
        }
    }

    fn fill_selection(&mut self) {
        let width = self.left;
        if width > 0 && self.color {
            self.span(SELECTED, format_args!("{:width$}", ""));
        }
    }
}

impl View {
    pub fn new() -> Self {
        Self {
            size: (0, 0),
            color: crate::brand::color(),
            frame: String::new(),
            previous: String::new(),
        }
    }

    pub fn compact(&self) -> bool {
        self.size.0 < 60 || self.size.1 < 12
    }

    pub fn invalidate(&mut self) {
        self.previous.clear();
    }

    pub(super) fn begin(&mut self) {
        self.frame.clear();
        write!(self.frame, "{}{}", MoveTo(0, 0), Clear(ClearType::All)).unwrap();
    }

    pub(super) fn at(&mut self, row: usize) -> Line<'_> {
        let gutter = if self.size.0 >= 60 { 2 } else { 0 };
        write!(self.frame, "{}", MoveTo(gutter, row as u16)).unwrap();
        Line {
            output: &mut self.frame,
            left: usize::from(self.size.0.saturating_sub((2 * gutter).max(1))),
            color: self.color,
            clipped: false,
        }
    }

    pub fn draw(
        &mut self,
        inventory: &Inventory,
        selection: &Selection,
        filtered: &[super::Hit],
        pos: Option<usize>,
        notice: &str,
        searching: bool,
    ) -> io::Result<()> {
        let (cols, rows) = (usize::from(self.size.0), usize::from(self.size.1));
        self.begin();
        if cols < 34 || rows < 7 {
            let hint = if searching {
                "Esc cancel · Enter keep"
            } else {
                "Read only · enlarge · q quit"
            };
            self.at(0).span(AMBER, format_args!(" {hint}"));
        } else {
            let mut title = self.at(0);
            if !searching || title.left >= 82 {
                title.span(CYAN, format_args!("{MARK}Workspaces"));
            }
            if !inventory.items.is_empty() || searching {
                title.span(
                    PLAIN,
                    format_args!("   {}/{}  /", filtered.len(), inventory.items.len()),
                );
                let room = title.left.saturating_sub(usize::from(searching));
                let skip = selection.query.chars().count().saturating_sub(room);
                let start = selection
                    .query
                    .char_indices()
                    .nth(skip)
                    .map_or(selection.query.len(), |(i, _)| i);
                title.span(PLAIN, format_args!("{}", &selection.query[start..]));
                if searching {
                    title.span(CYAN, format_args!("_"));
                }
                title.span(PLAIN, format_args!("{}", selection.filters));
                if let Some(p) = pos.filter(|_| !selection.query.is_empty()) {
                    let hit = &filtered[p];
                    let matched = hit.matched(&inventory.items, selection.query.len());
                    title.span(CYAN, format_args!("  {}: [{matched}]", hit.field.label()));
                }
            }
            let header = if rows >= 15 || (rows >= 13 && cols >= 88) {
                3
            } else if rows >= 10 {
                2
            } else {
                1
            };
            if header > 1 {
                if inventory.items.is_empty() {
                    let mut rule = self.at(1);
                    rule.span(BLUE, format_args!("{}", "─".repeat(rule.left)));
                } else {
                    self.counts(inventory);
                }
            }

            let warning = inventory.warning();
            let message = warning.unwrap_or(notice);
            let footer = rows - 1;
            let bottom = footer
                - if message.is_empty() {
                    0
                } else {
                    let room = cols.saturating_sub(6);
                    let max = if rows >= 15 {
                        3
                    } else if rows >= 12 {
                        2
                    } else {
                        1
                    };
                    if message.chars().count() <= room {
                        1
                    } else {
                        max
                    }
                };
            if inventory.items.is_empty() {
                if warning.is_none() {
                    self.empty(header, bottom);
                }
            } else if filtered.is_empty() {
                self.at(header).span(
                    AMBER,
                    format_args!(" No matches · Esc cancels search or clears filters"),
                );
            } else {
                let gap = usize::from(rows >= 13);
                let details = if rows >= 12 {
                    5 + usize::from(cols < 88)
                } else if rows >= 10 {
                    4
                } else {
                    2
                };
                let page = bottom.saturating_sub(header + 1 + gap + details).max(1);
                let start = pos.unwrap_or(0) / page * page;
                let visible = &filtered[start..(start + page).min(filtered.len())];
                self.row(header, inventory, None, false);
                for (i, hit) in visible.iter().enumerate() {
                    self.row(
                        header + 1 + i,
                        inventory,
                        Some(hit.index),
                        Some(start + i) == pos,
                    );
                }
                let y = header + 1 + visible.len() + gap;
                if gap > 0 && y < bottom {
                    let mut rule = self.at(y - 1);
                    rule.span(BLUE, format_args!("{}", "─".repeat(rule.left)));
                }
                if let Some(p) = pos {
                    self.details(inventory, filtered[p].index, y, bottom, selection.detail);
                } else {
                    self.at(y).span(
                        AMBER,
                        format_args!(" No selection · j/k select a workspace"),
                    );
                }
            }
            self.message(message, bottom, footer);
            let unavailable =
                pos.is_some_and(|p| inventory.items[filtered[p].index]["unavailable"] == true);
            let hints: &[&str] = if searching {
                &["Enter keep", "Esc cancel", "Name, ID, entry, preset or tag"]
            } else if self.compact() {
                &["Read only", "enlarge for actions"]
            } else if warning.is_some() || unavailable {
                &["Read only", "R retry", "j/k select"]
            } else if inventory.items.is_empty() {
                &[]
            } else if filtered.is_empty() {
                &["Esc clear filters", "/ find", "n new"]
            } else if pos.is_none() {
                &["j/k select", "/ find", "R refresh", "n new"]
            } else if pos.is_some_and(|p| inventory.items[filtered[p].index]["version"] != 2) {
                &["Enter open", "j/k move", "/ find", "n new"]
            } else {
                &[
                    "Enter open",
                    "j/k move",
                    "/ find",
                    "Tab details",
                    "n new",
                    "h history",
                ]
            };
            self.keys(footer, hints, searching);
        }
        self.publish()
    }

    pub(super) fn publish(&mut self) -> io::Result<()> {
        // The observer can complete a whole sweep of off-screen Git checks.
        // Only publish changed frames, except after explicit input or a modal.
        if self.frame != self.previous {
            let mut out = io::stdout().lock();
            out.write_all(self.frame.as_bytes())?;
            out.flush()?;
            std::mem::swap(&mut self.previous, &mut self.frame);
        }
        Ok(())
    }

    fn counts(&mut self, inventory: &Inventory) {
        let (mut running, mut detached, mut stopped, mut attention) = (0, 0, 0, 0);
        for row in inventory.items.iter() {
            match text(row, "phase") {
                "running" => running += 1,
                "detached" => detached += 1,
                "stopped" => stopped += 1,
                _ => (),
            }
            if Filters::attention(row) {
                attention += 1;
            }
        }
        let mut line = self.at(1);
        if line.left >= 60 {
            line.span(BLUE, format_args!(" {} total  ", inventory.items.len()));
        }
        line.span(
            PLAIN,
            format_args!(" {running} running   {detached} detached   {stopped} stopped"),
        );
        if line.left >= 14 {
            line.span(
                if attention > 0 { AMBER } else { PLAIN },
                format_args!("   {attention} attention"),
            );
        }
    }

    fn row(&mut self, y: usize, inventory: &Inventory, index: Option<usize>, selected: bool) {
        let mut line = self.at(y);
        let mark = if selected { '>' } else { ' ' };
        let (label, phase, mode, barrier, network, git, tone) = if let Some(i) = index {
            let row = &inventory.items[i];
            if row["unavailable"] == true {
                line.span(
                    if selected { SELECTED } else { AMBER },
                    format_args!(" {mark} Unavailable   {}   check bay.lock", text(row, "id")),
                );
                if selected {
                    line.fill_selection();
                }
                return;
            }
            let (mode, barrier) = if row["version"] != 2 {
                ("Legacy", "microVM")
            } else {
                (
                    if row["mode"] == "original" {
                        "Live"
                    } else {
                        "Draft"
                    },
                    text(row, "barrier"),
                )
            };
            (
                name(row),
                row["guest_attention"]
                    .as_str()
                    .unwrap_or_else(|| text(row, "phase")),
                mode,
                barrier,
                text(row, "network"),
                inventory.label(i),
                if Filters::attention(row) {
                    AMBER
                } else {
                    PLAIN
                },
            )
        } else {
            (
                "Workspace",
                "State",
                "Mode",
                "Barrier",
                "Network",
                "Git",
                BLUE,
            )
        };
        let width = match line.left {
            74.. => ((line.left - 42) / 2).min(32),
            54.. => line.left - 37,
            39.. => line.left - 26,
            _ => line.left - 18,
        };
        let tone = if selected { SELECTED } else { tone };
        let label = shorten(label, width);
        line.span(tone, format_args!(" {mark} {label:<width$}  {phase:<13}"));
        if line.left >= 8 {
            line.span(tone, format_args!("{mode:<8}"));
        }
        if line.left >= 29 {
            line.span(tone, format_args!("{barrier:<11}"));
        }
        if line.left >= 18 {
            line.span(tone, format_args!("{network:<11}"));
        }
        if line.left >= 7 {
            line.span(tone, format_args!("{git}"));
        }
        if selected {
            line.fill_selection();
        }
    }

    fn details(
        &mut self,
        inventory: &Inventory,
        index: usize,
        mut y: usize,
        bottom: usize,
        detail: Detail,
    ) {
        let row = &inventory.items[index];
        let compact = self.compact();
        let mut id = self.at(y);
        id.span(BLUE, format_args!(" ID: {}", text(row, "id")));
        if row["unavailable"] == true {
            self.at(y + 1).span(
                AMBER,
                format_args!(" Cannot read approved settings · check bay.lock and ownership"),
            );
            return;
        }
        let native = row["version"] == 2;
        if native && !compact && !matches!(detail, Detail::Overview) {
            self.policy(row, detail, y + 1, bottom);
            return;
        }
        let live = row["mode"] == "original";
        let mode = if !native {
            "Legacy microVM"
        } else if live {
            "Live Mode"
        } else {
            "Draft Mode"
        };
        let inline = id.left >= 43;
        let review = text(row, "settings_review");
        let preference_tone = if review == "current" { PLAIN } else { AMBER };
        if inline && native {
            id.span(PLAIN, format_args!("   Entry: {}", text(row, "entry_kind")));
            id.span(preference_tone, format_args!("   Preferences: {review}"));
        } else if !native {
            id.span(PLAIN, format_args!("   Entry: {}", text(row, "entry_kind")));
        }
        y += 1;
        let narrow = self.size.0 < 88;
        let mut summary = self.at(y);
        summary.span(if live { AMBER } else { CYAN }, format_args!(" {mode}"));
        if native && narrow {
            summary.span(PLAIN, format_args!("  /  {}", text(row, "barrier")));
        }
        summary.span(PLAIN, format_args!("   Network: {}", text(row, "network")));
        if native && summary.left < 14 {
            if live {
                summary.span(AMBER, format_args!("  Host"));
            } else {
                summary.span(PLAIN, format_args!("  Copy"));
            }
        } else if native && summary.left < 35 {
            if live {
                summary.span(AMBER, format_args!("  Host edits"));
            } else {
                summary.span(PLAIN, format_args!("  Private copy"));
            }
        } else if live {
            summary.span(
                AMBER,
                format_args!(
                    "   Edits immediately change {}",
                    text(row, "binding").escape_default()
                ),
            );
        } else if native {
            summary.span(PLAIN, format_args!("   Edits stay in this private copy."));
        }
        y += 1;
        if !inline && native && y < bottom {
            let mut entry = self.at(y);
            entry.span(PLAIN, format_args!(" Entry: {}", text(row, "entry_kind")));
            entry.span(preference_tone, format_args!("   Preferences: {review}"));
            y += 1;
        }
        if y < bottom {
            self.at(y).span(
                PLAIN,
                format_args!(" Repository: {}", inventory.label(index)),
            );
            y += 1;
        }
        if let Some(at) = inventory.git_time(index).filter(|_| y < bottom) {
            let seconds = at.split(['.', 'Z']).next().unwrap_or(at);
            self.at(y).span(
                PLAIN,
                format_args!(" Git observed: {seconds}Z · local only"),
            );
            y += 1;
        }
        if !native || y >= bottom {
            return;
        }
        if let Some(all) = inventory.trials.as_deref() {
            let mut count = 0;
            let mut expired = 0;
            let id = uuid::Uuid::try_parse(super::text(row, "id")).ok();
            for trial in all.iter().filter(|v| Some(v.parent) == id) {
                count += 1;
                expired += usize::from(trial.expired);
            }
            if count > 0 {
                self.at(y).span(
                    BLUE,
                    format_args!(" Trials: {count} retained · {expired} expired · t details"),
                );
            }
        } else {
            self.at(y).span(
                AMBER,
                format_args!(" Trial status unavailable · bay trial list"),
            );
        }
    }

    fn policy(&mut self, row: &serde_json::Value, detail: Detail, y: usize, bottom: usize) {
        let review = text(row, "settings_review");
        let mut title = self.at(y);
        title.span(
            CYAN,
            format_args!(
                " {} · approved",
                match detail {
                    Detail::Entry => "Entry",
                    Detail::Saves => "Checkpoints",
                    Detail::Overview => unreachable!(),
                }
            ),
        );
        title.span(
            if review == "current" { PLAIN } else { AMBER },
            format_args!(" · Preferences: {review}"),
        );
        if y + 1 >= bottom {
            return;
        }
        if matches!(detail, Detail::Entry) {
            self.at(y + 1).span(
                PLAIN,
                format_args!(
                    " Default: {} · i settings · p next open",
                    text(row, "entry_kind")
                ),
            );
            for (offset, field) in [(2, super::Field::Preset), (3, super::Field::Tag)] {
                if y + offset >= bottom {
                    break;
                }
                let mut line = self.at(y + offset);
                let names = field.values(row);
                line.span(BLUE, format_args!(" {}s ({}):", field.label(), names.len()));
                for name in names {
                    if line.left == 0 {
                        break;
                    }
                    line.span(PLAIN, format_args!(" {}", name.as_str().unwrap_or("?")));
                }
            }
        } else {
            let enabled = |key: &str| if row[key] == true { "on" } else { "off" };
            let mut preset = self.at(y + 1);
            preset.span(
                PLAIN,
                format_args!(" Preset: {} · rolling count: ", text(row, "save_preset")),
            );
            if let Some(limit) = row["save_limit"].as_u64() {
                preset.span(PLAIN, format_args!("{limit}"));
            } else {
                preset.span(PLAIN, format_args!("all"));
            }
            if y + 2 < bottom {
                self.at(y + 2).span(
                    PLAIN,
                    format_args!(
                        " Stop: {} · Open: {} · Handoff: {}",
                        enabled("save_stop"),
                        enabled("save_open"),
                        enabled("save_handoff")
                    ),
                );
            }
            if y + 3 < bottom {
                let mut timer = self.at(y + 3);
                if row["save_interval"] == 0 {
                    timer.span(PLAIN, format_args!(" Timer: off"));
                } else {
                    timer.span(PLAIN, format_args!(" Timer: {} min", row["save_interval"]));
                }
                timer.span(BLUE, format_args!(" · p triggers · h history"));
            }
        }
    }

    fn empty(&mut self, y: usize, bottom: usize) {
        self.at(y).span(CYAN, format_args!(" Welcome to Bay"));
        if self.compact() {
            self.at(y + 1)
                .span(PLAIN, format_args!(" Enlarge to create a workspace."));
        } else {
            let mut folder = self.at(y + 2);
            folder.span(KEY, format_args!(" n from folder "));
            folder.span(PLAIN, format_args!("   Choose Draft or Live."));
            let mut empty = self.at(y + 4);
            empty.span(KEY, format_args!(" E empty Draft "));
            empty.span(PLAIN, format_args!("   Start without a folder."));
            if y + 5 < bottom {
                let mut trash = self.at(y + 5);
                trash.span(KEY, format_args!(" Z trash       "));
                trash.span(PLAIN, format_args!("   Inspect quarantine."));
            }
            if y + 6 < bottom {
                let mut import = self.at(y + 6);
                import.span(KEY, format_args!(" I import      "));
                import.span(PLAIN, format_args!("   Restore an offline Draft."));
            }
            if y + 7 < bottom {
                self.at(y + 7)
                    .span(BLUE, format_args!(" Review first. New Bays start stopped."));
            }
            if let Some(art) = Harbor::fit(self.size, self.color) {
                write!(self.frame, "{art}").unwrap();
            }
        }
    }

    fn message(&mut self, mut text: &str, start: usize, end: usize) {
        for y in start..end {
            if text.is_empty() {
                break;
            }
            let mut line = self.at(y);
            if y + 1 == end && text.chars().count() >= line.left {
                line.span(KEY, format_args!(" ! full "));
            }
            let cut = text
                .char_indices()
                .nth(line.left - 1)
                .map_or(text.len(), |(i, _)| text[..i].rfind(' ').unwrap_or(i));
            line.span(AMBER, format_args!(" {}", &text[..cut]));
            text = text[cut..].trim_start();
        }
    }

    fn keys(&mut self, y: usize, hints: &[&str], searching: bool) {
        let compact = self.compact();
        let mut line = self.at(y);
        let minimal = !searching && hints.first() == Some(&"Read only") && line.left < 41;
        let reserve = if searching {
            0
        } else if minimal {
            9
        } else {
            29
        };
        for (i, key) in hints.iter().enumerate() {
            if line.left < key.len() + 3 + reserve {
                break;
            }
            if i == 0 {
                line.span(KEY, format_args!(" {key} "));
            } else if searching || compact {
                line.span(PLAIN, format_args!("   {key}"));
            } else if let Some((cap, action)) = key.split_once(' ') {
                line.span(CYAN, format_args!("   {cap}"));
                line.span(PLAIN, format_args!(" {action}"));
            }
        }
        if !searching {
            let gap = line.left.saturating_sub(if minimal { 9 } else { 27 });
            line.span(PLAIN, format_args!("{:gap$}", ""));
            if !minimal {
                line.span(CYAN, format_args!(": actions "));
                line.span(KEY, format_args!(" ? keys "));
            }
            line.span(CYAN, format_args!("   q quit"));
        }
    }
}
