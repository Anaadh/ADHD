//! The notes pane at the right of the terminal, `notes.h`: a markdown editor that saves by itself,
//! and a rendered view with task boxes to tick. `notes.rs` keeps the files.

use rune::{
    Color, Cursor, Drag, El, Family, Key, KeyEvent, Link, Phase, ScrollSpec, Span, TextDecoration,
    TextEdit, TextStyle, Tx, col, el, rich, row, text, text_input,
};

use crate::fx::rgb;
use crate::notes::Pads;
use crate::screen::color;
use crate::view::label;
use crate::{FOOT, HEAD, MONO, State};

const PINK: u32 = 0xff5bad;
const AQUA: u32 = 0x52f6ec;
const TEXT: u32 = 0xece5ff;
const DIM: u32 = 0x8f82ad;
const LINE: u32 = 0x37254f;
const CODE: u32 = 0xffc47e;
const LINK: u32 = 0x7fb4ff;

/// Seconds between the last change and saving it.
const PAUSE: f64 = 0.4;

/// What the line under the header asks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Create,
    Rename,
    Delete,
}

#[derive(Default)]
pub struct Pad {
    pub open: bool,
    /// Rendered instead of edited.
    pub reading: bool,
    /// Its width in points, once the user has changed it.
    width: Option<f32>,
    pads: Option<Pads>,
    name: String,
    edit: TextEdit,
    /// The text in the file.
    saved: String,
    /// When the text changed, until it is saved.
    changed: Option<f64>,
    seen: usize,
    failed: bool,
    list: bool,
    ask: Option<Ask>,
    field: TextEdit,
}

impl Pad {
    /// An open pad without files, for snapshots.
    pub fn sample(text: &str, reading: bool) -> Pad {
        Pad {
            open: true,
            reading,
            name: "Ideas".into(),
            edit: TextEdit::new(text),
            saved: text.into(),
            ..Pad::default()
        }
    }

    /// The files, once a window needs them.
    pub fn pads(&mut self) -> Option<&Pads> {
        if self.pads.is_none() {
            self.pads = Pads::open();
        }
        self.pads.as_ref()
    }

    /// Writes unsaved text.
    pub fn save(&mut self) {
        if self.changed.take().is_none() && self.edit.text == self.saved {
            return;
        }
        if let Some(pads) = &self.pads
            && !self.name.is_empty()
        {
            self.failed = pads.save(&self.name, &self.edit.text).is_err();
            if !self.failed {
                self.saved.clone_from(&self.edit.text);
            }
        }
    }

    /// Shows the open pad as its file is now. Text that could not be saved is kept.
    pub fn reload(&mut self) {
        if !self.open || self.failed {
            return;
        }
        let Some(pads) = self.pads() else { return };
        let name = pads.current();
        let Ok(text) = pads.load(&name) else {
            self.failed = true;
            return;
        };
        if name != self.name {
            self.edit = TextEdit::new(text.clone());
            self.edit.set_selection(text.len(), text.len());
        } else if text != self.edit.text {
            let at = floor(&text, self.edit.focus);
            self.edit.replace_text(text.clone());
            self.edit.set_selection(at, at);
        }
        (self.name, self.saved, self.changed) = (name, text, None);
    }

    /// Saves a while after the last change. Returns whether the status line changes.
    pub fn tick(&mut self, t: f64, tx: &mut Tx) -> bool {
        if !self.open {
            return false;
        }
        match self.changed {
            Some(at) if t >= at + PAUSE => {
                self.save();
                true
            }
            _ if self.failed => false,
            before => {
                let dirty = self.edit.text != self.saved;
                if !dirty {
                    self.changed = None;
                    return before.is_some();
                }
                // Each change starts the wait again.
                if before.is_none() || self.seen != self.edit.focus {
                    self.changed = Some(t);
                    self.seen = self.edit.focus;
                    tx.wake_after(std::time::Duration::from_secs_f64(PAUSE + 0.02));
                }
                before.is_none()
            }
        }
    }

    fn choose(&mut self, name: &str) {
        self.save();
        if let Some(pads) = self.pads() {
            pads.select(name);
        }
        self.list = false;
        self.reload();
    }
}

/// The nearest character boundary at or before `at`.
fn floor(text: &str, at: usize) -> usize {
    (0..=at.min(text.len()))
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0)
}

impl State {
    /// The width the pane takes from the terminal, in points.
    pub fn pad_width(&self) -> f32 {
        if !self.pad.open {
            return 0.0;
        }
        let w = self.area.0;
        let most = (w - 260.0).max(w * 0.4);
        self.pad
            .width
            .unwrap_or(w * 0.38)
            .clamp(220.0f32.min(most), most)
            .round()
    }

    pub fn toggle_pad(&mut self, tx: &mut Tx) {
        self.pad.save();
        self.pad.open = !self.pad.open;
        if self.pad.open {
            self.pad.failed = false;
            self.pad.reload();
            if !self.pad.reading {
                tx.focus_when_shown("note-text", false);
            }
        } else {
            tx.blur();
        }
        self.arrange();
    }

    fn mode_pad(&mut self, reading: bool, tx: &mut Tx) {
        self.pad.reading = reading;
        if reading {
            tx.blur();
        } else {
            tx.focus_when_shown("note-text", false);
        }
    }

    fn ask_pad(&mut self, ask: Ask, tx: &mut Tx) {
        self.pad.list = false;
        self.pad.ask = Some(ask);
        let name = if ask == Ask::Rename {
            self.pad.name.clone()
        } else {
            String::new()
        };
        self.pad.field = TextEdit::new(name.clone());
        self.pad.field.set_selection(0, name.len());
        if ask != Ask::Delete {
            tx.focus_when_shown("note-name", false);
        }
    }

    /// Does what was asked, with the name from the field.
    fn answer_pad(&mut self, tx: &mut Tx) {
        let Some(ask) = self.pad.ask else { return };
        self.pad.save();
        let (name, to) = (self.pad.name.clone(), self.pad.field.text.clone());
        let Some(pads) = self.pad.pads() else { return };
        let done = match ask {
            Ask::Create => pads.create(&to),
            Ask::Rename => pads.rename(&name, &to),
            Ask::Delete => pads.remove(&name),
        };
        match done {
            Ok(()) => {
                self.pad.ask = None;
                // The renamed or deleted pad is not written again under its old name.
                self.pad.name.clear();
                self.pad.reload();
                if !self.pad.reading {
                    tx.focus_when_shown("note-text", false);
                }
            }
            Err(why) => self.say(&why, 3.0, tx),
        }
    }

    /// Keys while the editor has focus, before it sees them.
    fn pad_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.shortcut(e, tx) {
            return true;
        }
        if self.pad.ask.is_some() {
            if e.key == Key::Escape {
                self.pad.ask = None;
                return true;
            }
            return false;
        }
        let edit = &mut self.pad.edit;
        match &e.key {
            Key::Command(c) if !e.mods.shift && !e.mods.alt => match c {
                'e' => {
                    let reading = !self.pad.reading;
                    self.mode_pad(reading, tx);
                }
                'b' => wrap(edit, "**"),
                'i' => wrap(edit, "*"),
                'l' => tick_line(edit),
                's' => self.pad.save(),
                _ => return false,
            },
            Key::Enter if !e.mods.shift && !e.mods.ctrl && edit.anchor == edit.focus => {
                return continue_list(edit);
            }
            Key::Tab if !e.mods.ctrl && !e.mods.alt => indent(edit, e.mods.shift),
            _ => return false,
        }
        true
    }
}

/// Replaces bytes `from..to` as one step of the undo history, and selects `select` after it.
fn replace(edit: &mut TextEdit, from: usize, to: usize, with: &str, select: (usize, usize)) {
    edit.undo_group(|edit| {
        edit.set_selection(from, to);
        edit.insert(with);
    });
    edit.set_selection(select.0, select.1);
}

fn selection(edit: &TextEdit) -> (usize, usize) {
    (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus))
}

/// Where the lines that the selection touches begin and end.
fn lines(edit: &TextEdit) -> (usize, usize) {
    let (a, b) = selection(edit);
    let start = edit.text[..a].rfind('\n').map_or(0, |i| i + 1);
    let end = edit.text[b..].find('\n').map_or(edit.text.len(), |i| b + i);
    (start, end)
}

fn wrap(edit: &mut TextEdit, mark: &str) {
    let (a, b) = selection(edit);
    let with = format!("{mark}{}{mark}", &edit.text[a..b]);
    replace(edit, a, b, &with, (a + mark.len(), b + mark.len()));
}

/// The start of a list line.
struct Item<'a> {
    indent: &'a str,
    /// `-`, `*`, `+`, or a number with its dot.
    marker: &'a str,
    /// Whether it has a task box, and whether that is ticked.
    task: Option<bool>,
    rest: &'a str,
}

fn item(line: &str) -> Option<Item<'_>> {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let len = match body.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' if digits == 0 => 1,
        b'.' | b')' if (1..=9).contains(&digits) => digits + 1,
        _ => return None,
    };
    let (marker, after) = body.split_at(len);
    let rest = after.strip_prefix(' ')?.trim_start_matches(' ');
    let task = [("[ ]", false), ("[x]", true), ("[X]", true)]
        .into_iter()
        .find_map(|(mark, done)| Some((rest.strip_prefix(mark)?, done)));
    Some(match task {
        Some((rest, done)) if rest.is_empty() || rest.starts_with(' ') => Item {
            indent,
            marker,
            task: Some(done),
            rest: rest.trim_start_matches(' '),
        },
        _ => Item {
            indent,
            marker,
            task: None,
            rest,
        },
    })
}

/// Enter continues a list or a quote; on an empty item it ends the list.
fn continue_list(edit: &mut TextEdit) -> bool {
    let at = edit.focus;
    let start = edit.text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &edit.text[start..at];
    if let Some(item) = item(line) {
        if item.rest.trim().is_empty() {
            replace(edit, start, at, "", (start, start));
            return true;
        }
        let marker = match item.marker.trim_end_matches(['.', ')']).parse::<u64>() {
            Ok(n) => format!("{}{}", n + 1, &item.marker[item.marker.len() - 1..]),
            Err(_) => item.marker.into(),
        };
        let task = if item.task.is_some() { "[ ] " } else { "" };
        edit.insert(&format!("\n{}{marker} {task}", item.indent));
        return true;
    }
    if line.trim_start().starts_with('>') {
        let quote = line.len() - line.trim_start_matches([' ', '>']).len();
        let with = format!("\n{}", &line[..quote]);
        edit.insert(&with);
        return true;
    }
    false
}

/// Tab indents list lines and selected lines, and Shift+Tab outdents.
fn indent(edit: &mut TextEdit, back: bool) {
    let ((a, b), (start, end)) = (selection(edit), lines(edit));
    let block = &edit.text[start..end];
    if !back && !block.contains('\n') && item(block).is_none() {
        edit.insert("    ");
        return;
    }
    let shift = |line: &str| {
        if back {
            let blanks = line.bytes().take(4).take_while(|b| *b == b' ').count();
            line[blanks.max(line.starts_with('\t') as usize)..].to_string()
        } else {
            format!("    {line}")
        }
    };
    let with = block.split('\n').map(shift).collect::<Vec<_>>().join("\n");
    let grown = with.len() as isize - block.len() as isize;
    let first = shift(block.split('\n').next().unwrap_or_default()).len() as isize
        - block.split('\n').next().unwrap_or_default().len() as isize;
    let select = (
        (a as isize + first).max(start as isize) as usize,
        (b as isize + grown).max(start as isize) as usize,
    );
    replace(edit, start, end, &with, select);
}

/// Ctrl+L turns a line into a task, or ticks it.
fn tick_line(edit: &mut TextEdit) {
    let (start, end) = lines(edit);
    let (line, at) = (edit.text[start..end].to_string(), edit.focus);
    let with = toggled(&line).unwrap_or_else(|| match item(&line) {
        Some(item) => format!("{}{} [ ] {}", item.indent, item.marker, item.rest),
        None => {
            let body = line.trim_start();
            format!("{}- [ ] {body}", &line[..line.len() - body.len()])
        }
    });
    let to = floor(&with, (at + with.len()).saturating_sub(start + line.len()));
    replace(edit, start, end, &with, (start + to, start + to));
}

/// The line with its task box ticked or cleared.
fn toggled(line: &str) -> Option<String> {
    let done = item(line)?.task?;
    let at = line.find('[')?;
    Some(format!(
        "{}{}{}",
        &line[..at],
        if done { "[ ]" } else { "[x]" },
        &line[at + 3..]
    ))
}

// ---- Markdown ----------------------------------------------------------------------------------

/// How a piece of text within a line looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Look {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    /// The signs around the others.
    Sign,
}

/// Finds the marked pieces of a line. Each has a byte range, and a link has its address.
fn pieces(line: &str) -> Vec<(usize, usize, Look, Option<&str>)> {
    let mut out = Vec::new();
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < line.len() {
        let rest = &line[i..];
        let mut took = 0;
        for (sign, look) in [
            ("`", Look::Code),
            ("**", Look::Bold),
            ("__", Look::Bold),
            ("~~", Look::Strike),
            ("*", Look::Italic),
            ("_", Look::Italic),
        ] {
            let Some(body) = rest.strip_prefix(sign) else {
                continue;
            };
            let inside = i > 0 && bytes[i - 1].is_ascii_alphanumeric();
            // `snake_case` is no emphasis, and neither is `2 * 3`.
            if body.starts_with([' ', '\t']) || (sign.starts_with('_') && inside) {
                break;
            }
            if let Some(len) = body
                .find(sign)
                .filter(|len| *len > 0 && !body[..*len].ends_with(' '))
            {
                let (from, to) = (i + sign.len(), i + sign.len() + len);
                out.push((i, from, Look::Sign, None));
                out.push((from, to, look, None));
                out.push((to, to + sign.len(), Look::Sign, None));
                took = to + sign.len() - i;
            }
            break;
        }
        if took == 0
            && rest.starts_with('[')
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close..].find(')')
        {
            let url = &rest[close + 2..close + end];
            out.push((i, i + 1, Look::Sign, None));
            out.push((i + 1, i + close, Look::Link, Some(url)));
            out.push((i + close, i + close + end + 1, Look::Sign, None));
            took = close + end + 1;
        }
        if took == 0 && (rest.starts_with("https://") || rest.starts_with("http://")) {
            let len = rest.find([' ', '\t', ')', '>', '"']).unwrap_or(rest.len());
            out.push((i, i + len, Look::Link, Some(&rest[..len])));
            took = len;
        }
        i += if took > 0 {
            took
        } else {
            rest.chars().next().map_or(1, char::len_utf8)
        };
    }
    out
}

fn hex(c: u32) -> Color {
    color(rgb(c))
}

fn styled(span: Span, look: Look) -> Span {
    match look {
        Look::Bold => span.weight(700.0).color(hex(0xffffff)),
        Look::Italic => span.italic().color(hex(0xf2ecff)),
        Look::Strike => span.color(hex(0x6f6290)),
        Look::Code => span.color(hex(CODE)),
        Look::Link => span.color(hex(LINK)),
        Look::Sign => span.color(hex(0x6f6290)),
    }
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let rest = &line[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with(' ')))
        .then(|| (level, rest.trim()))
}

fn rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|m| marks.replace(m, "").is_empty())
}

/// The colours of the markdown source in the editor.
fn highlight(source: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let (mut start, mut fence) = (0, false);
    for line in source.split('\n') {
        let whole = Span::new(start, start + line.len());
        let inline = |out: &mut Vec<Span>, from: usize| {
            for (a, b, look, _) in pieces(&line[from..]) {
                out.push(styled(Span::new(start + from + a, start + from + b), look));
            }
        };
        let body = line.trim_start();
        let lead = line.len() - body.len();
        if line.is_empty() {
        } else if body.starts_with("```") {
            fence = !fence;
            out.push(whole.color(hex(CODE)));
        } else if fence {
            out.push(whole.color(hex(CODE)));
        } else if let Some((level, _)) = heading(line) {
            let c = [PINK, 0xff7fc0, 0xffa3d2][level.min(3) - 1];
            out.push(whole.weight(700.0).color(hex(c)));
        } else if rule(line) {
            out.push(whole.color(hex(0x6f6290)));
        } else if body.starts_with('>') {
            out.push(
                Span::new(start + lead, start + lead + 1)
                    .weight(700.0)
                    .color(hex(AQUA)),
            );
            inline(&mut out, lead + 1);
        } else if let Some(item) = item(line) {
            let from = line.len() - item.rest.len();
            out.push(
                Span::new(start + lead, start + from)
                    .weight(700.0)
                    .color(hex(AQUA)),
            );
            if item.task == Some(true) {
                out.push(Span::new(start + from, start + line.len()).color(hex(0x6f6290)));
            } else {
                inline(&mut out, from);
            }
        } else {
            inline(&mut out, 0);
        }
        start += line.len() + 1;
    }
    out.retain(|s| s.start < s.end);
    out
}

/// A line of rendered text: its signs are gone and its links can be pressed.
fn rendered(line: &str, size: f32, ink: u32, struck: bool) -> El {
    let (mut out, mut spans, mut links, mut lines) =
        (String::new(), Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    for (a, b, look, url) in pieces(line) {
        out += &line[at..a];
        at = b;
        if look == Look::Sign {
            continue;
        }
        let from = out.len();
        out += &line[a..b];
        let mut span = styled(Span::new(from, out.len()), look);
        span.mono = look == Look::Code;
        spans.push(span);
        if look == Look::Strike {
            lines.push(TextDecoration::strikethrough(from..out.len()));
        }
        // Only links that open in a browser or a mail program.
        if let Some(url) = url
            && ["https://", "http://", "mailto:"]
                .iter()
                .any(|scheme| url.starts_with(scheme))
        {
            links.push(Link::new(from..out.len(), url));
        }
    }
    out += &line[at..];
    if struck {
        lines = vec![TextDecoration::strikethrough(0..out.len())];
    }
    let mut view = rich(out, spans)
        .font(TextStyle::new(
            size,
            if ink == TEXT || size == 14.0 {
                400.0
            } else {
                650.0
            },
        ))
        .color(hex(ink))
        .text_decorations(lines)
        .selectable(true);
    if !links.is_empty() {
        for link in links {
            view = view.link(link);
        }
        view = view.on_link(|_: &mut State, url: &str, tx: &mut Tx| {
            let _ = tx.open_url(url);
        });
    }
    view
}

/// The rendered pad.
fn document(source: &str) -> El {
    let mut page = col().w_full().px(18.0).py(12.0).gap(5.0);
    if source.trim().is_empty() {
        return page.child(text("Nothing here yet. Press Ctrl+E to write.").color(hex(DIM)));
    }
    let mono = |s: String| {
        text(s)
            .font(TextStyle::new(12.5, 400.0).family(Family::intern(MONO)))
            .color(hex(0xe8defc))
    };
    let boxed = |child: El| {
        col()
            .w_full()
            .px(12.0)
            .py(9.0)
            .radius(8.0)
            .border(1.0, hex(LINE))
            .fill(hex(0x1a1433))
            .child(child)
    };
    let all: Vec<&str> = source.split('\n').collect();
    let mut n = 0;
    while n < all.len() {
        let line = all[n];
        let body = line.trim_start();
        // A block of several lines ends where `more` says no.
        let block = |from: usize, more: &dyn Fn(&str) -> bool| {
            all[from..]
                .iter()
                .position(|l| !more(l))
                .map_or(all.len(), |i| from + i)
        };
        if body.starts_with("```") {
            let end = block(n + 1, &|l| !l.trim_start().starts_with("```"));
            page = page.child(boxed(mono(all[n + 1..end].join("\n"))));
            n = end + 1;
            continue;
        }
        if body.starts_with('|') {
            let end = block(n, &|l| l.trim_start().starts_with('|'));
            page = page.child(boxed(mono(table(&all[n..end]))));
            n = end;
            continue;
        }
        if let Some((level, title)) = heading(line) {
            let (size, ink) = [
                (21.0, PINK),
                (17.5, 0xff7fc0),
                (15.0, AQUA),
                (14.0, 0xb0a2cc),
            ][level.min(4) - 1];
            page = page.child(rendered(title, size, ink, false).py(3.0));
        } else if rule(line) {
            page = page.child(el().w_full().h(1.0).my(6.0).fill(hex(LINE)));
        } else if let Some(quote) = body.strip_prefix('>') {
            page = page.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .child(el().w(3.0).fill(hex(PINK)))
                    .child(rendered(quote.trim_start(), 14.0, 0xb0a2cc, false).grow(1.0)),
            );
        } else if let Some(item) = item(line) {
            let depth = item.indent.replace('\t', "    ").len() as f32;
            let mark = match item.task {
                Some(done) => el()
                    .key(format!("task-{n}"))
                    .size(14.0, 14.0)
                    .my(3.0)
                    .radius(4.0)
                    .border(1.0, hex(if done { PINK } else { DIM }))
                    .fill(hex(if done { PINK } else { 0x241b3d }))
                    .center()
                    .cursor(Cursor::Pointer)
                    .label("Done")
                    .on_press(move |s: &mut State| {
                        let mut lines: Vec<String> =
                            s.pad.edit.text.split('\n').map(Into::into).collect();
                        if let Some(line) = lines.get_mut(n)
                            && let Some(new) = toggled(line)
                        {
                            *line = new;
                            s.pad.edit.replace_text_recorded(lines.join("\n"));
                            s.pad.save();
                        }
                    })
                    .child(
                        text(if done { "\u{2713}" } else { "" })
                            .font(label(10.0))
                            .color(hex(0x19132f)),
                    ),
                None => {
                    let mark = if item.marker.len() == 1 {
                        "\u{2022}"
                    } else {
                        item.marker
                    };
                    text(mark.to_string()).font(label(14.0)).color(hex(AQUA))
                }
            };
            let done = item.task == Some(true);
            page = page.child(
                row().w_full().gap(8.0).pl(depth * 5.0).child(mark).child(
                    rendered(item.rest, 14.0, if done { 0x6f6290 } else { TEXT }, done)
                        .grow(1.0)
                        .shrink(),
                ),
            );
        } else if body.is_empty() {
            page = page.child(el().h(4.0));
        } else {
            page = page.child(rendered(line, 14.0, TEXT, false).w_full());
        }
        n += 1;
    }
    page
}

/// Table lines with their columns lined up, in the terminal's font.
fn table(lines: &[&str]) -> String {
    let cells: Vec<Vec<&str>> = lines
        .iter()
        .map(|line| {
            line.trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect()
        })
        .collect();
    let ruled = |row: &[&str]| {
        row.iter()
            .all(|c| !c.is_empty() && c.chars().all(|c| "-: ".contains(c)))
    };
    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|i| {
            cells
                .iter()
                .filter(|row| !ruled(row))
                .filter_map(|row| Some(row.get(i)?.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    cells
        .iter()
        .map(|row| {
            if ruled(row) {
                return widths
                    .iter()
                    .map(|w| "\u{2500}".repeat(*w))
                    .collect::<Vec<_>>()
                    .join("\u{2500}\u{253c}\u{2500}");
            }
            widths
                .iter()
                .enumerate()
                .map(|(i, w)| format!("{:w$}", row.get(i).copied().unwrap_or_default(), w = *w))
                .collect::<Vec<_>>()
                .join(" \u{2502} ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- The pane ----------------------------------------------------------------------------------

pub fn view(s: &State) -> El {
    let ((w, h), pad) = (s.area, &s.pad);
    let width = s.pad_width();
    let button = |key: &'static str, name: &'static str, icon: &'static str, on: bool| {
        row()
            .key(key)
            .h(24.0)
            .px(8.0)
            .center()
            .radius(6.0)
            .fill(hex(if on { PINK } else { 0x241b3d }))
            .hover_fill(hex(if on { PINK } else { 0x31244f }))
            .label(name)
            .child(
                text(icon)
                    .font(label(12.0))
                    .color(hex(if on { 0x19132f } else { 0xb0a2cc }))
                    .nowrap(),
            )
    };
    let status = if pad.failed {
        ("not saved", PINK)
    } else if pad.changed.is_some() {
        ("editing", PINK)
    } else {
        ("saved", DIM)
    };
    let header = row()
        .w_full()
        .h(38.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .fill(hex(0x19132f))
        .child(
            button("note-pad", "Switch pad", "", false)
                .grow(1.0)
                .shrink()
                .justify_start()
                .child(
                    text(format!("{}  \u{25be}", pad.name))
                        .font(label(12.0))
                        .color(hex(TEXT))
                        .truncate(),
                )
                .on_press(|s: &mut State| {
                    s.pad.list = !s.pad.list;
                    s.pad.ask = None;
                }),
        )
        .child(
            button("note-new", "New pad", "+", false)
                .on_press(|s: &mut State, tx: &mut Tx| s.ask_pad(Ask::Create, tx)),
        )
        .child(
            button("note-rename", "Rename pad", "Rename", false)
                .on_press(|s: &mut State, tx: &mut Tx| s.ask_pad(Ask::Rename, tx)),
        )
        .child(
            button("note-delete", "Delete pad", "Delete", false)
                .on_press(|s: &mut State, tx: &mut Tx| s.ask_pad(Ask::Delete, tx)),
        )
        .child(
            button("note-edit", "Edit", "Edit", !pad.reading)
                .on_press(|s: &mut State, tx: &mut Tx| s.mode_pad(false, tx)),
        )
        .child(
            button("note-view", "View", "View", pad.reading)
                .on_press(|s: &mut State, tx: &mut Tx| s.mode_pad(true, tx)),
        );
    let mut pane = col()
        .key("notes")
        .absolute(w - width, HEAD)
        .size(width, (h - HEAD - FOOT).max(1.0))
        .fill(hex(0x120d22))
        .cursor(Cursor::Default)
        .hit()
        .on_key_preview(|s: &mut State, e: &KeyEvent, tx: &mut Tx| s.pad_key(e, tx))
        .child(header)
        .child(el().w_full().h(1.0).fill(hex(LINE)));
    if pad.list
        && let Some(pads) = &pad.pads
    {
        let mut list = col().w_full().px(10.0).py(6.0).gap(3.0).fill(hex(0x1a1433));
        for name in pads.list() {
            let on = name == pad.name;
            list = list.child(
                row()
                    .key(format!("pad-{name}"))
                    .w_full()
                    .h(26.0)
                    .px(8.0)
                    .center_y()
                    .radius(6.0)
                    .hover_fill(hex(0x31244f))
                    .child(text(name.clone()).font(label(12.5)).color(hex(if on {
                        AQUA
                    } else {
                        TEXT
                    })))
                    .on_press(move |s: &mut State| s.pad.choose(&name)),
            );
        }
        pane = pane.child(list.max_h(260.0).scroll(ScrollSpec::default()));
    }
    if let Some(ask) = pad.ask {
        let mut line = row()
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(8.0)
            .center_y()
            .fill(hex(0x1a1433));
        line = if ask == Ask::Delete {
            line.child(
                text(format!(
                    "Move \u{201c}{}\u{201d} to the trash folder?",
                    pad.name
                ))
                .font(label(12.5))
                .color(hex(TEXT))
                .grow(1.0)
                .shrink(),
            )
        } else {
            line.child(
                text_input(&pad.field, TextStyle::new(13.0, 400.0))
                    .key("note-name")
                    .single_line()
                    .grow(1.0)
                    .h(26.0)
                    .px(8.0)
                    .radius(6.0)
                    .border(1.0, hex(AQUA))
                    .fill(hex(0x241b3d))
                    .color(hex(TEXT))
                    .caret_color(hex(PINK))
                    .placeholder("Name of the pad", hex(DIM))
                    .on_edit(|s: &mut State| &mut s.pad.field)
                    .on_submit(|s: &mut State, tx: &mut Tx| s.answer_pad(tx)),
            )
        };
        let yes = match ask {
            Ask::Create => "Create",
            Ask::Rename => "Rename",
            Ask::Delete => "Delete",
        };
        pane = pane.child(
            line.child(
                button("note-yes", yes, yes, true)
                    .on_press(|s: &mut State, tx: &mut Tx| s.answer_pad(tx)),
            )
            .child(
                button("note-no", "Cancel", "Cancel", false)
                    .on_press(|s: &mut State| s.pad.ask = None),
            ),
        );
    }
    let page = if pad.reading {
        document(&pad.edit.text)
    } else {
        text_input(
            &pad.edit,
            TextStyle::new(14.0, 400.0).family(Family::intern(MONO)),
        )
        .key("note-text")
        .w_full()
        .min_h((h - HEAD - FOOT - 70.0).max(40.0))
        .px(14.0)
        .py(12.0)
        .color(hex(0xd8ccf5))
        .caret_color(hex(PINK))
        .selection_color(hex(PINK).alpha(0.27))
        .placeholder(
            "# Write anything\n- bullets with -\n- [ ] tasks with [ ]",
            hex(0x5d4f7d),
        )
        .spans(highlight(&pad.edit.text))
        .return_inserts_newline(true)
        .on_edit(|s: &mut State| &mut s.pad.edit)
    };
    pane = pane
        .child(
            col()
                .key("note-page")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(page),
        )
        .child(
            row()
                .w_full()
                .h(24.0)
                .px(14.0)
                .center_y()
                .justify_end()
                .child(text(status.0).font(label(11.0)).color(hex(status.1))),
        );
    // The left edge moves with the mouse.
    let edge = el()
        .key("notes-edge")
        .absolute(-4.0, 0.0)
        .size(8.0, (h - HEAD - FOOT).max(1.0))
        .cursor(Cursor::ResizeEw)
        .child(
            el().absolute(3.0, 0.0)
                .size(1.0, (h - HEAD - FOOT).max(1.0))
                .fill(hex(LINE)),
        )
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            if d.phase == Phase::Down {
                d.data = s.pad_width();
            }
            s.pad.width = Some(if d.cancelled() { d.data } else { d.data - d.dx });
            s.arrange();
        });
    pane.child(edge)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(text: &str, at: usize, act: impl Fn(&mut TextEdit)) -> (String, usize) {
        let mut edit = TextEdit::new(text);
        edit.set_selection(at, at);
        act(&mut edit);
        (edit.text.clone(), edit.focus)
    }

    #[test]
    fn enter_continues_a_list() {
        let enter = |text: &str| {
            after(text, text.len(), |e| {
                continue_list(e);
            })
            .0
        };
        assert_eq!(enter("- one"), "- one\n- ");
        assert_eq!(enter("  9. nine"), "  9. nine\n  10. ");
        assert_eq!(enter("- [x] done"), "- [x] done\n- [ ] ");
        assert_eq!(enter("- a\n- "), "- a\n");
        assert_eq!(enter("> said"), "> said\n> ");
        assert_eq!(enter("plain"), "plain");
    }

    #[test]
    fn tasks_and_indents() {
        assert_eq!(after("buy é", 6, tick_line), ("- [ ] buy é".into(), 12));
        assert_eq!(after("- [ ] buy", 9, tick_line).0, "- [x] buy");
        assert_eq!(after("- a", 3, |e| indent(e, false)), ("    - a".into(), 7));
        assert_eq!(after("    - a", 7, |e| indent(e, true)), ("- a".into(), 3));
        assert_eq!(after("ab", 1, |e| indent(e, false)).0, "a    b");
        assert_eq!(after("ab", 1, |e| wrap(e, "**")), ("a****b".into(), 3));
    }

    #[test]
    fn marked_pieces() {
        let found = |line: &str| -> Vec<(String, Look)> {
            pieces(line)
                .into_iter()
                .filter(|p| p.2 != Look::Sign)
                .map(|(a, b, look, _)| (line[a..b].to_string(), look))
                .collect()
        };
        assert_eq!(
            found("**a** `b*c*`"),
            [("a".into(), Look::Bold), ("b*c*".into(), Look::Code)]
        );
        assert_eq!(found("snake_case_name 2 * 3 * 4"), []);
        assert_eq!(found("é [x](https://a.b)"), [("x".into(), Look::Link)]);
    }

    #[test]
    fn tables_line_up() {
        assert_eq!(
            table(&["| a | bb |", "|---|---|", "| ccc | d |"]),
            "a   │ bb\n────┼───\nccc │ d "
        );
    }
}
