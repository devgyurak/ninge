// SPDX-License-Identifier: Apache-2.0
//! How the start screen looks: the logo, the settings in panels, the button, and at the bottom a line
//! about the row one is on.
//!
//! Everything above the bottom lines is drawn on a page as high as it needs, and the part with the row
//! one is on is shown, so the screen works in a small terminal too.

use super::edit::Line as Typed;
use super::{Field, Found, Message, StartScreen, controls, logo};
use crate::audio::volume::Volume;
use crate::controls::Controls;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph, Widget, Wrap};
use std::path::Path;

/// Marks what one is on and what is set: a brighter white than the text of most dark themes.
const ACCENT: Color = Color::Rgb(0xFF, 0xFF, 0xFF);
/// The widest the panels get.
const MAX_WIDTH: u16 = 108;
/// The narrowest page with two columns of panels.
const TWO_COLUMNS: u16 = 88;
/// The lines at the bottom: two about the row one is on, one of keys. A long message takes more.
const FOOTER: u16 = 3;
/// The cells of a row before its value: a mark, and the label.
const LABEL: u16 = 18;
/// The blocks of the volume's bar: one for each step.
const BAR: usize = 100 / Volume::STEP as usize;
/// The free lines the logo asks for above and below: the height of its `n` (`docs/logo/README.md`).
/// It gets as many as the panels leave, and one at least.
const CLEAR: u16 = 5;

/// The free columns at its two sides together, a line being as high as two columns are wide.
const SIDES: u16 = 4 * CLEAR;

/// Panels under one title.
struct Panel {
    title: &'static str,
    fields: Vec<Field>,
}

impl Panel {
    /// The lines it takes, borders included. One without rows has a line that says so.
    fn height(&self) -> u16 {
        lines(self.fields.len().max(1)) + 2
    }
}

/// A count of lines as a coordinate.
pub(super) fn lines(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}

/// The logo's sizes, the largest first, and last the name in plain letters.
const LOGOS: [&[&str]; 4] = [&logo::LARGE, &logo::FULL, &logo::SMALL, &["ninge"]];

/// The largest logo for a screen `width` columns wide and the lines of a page the `form` leaves of
/// `above`. A page that is scrolled anyway has the small one at its top, if that leaves room for a
/// panel.
fn logo_for(width: u16, above: u16, form: u16) -> &'static [&'static str] {
    let small = lines(logo::SMALL.len()) + 2;
    let spare = match above.saturating_sub(form) {
        0 if above >= 2 * small => small,
        spare => spare,
    };
    let fits =
        |logo: &&&[&str]| width >= text_width(logo) + SIDES && spare >= lines(logo.len()) + 2;
    LOGOS.iter().find(fits).unwrap_or(&LOGOS[3])
}

/// A line of the logo as it is printed: what the block characters lack is a lower block in reverse video.
pub(super) fn logo_line(line: &'static str) -> Line<'static> {
    let spans = line.chars().map(|shape| match logo::reversed(shape) {
        Some(block) => Span::raw(block.to_string()).reversed(),
        None => Span::raw(shape.to_string()),
    });
    spans.collect()
}

/// The columns of the widest line.
fn text_width(text: &[impl AsRef<str>]) -> u16 {
    let widest = text.iter().map(|line| Line::raw(line.as_ref()).width());
    lines(widest.max().unwrap_or(0))
}

/// The panels in columns from the left.
fn columns(screen: &StartScreen, two: bool) -> Vec<Vec<Panel>> {
    let panel = |title, fields: &[Field]| Panel {
        title,
        fields: fields.to_vec(),
    };
    let recent: Vec<Field> = (0..screen.recent.len()).map(Field::Recent).collect();
    let left = vec![
        panel(
            "Program",
            &[Field::Rom, Field::Save, Field::SaveType, Field::Record],
        ),
        panel("Recent", &recent),
    ];
    let right = vec![
        panel("Sound", &[Field::Volume]),
        panel(
            "Network",
            &[Field::Network, Field::Dns, Field::NetworkSettings],
        ),
        panel("Run", &[Field::FocusPause, Field::Threads, Field::Controls]),
    ];
    if two {
        vec![left, right]
    } else {
        vec![left.into_iter().chain(right).collect()]
    }
}

/// Draws `screen`.
pub fn draw(screen: &StartScreen, frame: &mut Frame) {
    let area = frame.area();
    let width = area.width.saturating_sub(2).min(MAX_WIDTH);
    let message = match &screen.page {
        Some(page) => page.message(),
        None => screen.message.as_ref(),
    };
    let footer = footer_height(message, width).min((area.height / 2).max(FOOTER));
    let above = area.height.saturating_sub(footer);
    if width < LABEL + 4 || above == 0 {
        frame.render_widget(Paragraph::new("terminal too small"), area);
        return;
    }
    let left = (area.width - width) / 2;
    let below = Rect::new(area.x + left, area.y + above, width, area.height - above);
    if let Some(open) = &screen.page {
        let size = Rect::new(0, 0, controls::WIDTH.min(width), controls::HEIGHT);
        let mut page = Buffer::empty(size);
        let focused = controls::draw(screen, open, size, &mut page);
        show(&page, focused, above, frame);
        draw_footer(message, open.hint(), open.keys(), below, frame.buffer_mut());
        return;
    }
    let mut columns = columns(screen, width >= TWO_COLUMNS);
    let height = |column: &Vec<Panel>| column.iter().map(Panel::height).sum::<u16>();
    let panels = columns.iter().map(height).max().unwrap_or(0);
    // The panels, a free line and the button.
    let form = panels + 2;
    let spare = above.saturating_sub(form);
    let logo = logo_for(area.width, above, form);
    let clear = (spare.saturating_sub(lines(logo.len())) / 2).clamp(1, CLEAR);
    let page_height = clear + lines(logo.len()) + clear + form;

    let mut page = Buffer::empty(Rect::new(0, 0, width, page_height));
    let logo_width = text_width(logo).min(width);
    Paragraph::new(logo.iter().map(|line| logo_line(line)).collect::<Vec<_>>()).render(
        Rect::new(
            (width - logo_width) / 2,
            clear,
            logo_width,
            lines(logo.len()),
        ),
        &mut page,
    );

    let top = clear + lines(logo.len()) + clear;
    let gap = 2;
    let count = lines(columns.len());
    let column_width = (width - gap * (count - 1)) / count;
    let mut focused = page_height - 1;
    for (index, column) in columns.iter_mut().enumerate() {
        let x = lines(index) * (column_width + gap);
        let mut y = top;
        let last = column.len() - 1;
        for (place, panel) in column.iter().enumerate() {
            // The last panel of a column ends where the longest column does.
            let height = if place == last {
                top + panels - y
            } else {
                panel.height()
            };
            let on = draw_panel(
                screen,
                panel,
                Rect::new(x, y, column_width, height),
                &mut page,
            );
            focused = on.unwrap_or(focused);
            y += height;
        }
    }
    draw_button(screen, Rect::new(0, page_height - 1, width, 1), &mut page);

    show(&page, focused, above, frame);
    let keys: &[(&str, &str)] = if screen.typing.is_some() {
        &[("Enter", "accept"), ("Esc", "cancel"), ("Ctrl-U", "empty")]
    } else {
        &[
            ("↑↓", "move"),
            ("←→", "change"),
            ("Enter", "choose"),
            ("Backspace", "reset"),
            ("q", "quit"),
        ]
    };
    draw_footer(message, hint(screen.focus), keys, below, frame.buffer_mut());
}

/// Puts `page` in the first `above` lines: centred when it all fits, else scrolled so that its line
/// `focused` is in the middle.
fn show(page: &Buffer, focused: u16, above: u16, frame: &mut Frame) {
    let area = frame.area();
    let (width, height) = (page.area.width, page.area.height);
    let hidden = height.saturating_sub(above);
    let scroll = focused.saturating_sub(above / 2).min(hidden);
    let left = (area.width - width) / 2;
    let down = above.saturating_sub(height) / 2;
    for y in 0..above.min(height) {
        for x in 0..width {
            frame.buffer_mut()[(area.x + left + x, area.y + down + y)] =
                page[(x, y + scroll)].clone();
        }
    }
}

/// Draws a panel, and says on which line the row one is on is, if it is in this one.
fn draw_panel(screen: &StartScreen, panel: &Panel, area: Rect, page: &mut Buffer) -> Option<u16> {
    let focused = panel.fields.iter().position(|field| *field == screen.focus);
    let border = match focused {
        Some(_) => Style::new().fg(ACCENT),
        None => Style::new().add_modifier(Modifier::DIM),
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(Span::styled(
            format!(" {} ", panel.title),
            Style::new().add_modifier(Modifier::BOLD),
        ));
    let inside = block.inner(area);
    block.render(area, page);
    let row = |index: usize| Rect::new(inside.x, inside.y + lines(index), inside.width, 1);
    if panel.fields.is_empty() {
        Line::styled("  programs you start show up here", dim()).render(row(0), page);
    }
    for (index, field) in panel.fields.iter().enumerate() {
        row_line(screen, *field, inside.width).render(row(index), page);
    }
    focused.map(|index| row(index).y)
}

pub(super) fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

pub(super) fn accent() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

/// One row: a mark when one is on it, its label and its value.
fn row_line(screen: &StartScreen, field: Field, width: u16) -> Line<'static> {
    let on = screen.focus == field;
    let mark = Span::styled(if on { "› " } else { "  " }, accent());
    if let Field::Recent(index) = field {
        let spans = recent_spans(screen, index, usize::from(width.saturating_sub(3)), on);
        return Line::from_iter(std::iter::once(mark).chain(spans));
    }
    let label = usize::from(LABEL - 2);
    let style = if on { accent() } else { Style::new() };
    let label = Span::styled(format!("{:<label$}", label_of(field)), style);
    let room = usize::from(width.saturating_sub(LABEL + 1));
    let value = match &screen.typing {
        Some(typed) if on => typed_spans(typed, room),
        _ => value_spans(screen, field, room),
    };
    Line::from_iter([mark, label].into_iter().chain(value))
}

fn label_of(field: Field) -> &'static str {
    match field {
        Field::Rom => "ROM",
        Field::Save => "Save file",
        Field::SaveType => "Save chip",
        Field::Record => "Record input",
        Field::Volume => "Volume",
        Field::Network => "Internet",
        Field::Dns => "DNS server",
        Field::NetworkSettings => "Settings file",
        Field::FocusPause => "Pause unfocused",
        Field::Threads => "3D threads",
        Field::Controls => "Controls",
        Field::Recent(_) | Field::Start => "",
    }
}

/// The value of a row in at most about `room` columns.
fn value_spans(screen: &StartScreen, field: Field, room: usize) -> Vec<Span<'static>> {
    let options = screen.options();
    let path = |path: &Path| short_path(screen, path);
    // What nothing is chosen for is said dimly.
    let or = |chosen: Option<String>, none: &'static str| match chosen {
        Some(text) => vec![Span::raw(fit_end(&text, room))],
        None => vec![Span::styled(none, dim())],
    };
    let mut spans = match field {
        Field::Rom => match &options.rom {
            Some(rom) => with_note(path(rom), rom_note(screen.rom_found), room),
            None => vec![Span::styled("drop a file on this window", dim())],
        },
        Field::Save => match (&options.save, screen.save_path()) {
            (Some(save), _) => with_note(path(save), save_note(screen.save_found), room),
            (None, Some(beside)) => {
                let name = beside.file_name().unwrap_or_default().to_string_lossy();
                with_note(name.into_owned(), save_note(screen.save_found), room)
            }
            (None, None) => vec![Span::styled("beside the ROM", dim())],
        },
        Field::SaveType => choice(options.save_type.map(|kind| kind.name().to_string())),
        Field::Record => or(options.record.as_deref().map(path), "off"),
        Field::Volume if options.no_audio => vec![Span::styled("off, by --no-audio", dim())],
        Field::Volume => volume_bar(options.volume.unwrap_or_default()),
        Field::Network => toggle(options.network),
        Field::Dns => or(options.dns.map(|dns| dns.to_string()), "the system's"),
        Field::NetworkSettings => or(options.network_settings.as_deref().map(path), "your own"),
        Field::FocusPause => toggle(options.focus_pause),
        Field::Threads => threads(options.threads_3d, screen.recommended),
        Field::Controls if screen.controls == Controls::default() => {
            vec![Span::styled("default keys and buttons", dim())]
        }
        Field::Controls => vec![Span::raw("your own keys and buttons")],
        Field::Recent(_) | Field::Start => Vec::new(),
    };
    // They count only with the network on.
    if matches!(field, Field::Dns | Field::NetworkSettings) && !options.network {
        spans = spans.into_iter().map(|span| span.style(dim())).collect();
    }
    spans
}

/// What to say of a ROM's file.
fn rom_note(found: Found) -> (String, Style) {
    match found {
        Found::File(size) => (size_text(size), dim()),
        Found::Nothing | Found::Folder => ("not there".to_string(), Style::new().fg(Color::Red)),
    }
}

/// What to say of a save's file.
fn save_note(found: Found) -> (String, Style) {
    match found {
        Found::File(size) => (size_text(size), dim()),
        Found::Nothing => ("new".to_string(), dim()),
        Found::Folder => ("a folder".to_string(), Style::new().fg(Color::Red)),
    }
}

fn size_text(size: u64) -> String {
    const KIB: u64 = 1024;
    match size {
        0..KIB => format!("{size} B"),
        _ if size < KIB * KIB => format!("{} KiB", size / KIB),
        _ => format!("{} MiB", size / KIB / KIB),
    }
}

/// `text`, shortened for a note to fit behind it.
fn with_note(text: String, (note, style): (String, Style), room: usize) -> Vec<Span<'static>> {
    let left = room.saturating_sub(note.len() + 2);
    vec![
        Span::raw(fit_end(&text, left)),
        Span::styled(format!("  {note}"), style),
    ]
}

fn toggle(on: bool) -> Vec<Span<'static>> {
    match on {
        true => vec![Span::styled("● ", accent()), Span::raw("on")],
        false => vec![Span::styled("○ off", dim())],
    }
}

/// The count of 3D threads, `chosen` or else the recommended one, which is said beside it.
fn threads(chosen: Option<usize>, recommended: Option<usize>) -> Vec<Span<'static>> {
    let (value, note) = match (chosen, recommended) {
        (Some(chosen), Some(count)) => (chosen.to_string(), format!("  {count} recommended")),
        (Some(chosen), None) => (chosen.to_string(), String::new()),
        (None, Some(count)) => (count.to_string(), "  recommended".to_string()),
        (None, None) => ("measuring".to_string(), String::new()),
    };
    let mut spans = choice(Some(value));
    spans.push(Span::styled(note, dim()));
    spans
}

/// A value one goes through with left and right; none is ninge's own choice.
fn choice(chosen: Option<String>) -> Vec<Span<'static>> {
    let value = chosen.unwrap_or_else(|| "auto".to_string());
    vec![
        Span::styled("‹ ", dim()),
        Span::raw(value),
        Span::styled(" ›", dim()),
    ]
}

fn volume_bar(volume: Volume) -> Vec<Span<'static>> {
    let full = usize::from(volume.percent()) * BAR / 100;
    vec![
        Span::styled("━".repeat(full), accent()),
        Span::styled("─".repeat(BAR - full), dim()),
        Span::raw(format!(" {volume}")),
    ]
}

/// A program that ran before: its name, and dimly its folder.
fn recent_spans(screen: &StartScreen, index: usize, room: usize, on: bool) -> Vec<Span<'static>> {
    let Some(recent) = screen.recent.get(index) else {
        return Vec::new();
    };
    let name = recent.rom.file_name().unwrap_or_default().to_string_lossy();
    let name = fit_end(&name, room);
    let left = room.saturating_sub(Line::raw(name.as_str()).width() + 2);
    let folder = recent
        .rom
        .parent()
        .map(|folder| short_path(screen, folder))
        .unwrap_or_default();
    let style = if on { accent() } else { Style::new() };
    let mut spans = vec![Span::styled(name, style)];
    // A few letters of a folder tell nothing.
    if left >= 8 {
        spans.push(Span::styled(format!("  {}", fit_end(&folder, left)), dim()));
    }
    spans
}

/// `path` with `~` for the user's folder.
fn short_path(screen: &StartScreen, path: &Path) -> String {
    let below = screen
        .home
        .as_deref()
        .and_then(|home| path.strip_prefix(home).ok());
    match below {
        Some(below) if below.as_os_str().is_empty() => "~".to_string(),
        Some(below) => format!("~/{}", below.display()),
        None => path.display().to_string(),
    }
}

/// `text` in at most `room` columns. What is cut is the beginning: a path is known by its end.
fn fit_end(text: &str, room: usize) -> String {
    if Line::raw(text).width() <= room {
        return text.to_string();
    }
    let kept = fitting(text.chars().rev(), room.saturating_sub(1));
    let end: String = kept.chars().rev().collect();
    if room == 0 { end } else { format!("…{end}") }
}

/// The first of `chars` that fit in `room` columns.
fn fitting(chars: impl Iterator<Item = char>, room: usize) -> String {
    let mut left = room;
    chars
        .take_while(|c| {
            let width = Span::raw(c.to_string()).width();
            let fits = width <= left;
            left = left.saturating_sub(width);
            fits
        })
        .collect()
}

/// The text being typed around its cursor.
fn typed_spans(typed: &Typed, room: usize) -> Vec<Span<'static>> {
    let (before, after) = typed.parts();
    let mut after = after.chars();
    let under = after.next().unwrap_or(' ').to_string();
    let rest = fitting(after, room / 3);
    let taken = Line::raw(under.as_str()).width() + Line::raw(rest.as_str()).width();
    vec![
        Span::raw(fit_end(&before, room.saturating_sub(taken))),
        Span::styled(under, Style::new().add_modifier(Modifier::REVERSED)),
        Span::raw(rest),
    ]
}

fn draw_button(screen: &StartScreen, area: Rect, page: &mut Buffer) {
    let style = if screen.focus == Field::Start {
        Style::new()
            .bg(ACCENT)
            .fg(Color::Black)
            .add_modifier(Modifier::BOLD)
    } else if screen.options().rom.is_some() {
        accent()
    } else {
        dim()
    };
    Line::styled("   ▶ Start   ", style)
        .alignment(Alignment::Center)
        .render(area, page);
}

/// The lines the footer needs: its end is where a message says why something was refused.
fn footer_height(message: Option<&Message>, width: u16) -> u16 {
    let text = match message {
        Some(Message::Error(text) | Message::Note(text)) => text,
        None => return FOOTER,
    };
    // One more than when the lines were full, for the words that move to the next.
    let filled = lines(Line::raw(text.as_str()).width()) / width.max(1) + 1;
    filled.saturating_add(2).max(FOOTER)
}

/// Draws the lines at the bottom: `message`, or else `hint`, and the `keys` with what they do.
fn draw_footer(
    message: Option<&Message>,
    hint: &str,
    keys: &[(&str, &str)],
    area: Rect,
    buffer: &mut Buffer,
) {
    let (text, style) = match message {
        Some(Message::Error(why)) => (why.clone(), Style::new().fg(Color::Red)),
        Some(Message::Note(what)) => (what.clone(), accent()),
        None => (hint.to_string(), dim()),
    };
    let above_keys = area.height.saturating_sub(1).max(1);
    let about = Rect::new(area.x, area.y, area.width, above_keys.min(area.height));
    Paragraph::new(text)
        .style(style)
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true })
        .render(about, buffer);
    if area.height < FOOTER {
        return;
    }
    let spans = keys.iter().flat_map(|(key, what)| {
        [
            Span::styled(format!(" {key} "), accent()),
            Span::styled(format!("{what} "), dim()),
        ]
    });
    Line::from_iter(spans).alignment(Alignment::Center).render(
        Rect::new(area.x, area.y + above_keys, area.width, 1),
        buffer,
    );
}

/// What the row one is on is for.
fn hint(field: Field) -> &'static str {
    match field {
        Field::Rom => "Drop a ROM on this window, or press Enter to type its path.",
        Field::Save => {
            "Where the program saves. Drop a .sav file, or press Enter to type a path; Backspace goes back to the file beside the ROM."
        }
        Field::SaveType => {
            "The save chip of the cartridge. Leave it on auto unless a program cannot save."
        }
        Field::Record => "Writes every input to a new file, to play the run again later.",
        Field::Recent(_) => {
            "Enter starts it again, with its last save unless you chose one. Backspace takes it off the list."
        }
        Field::Volume => "Left and right change it. While a program runs, - and = do.",
        Field::Network => {
            "Lets the program reach the Internet and your home network through the access point \"ninge\"."
        }
        Field::Dns => {
            "Who answers the program's name queries. Press Enter to type an IPv4 address."
        }
        Field::NetworkSettings => {
            "The file with the console's network settings, one for all programs unless you name another."
        }
        Field::FocusPause => {
            "Pauses the program, sound included, while another window has the focus."
        }
        Field::Threads => {
            "How many threads draw 3D. Backspace goes back to the count that is timed as best on this computer."
        }
        Field::Controls => {
            "Press Enter to choose the keys and gamepad buttons. Backspace goes back to the default ones."
        }
        Field::Start => {
            "Enter starts the program. While it runs, Esc twice comes back here and Ctrl-Q leaves ninge."
        }
    }
}
