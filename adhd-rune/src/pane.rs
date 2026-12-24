//! One pane: a shell (or a fixed test screen), the rows drawn for it and what a paste becomes.

use std::rc::Rc;

use alacritty_terminal::event::{EventListener, VoidListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{CursorShape, Processor, StdSyncHandler};
use rune::{GridRow, Mods, TextStyle};

use crate::layout::Rect;
use crate::screen::{Cell, Rgb, build_row, read_cell, row_hash};
use crate::session::{HISTORY, Session, Size, fit};

/// What a pane shows.
pub enum Source {
    Shell(Session),
    /// A terminal without a shell, for snapshots and tests; it keeps what would have been typed.
    Fixed {
        term: Box<Term<VoidListener>>,
        typed: Vec<u8>,
    },
}

/// Runs `$body` with `$term` bound to the pane's terminal, whichever kind it is.
macro_rules! with_term {
    ($source:expr, $term:ident => $body:expr) => {
        match $source {
            Source::Shell(session) => {
                #[allow(unused_mut)]
                let mut $term = session.term.lock();
                $body
            }
            Source::Fixed { term: $term, .. } => $body,
        }
    };
}

/// The visible part of a terminal, copied out.
struct Visible {
    cells: Vec<Vec<Cell>>,
    caret: Option<(u16, u16)>,
    offset: usize,
    history: usize,
}

pub struct Pane {
    pub source: Source,
    pub size: Size,
    /// The area the pane is drawn in, frame included, and the grid's inset from it.
    pub rect: Rect,
    pub inset: f32,
    pub rows: Vec<Rc<GridRow>>,
    hashes: Vec<u64>,
    pub cells: Vec<Vec<Cell>>,
    pub caret: Option<(u16, u16)>,
    /// Lines scrolled back from the bottom, and the lines of history there are.
    pub offset: usize,
    pub history: usize,
    /// Wheel travel not yet turned into whole lines.
    wheel: f32,
    pub title: Option<String>,
    pub dirty: bool,
    /// The next change is not new output (a resize, another tab, the user's own scrolling), so it
    /// plays no effects.
    quiet: bool,
    /// Lines the text moved up since the last frame was drawn; the drawn page is that far behind.
    pub undrawn: i32,
}

/// What a refresh found: how far the text scrolled and which cells changed.
#[derive(Default)]
pub struct Change {
    /// Rows rebuilt.
    pub rows: u32,
    /// Whether effects may play for it.
    pub live: bool,
    /// Lines the view moved down the history.
    pub moved: i32,
    /// Rows by which old text is matched with new text.
    pub shift: usize,
    /// The history was dropped, as a screen clear does.
    pub dropped: bool,
    pub cells: Vec<Delta>,
}

/// A character that went away or appeared.
pub struct Delta {
    pub col: u16,
    pub row: u16,
    pub removed: bool,
    pub cell: Cell,
}

impl Pane {
    pub fn new(source: Source, size: Size) -> Pane {
        Pane {
            source,
            size,
            rect: Rect::default(),
            inset: 0.0,
            rows: Vec::new(),
            hashes: Vec::new(),
            cells: Vec::new(),
            caret: None,
            offset: 0,
            history: 0,
            wheel: 0.0,
            title: None,
            dirty: true,
            quiet: true,
            undrawn: 0,
        }
    }

    /// A pane without a shell that shows `text`.
    pub fn fixed(text: &str, size: Size) -> Pane {
        let mut term = Term::new(Config::default(), &size, VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, text.as_bytes());
        let source = Source::Fixed {
            term: Box::new(term),
            typed: Vec::new(),
        };
        Pane::new(source, size)
    }

    /// Writes program output into a pane without a shell.
    pub fn feed(&mut self, text: &str) {
        if let Source::Fixed { term, .. } = &mut self.source {
            Processor::<StdSyncHandler>::new().advance(&mut **term, text.as_bytes());
            self.dirty = true;
        }
    }

    fn write(&mut self, bytes: Vec<u8>) {
        match &mut self.source {
            Source::Shell(session) => session.write(bytes),
            Source::Fixed { typed, .. } => typed.extend(bytes),
        }
    }

    pub fn window_focus(&mut self, on: bool) {
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.write(if on { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
        }
    }

    pub fn mode(&self) -> TermMode {
        with_term!(&self.source, term => *term.mode())
    }

    /// Sends typed or pasted bytes, back at the bottom of the scrollback.
    pub fn input(&mut self, bytes: Vec<u8>) {
        self.scroll(Scroll::Bottom);
        self.write(bytes);
    }

    fn scroll(&mut self, by: Scroll) {
        with_term!(&mut self.source, term => term.scroll_display(by));
        self.dirty = true;
        self.quiet |= self.offset > 0 || !matches!(by, Scroll::Bottom);
    }

    /// `main.cpp` `wheel`: scrolls the history by `lines` (up is positive). A full-screen
    /// program has no history, so it gets one arrow key instead.
    pub fn scroll_lines(&mut self, lines: i32) {
        if lines == 0 {
            return;
        }
        if self.mode().contains(TermMode::ALT_SCREEN) {
            self.input(if lines > 0 { b"\x1b[A" } else { b"\x1b[B" }.to_vec());
        } else {
            self.scroll(Scroll::Delta(lines));
        }
    }

    /// Tells the program about the mouse at cell `at`. Returns whether it asked for the mouse;
    /// Shift keeps the mouse for selecting.
    pub fn mouse(&mut self, button: u8, at: usize, down: bool, mods: Mods) -> bool {
        let mode = self.mode();
        if mods.shift || !mode.intersects(TermMode::MOUSE_MODE) {
            return false;
        }
        let cols = self.size.cols as usize;
        let moving = button & 32 != 0;
        if !moving || mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
            self.write(crate::input::mouse(
                button,
                (at % cols, at / cols),
                down,
                mods,
                mode,
            ));
        }
        true
    }

    /// The web address under cell `at`: one the program linked, or one in the text.
    pub fn link(&self, at: usize) -> Option<String> {
        let cols = self.size.cols as usize;
        let (col, row) = (at % cols, at / cols);
        let linked = with_term!(&self.source, term => {
            let point = Point::new(Line(row as i32 - term.grid().display_offset() as i32), Column(col));
            term.grid()[point].hyperlink().map(|link| link.uri().to_string())
        });
        if let Some(url) = linked {
            return web(&url).then_some(url);
        }
        // A long address goes on in the next row.
        let open =
            |cell: &Cell| cell.width == 1 && !cell.blank() && !"\"'<>`|\u{2502}".contains(cell.ch);
        let cell = |i: usize| self.cells.get(i / cols)?.get(i % cols);
        let part = |i: usize| cell(i).is_some_and(open);
        if !part(at) {
            return None;
        }
        let from = (0..at).rev().take_while(|i| part(*i)).last().unwrap_or(at);
        let word: String = (from..)
            .map_while(|i| cell(i).filter(|c| open(c)))
            .map(|c| c.ch)
            .collect();
        // The last address that begins at or before the cell.
        let start = word
            .char_indices()
            .take(at - from + 1)
            .filter(|(i, _)| {
                ["https://", "http://"]
                    .iter()
                    .any(|scheme| word[*i..].starts_with(scheme))
            })
            .last()?
            .0;
        let url = &word[start..];
        // Punctuation and an unopened bracket after an address belong to the sentence.
        let mut end = url;
        while let Some(c) = end.chars().last() {
            let count = |c: char| end.matches(c).count();
            let extra = match c {
                ')' => count(')') > count('('),
                ']' => count(']') > count('['),
                _ => ".,;:!?".contains(c),
            };
            if !extra {
                break;
            }
            end = &end[..end.len() - 1];
        }
        web(end).then(|| end.into())
    }

    /// Turns wheel travel into scrolling: three lines a notch, as in `main.cpp`. A trackpad's
    /// smaller steps add up first; for a full-screen program they add up to whole notches.
    /// Returns whether anything scrolled.
    pub fn wheel(&mut self, lines: f32, at: usize, mods: Mods) -> bool {
        if self.wheel * lines < 0.0 {
            self.wheel = 0.0;
        }
        self.wheel += lines;
        let full_screen = self
            .mode()
            .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE);
        let unit = if full_screen { 3.0 } else { 1.0 };
        let steps = (self.wheel / unit).trunc() as i32;
        self.wheel -= steps as f32 * unit;
        if full_screen {
            for _ in 0..steps.abs() {
                if self.mouse(if steps > 0 { 64 } else { 65 }, at, true, mods) {
                    continue;
                }
                self.scroll_lines(steps.signum());
            }
        } else {
            self.scroll_lines(steps);
        }
        steps != 0
    }

    pub fn resize(&mut self, size: Size, cell_px: (u16, u16)) {
        if size != self.size {
            self.quiet = true;
            self.size = size;
            match &mut self.source {
                Source::Shell(session) => session.resize(size, cell_px),
                Source::Fixed { term, .. } => fit(term, size),
            }
        }
        self.dirty = true;
    }

    /// Forgets the drawn rows, after the font or the scale changed.
    pub fn restyle(&mut self) {
        self.hashes.clear();
        self.dirty = true;
        self.quiet = true;
    }

    /// Shows the pane again after another tab was in front, without effects.
    pub fn show(&mut self) {
        self.dirty = true;
        self.quiet = true;
    }

    /// Reads the terminal and rebuilds the rows whose cells changed. With `effects`, also finds
    /// the characters that came and went, as `graphics.h` `update` does.
    pub fn refresh(
        &mut self,
        palette: &[Rgb; 256],
        style: TextStyle,
        cell: (f32, f32),
        px: f32,
        effects: bool,
    ) -> Change {
        // The borrow is needed for a shell's locked terminal and not for a fixed one.
        #[allow(clippy::needless_borrow)]
        let seen = with_term!(&self.source, term => read(&term, palette));
        self.dirty = false;
        let quiet = std::mem::take(&mut self.quiet);
        let mut change = Change::default();
        let same = self.cells.len() == seen.cells.len()
            && self.cells.first().map(Vec::len) == seen.cells.first().map(Vec::len);
        if effects && !quiet && same && self.offset == 0 && seen.offset == 0 {
            change.moved = seen.history as i32 - self.history as i32;
            change.dropped = change.moved < 0 && seen.history == 0;
            if change.moved == 0 && seen.history >= HISTORY {
                // A full history no longer grows, so the scrolling shows only in the text.
                change.moved = scrolled(&self.cells, &seen.cells);
            }
            change.live = change.moved >= 0 || change.dropped;
            if change.live {
                change.shift = change.moved.max(0) as usize;
                if change.shift >= seen.cells.len() {
                    change.shift = 0;
                }
                change.cells = changes(&self.cells, &seen.cells, change.shift);
                self.undrawn += change.shift as i32;
            }
        }
        self.caret = seen.caret;
        self.offset = seen.offset;
        self.history = seen.history;
        self.cells = seen.cells;
        self.rows.resize_with(self.cells.len(), || {
            Rc::new(GridRow::new("", vec![], style))
        });
        self.hashes.resize(self.cells.len(), u64::MAX);
        // Scrolled rows are the old ones a few lines up; moving them keeps their shaped text.
        if change.shift > 0 {
            self.rows.rotate_left(change.shift);
            self.hashes.rotate_left(change.shift);
        }
        for (y, row) in self.cells.iter().enumerate() {
            let h = row_hash(row);
            if self.hashes[y] != h {
                self.hashes[y] = h;
                self.rows[y] = build_row(row, style, cell, px);
                change.rows += 1;
            }
        }
        change
    }

    /// `main.cpp` `screenText`: the visible text without the blanks at the ends, or only its last
    /// `tail` lines.
    pub fn screen(&self, palette: &[Rgb; 256], tail: usize) -> String {
        #[allow(clippy::needless_borrow)]
        let seen = with_term!(&self.source, term => read(&term, palette));
        let mut rows: Vec<String> = seen
            .cells
            .iter()
            .map(|row| {
                let mut line = String::new();
                row.iter()
                    .filter(|c| c.width > 0)
                    .for_each(|c| c.push_to(&mut line));
                line.truncate(line.trim_end_matches(' ').len());
                line
            })
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        let from = if tail > 0 {
            rows.len().saturating_sub(tail)
        } else {
            0
        };
        rows[from..].join("\n")
    }

    /// `main.cpp` `index`: the cell at a point in the pane, clamped to the grid.
    pub fn cell_at(&self, x: f32, y: f32, (cw, ch): (f32, f32)) -> usize {
        let (cols, rows) = (self.size.cols as usize, self.size.rows as usize);
        let col = (((x - self.inset) / cw).max(0.0) as usize).min(cols - 1);
        let row = (((y - self.inset) / ch).max(0.0) as usize).min(rows - 1);
        row * cols + col
    }

    /// `main.cpp` `copy`: the visible cells from `a` to `b` in reading order, without the blanks
    /// at the end of each row but the last.
    pub fn text(&self, a: usize, b: usize) -> String {
        let cols = self.size.cols as usize;
        let (from, to) = (a.min(b), a.max(b));
        let mut out = String::new();
        for i in from..=to {
            if i > from && i % cols == 0 {
                out.truncate(out.trim_end_matches(' ').len());
                out.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
            }
            match self.cells.get(i / cols).and_then(|row| row.get(i % cols)) {
                // The second half of a wide character has nothing of its own to copy.
                Some(cell) if cell.width == 0 => {}
                Some(cell) => cell.push_to(&mut out),
                None => break,
            }
        }
        out
    }
}

/// Whether an address opens in a browser. Programs may link anything, so nothing else is opened.
fn web(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or(url.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty()) && !url.contains(char::is_control)
}

/// The characters that differ between two screens, old rows matched `shift` rows further down.
fn changes(old: &[Vec<Cell>], new: &[Vec<Cell>], shift: usize) -> Vec<Delta> {
    let mut out = Vec::new();
    let mut push = |col: usize, row: usize, removed: bool, cell: &Cell| {
        if !cell.blank() {
            out.push(Delta {
                col: col as u16,
                row: row as u16,
                removed,
                cell: cell.clone(),
            });
        }
    };
    for (y, row) in new.iter().enumerate() {
        let before = old.get(y + shift);
        for (x, cell) in row.iter().enumerate() {
            match before.and_then(|r| r.get(x)) {
                Some(was) if was.same_text(cell) => {}
                Some(was) => {
                    push(x, y, true, was);
                    push(x, y, false, cell);
                }
                None => push(x, y, false, cell),
            }
        }
    }
    out
}

/// How many lines up the old screen moved to become the new one, 0 when that is unclear.
fn scrolled(old: &[Vec<Cell>], new: &[Vec<Cell>]) -> i32 {
    let rows = old.len();
    let matches = |by: usize| {
        (by..rows)
            .filter(|y| old[*y] == new[y - by] && old[*y].iter().any(|c| !c.blank()))
            .count()
    };
    let still = matches(0);
    (1..rows.min(7))
        .find(|by| matches(*by) > still.max(rows / 3))
        .map_or(0, |by| by as i32)
}

/// Copies the visible cells and the cursor out of `term`.
fn read<T: EventListener>(term: &Term<T>, palette: &[Rgb; 256]) -> Visible {
    let content = term.renderable_content();
    let (cols, lines) = (term.columns(), term.screen_lines());
    let offset = content.display_offset;
    let mut cells: Vec<Vec<Cell>> = (0..lines).map(|_| Vec::with_capacity(cols)).collect();
    for item in content.display_iter {
        let y = item.point.line.0 + offset as i32;
        if (0..lines as i32).contains(&y) {
            cells[y as usize].push(read_cell(item.cell, content.colors, palette));
        }
    }
    let c = content.cursor;
    let shown = content.mode.contains(TermMode::SHOW_CURSOR) && c.shape != CursorShape::Hidden;
    let y = c.point.line.0 + offset as i32;
    Visible {
        cells,
        caret: (shown && (0..lines as i32).contains(&y))
            .then_some((c.point.column.0 as u16, y as u16)),
        offset,
        history: term.history_size(),
    }
}

/// `main.cpp` `paste`: line ends become Enter and other control characters are dropped.
pub fn clean_paste(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' if out.ends_with('\r') => {}
            '\n' => out.push('\r'),
            '\r' | '\t' => out.push(c),
            c if c >= ' ' => out.push(c),
            _ => {}
        }
    }
    out
}
