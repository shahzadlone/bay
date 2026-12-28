use bay_inspector_model::Row;
use iced::widget::{
    Column, Text, button, column, container, progress_bar, row, scrollable, space, text, text_input,
};
use iced::{Border, Center, Color, Element, Fill, Font, Right, color, font};

use crate::{DETAILS, EXAMPLES, GUIDE, Inspector, LIST, Message, PICKED, SEARCH};

const CANVAS: Color = color!(0x0b1320);
const NAV: Color = color!(0x101d2e);
const PANEL: Color = color!(0x142237);
const EDGE: Color = color!(0x2a3e55);
const INK: Color = color!(0xf0f6ff);
const MUTED: Color = color!(0xabc0d6);
const MINT: Color = color!(0x6fe9d1);
const CYAN: Color = color!(0x87d9ff);
const AMBER: Color = color!(0xffcc80);
const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};

type View<'a> = Element<'a, Message>;

impl Inspector {
    pub fn view(&self) -> View<'_> {
        let content = match self.visible.get(self.position) {
            Some(&index) if self.guide.is_some() => {
                return self.commands(&self.snapshot.rows[index]);
            }
            Some(&index) => details(&self.snapshot.rows[index]),
            None if self.missing => empty("Selection no longer available. Choose a workspace."),
            None if self.snapshot.rows.is_empty() => empty("No workspaces in this snapshot"),
            None => empty("No matches. Press Esc to clear the search."),
        };
        let captured = row![
            caption("CAPTURED"),
            copy(&self.snapshot.captured, 14).font(Font::MONOSPACE),
        ]
        .align_y(Center)
        .spacing(12)
        .padding([18, 26]);
        let main = column![
            captured,
            line(),
            scrollable(container(content).padding(26).width(Fill))
                .id(DETAILS)
                .width(Fill)
                .height(Fill),
        ]
        .width(Fill);

        container(row![self.sidebar(), main].height(Fill))
            .style(|_| container::Style::default().background(CANVAS))
            .into()
    }

    fn commands(&self, target: &Row) -> View<'_> {
        let query = self.guide.as_deref().unwrap_or_default();
        let needle = query.to_ascii_lowercase();
        let mut cards = column![].spacing(12).width(Fill);
        let mut count = 0;
        for &(title, template, description) in bay_inspector_model::COMMANDS {
            let command = template.replace("{id}", &target.id);
            if !needle.split_whitespace().all(|word| {
                [title, &command, description]
                    .iter()
                    .any(|part| super::contains(part, word))
            }) {
                continue;
            }
            count += 1;
            cards = cards.push(panel(
                title,
                column![
                    text(command)
                        .size(15)
                        .font(Font::MONOSPACE)
                        .color(MINT)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    copy(description, 14).color(MUTED),
                ],
            ));
        }
        let summary = if count == 0 {
            "No matching commands".to_owned()
        } else {
            format!(
                "{count} of {} commands",
                bay_inspector_model::COMMANDS.len()
            )
        };
        let header = row![
            copy("Host command reference", 21).font(BOLD).width(Fill),
            button("Back   Esc").on_press(Message::Escape),
        ]
        .align_y(Center);
        let body = column![
            header,
            text(format!("{}  ·  {}", target.name, target.id))
                .font(Font::MONOSPACE)
                .size(14)
                .color(CYAN)
                .wrapping(text::Wrapping::WordOrGlyph),
            text(format!(
                "{}  ·  Examples only. Verify the registry before use.",
                self.status.label()
            ))
            .size(14)
            .color(AMBER),
            text_input("Filter commands", query)
                .id(GUIDE)
                .on_input(Message::SearchCommands)
                .padding(10),
            text(summary).size(13).color(MUTED),
            scrollable(cards.padding([0, 12]))
                .id(EXAMPLES)
                .width(Fill)
                .height(Fill),
        ]
        .padding(20)
        .spacing(10);
        container(body)
            .width(Fill)
            .height(Fill)
            .style(|_| container::Style::default().background(CANVAS))
            .into()
    }

    fn sidebar(&self) -> View<'_> {
        let mark = container(text("B").size(24).font(BOLD).color(CANVAS))
            .center(40)
            .style(|_| {
                container::Style::default()
                    .background(MINT)
                    .border(Border::default().rounded(11))
            });
        let brand = row![
            mark,
            column![
                text("Bay Inspector").size(21).font(BOLD).color(INK),
                caption(self.status.label()).color(
                    if matches!(
                        self.status,
                        bay_inspector_model::Status::Frozen | bay_inspector_model::Status::Watching
                    ) {
                        MINT
                    } else {
                        AMBER
                    }
                ),
            ]
            .spacing(3),
        ]
        .spacing(12)
        .align_y(Center);
        let search = text_input("Name, UUID or ! for attention", &self.query)
            .id(SEARCH)
            .on_input(Message::Filter)
            .size(15)
            .padding(11)
            .style(|_, status| {
                let border = match status {
                    text_input::Status::Focused { .. } => MINT,
                    text_input::Status::Hovered => MUTED,
                    _ => EDGE,
                };
                text_input::Style {
                    background: CANVAS.into(),
                    border: outline(border),
                    icon: MUTED,
                    placeholder: MUTED,
                    value: INK,
                    selection: color!(0x256178),
                }
            });
        let count = if self.visible.len() == self.snapshot.rows.len() {
            self.visible.len().to_string()
        } else {
            format!("{} of {}", self.visible.len(), self.snapshot.rows.len())
        };
        let summary = row![
            caption("WORKSPACES"),
            text(count).size(13).color(CYAN).width(Fill).align_x(Right),
        ]
        .align_y(Center);
        let header = column![brand, search, summary].padding(18).spacing(20);
        let entries = self.visible.iter().enumerate().map(|(position, &index)| {
            entry(
                &self.snapshot.rows[index],
                position == self.position,
                self.duplicate_names[index],
            )
        });
        let list = scrollable(column(entries).padding([0, 12]).spacing(5).width(Fill))
            .id(LIST)
            .width(Fill)
            .height(Fill);
        let shortcuts = row![
            caption("Ctrl+F").color(CYAN),
            caption("Find"),
            space().width(Fill),
            caption("Esc").color(CYAN),
            caption("Clear"),
        ]
        .spacing(7)
        .padding(18);
        container(column![header, list, line(), shortcuts])
            .width(286)
            .height(Fill)
            .style(|_| container::Style::default().background(NAV))
            .into()
    }
}

fn entry(workspace: &Row, selected: bool, duplicate: bool) -> View<'_> {
    let mut name = row![copy(&workspace.name, 16).font(BOLD).width(Fill)].spacing(8);
    if workspace.attention {
        name = name.push(text("!").font(BOLD).color(AMBER));
    }
    let mut summary = row![
        copy(&workspace.mode, 13).color(if workspace.mode == "Live" {
            AMBER
        } else {
            MUTED
        }),
        copy(&workspace.phase, 13)
            .width(Fill)
            .color(if selected { MINT } else { MUTED }),
    ]
    .align_y(Center)
    .spacing(8);
    if !duplicate {
        let short_id = workspace.id.split('-').next().unwrap_or_default();
        summary = summary.push(text(short_id).font(Font::MONOSPACE).size(12).color(MUTED));
    }
    let mut body = column![name, summary].spacing(6);
    if duplicate {
        // Keep the UUID groups whole in the fixed-width sidebar.
        let (first, last) = workspace.id.split_at(19);
        let part = |s| copy(s, 12).font(Font::MONOSPACE).color(CYAN);
        body = body.push(column![part(first), part(last)]);
    }
    let item = button(body)
        .padding([12, 14])
        .width(Fill)
        .on_press_with(|| Message::Pick(workspace.id.clone()))
        .style(move |_, status| {
            let (background, border) = if selected {
                (color!(0x113b43), MINT)
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                (color!(0x1e3248), EDGE)
            } else {
                (Color::TRANSPARENT, Color::TRANSPARENT)
            };
            button::Style {
                background: Some(background.into()),
                border: outline(border),
                text_color: INK,
                ..button::Style::default()
            }
        });
    if selected {
        container(item).id(PICKED).into()
    } else {
        item.into()
    }
}

fn details(workspace: &Row) -> View<'_> {
    let title = column![
        copy(&workspace.name, 30).font(BOLD),
        row![
            caption("UUID"),
            copy(&workspace.id, 14).font(Font::MONOSPACE).color(MUTED),
        ]
        .align_y(Center)
        .spacing(10),
    ]
    .spacing(6);
    let attention = if workspace.attention {
        copy("Needs attention", 15).font(BOLD).color(AMBER)
    } else {
        copy("None flagged", 15)
    };
    let overview = column![
        field("Phase", copy(&workspace.phase, 15).font(BOLD).color(MINT)),
        field("Mode", copy(&workspace.mode, 15)),
        field("Barrier", copy(&workspace.barrier, 15)),
        field("Settings", copy(&workspace.settings, 15)),
        field("Attention", attention),
        field("Git", copy(&workspace.git, 15)),
    ];

    let mut memory = column![copy(&workspace.memory, 15)].width(Fill).spacing(7);
    if let Some(percent) = workspace.memory_percent {
        let usage = progress_bar(0.0..=100.0, f32::from(percent))
            .girth(7)
            .style(|_| progress_bar::Style {
                background: EDGE.into(),
                bar: MINT.into(),
                border: Border::default().rounded(4),
            });
        memory = memory.push(usage).push(
            text(format!("{percent}% of host memory"))
                .size(13)
                .color(MUTED),
        );
    }
    let resources = column![
        field("Memory", memory),
        field("Processes", copy(&workspace.processes, 15)),
    ];
    let mut history = column![copy(&workspace.history, 15)];
    if !workspace.recent.is_empty() {
        history = history.push(line()).push(caption("NEWEST FIRST"));
        for checkpoint in &workspace.recent {
            let dot = container(space().width(7).height(7)).style(|_| {
                container::Style::default()
                    .background(CYAN)
                    .border(Border::default().rounded(4))
            });
            history =
                history.push(row![container(dot).center_y(18), copy(checkpoint, 14)].spacing(12));
        }
    }
    column![
        title,
        button("Commands   Ctrl+K").on_press(Message::Commands),
        panel("WORKSPACE", overview),
        panel("RESOURCES", resources),
        panel("CHECKPOINT HISTORY", history),
    ]
    .spacing(16)
    .into()
}

fn panel<'a>(title: &'static str, body: Column<'a, Message>) -> View<'a> {
    container(column![caption(title).color(CYAN), body.spacing(9)].spacing(14))
        .width(Fill)
        .padding([16, 20])
        .style(|_| {
            container::Style::default()
                .background(PANEL)
                .border(outline(EDGE))
        })
        .into()
}

fn field<'a>(name: &'static str, value: impl Into<View<'a>>) -> View<'a> {
    row![text(name).width(100).size(15).color(MUTED)]
        .push(value)
        .spacing(8)
        .width(Fill)
        .into()
}

fn empty(message: &'static str) -> View<'static> {
    container(copy(message, 18).color(MUTED)).padding(18).into()
}

fn copy(value: &str, size: u32) -> Text<'_> {
    text(value)
        .size(size)
        .color(INK)
        .wrapping(text::Wrapping::WordOrGlyph)
}

fn caption(value: &str) -> Text<'_> {
    text(value).font(BOLD).size(12).color(MUTED)
}

fn line() -> View<'static> {
    container(space().width(Fill).height(1))
        .style(|_| container::Style::default().background(EDGE))
        .into()
}

fn outline(color: Color) -> Border {
    Border::default().width(1).rounded(9).color(color)
}
