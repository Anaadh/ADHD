//! Turns the terminal grid into Rune `GridRow`s, with ADHD's Miami Vice colours.
//!
//! Colours, the palette and the dim rule are copied from the C++ ADHD (`session.h`,
//! `graphics.h`). Rows are rebuilt only when their cells change, so Rune keeps the shaped
//! layout of every unchanged row.

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor};
use rune::{Color, GridRow, Shape, Span, TextStyle};

pub type Rgb = [u8; 3];

/// `session.h`: GhosttyColorRgb fg{240,234,255}, bg{15,12,32}.
pub const FOREGROUND: Rgb = [240, 234, 255];
pub const BACKGROUND: Rgb = [15, 12, 32];

/// `session.h`: the Miami Vice ANSI colours, then the standard cube and grey ramp.
pub fn palette() -> [Rgb; 256] {
    const THEME: [u32; 16] = [
        0x211933, 0xff6088, 0x60f6c4, 0xffc37d, 0x8aafff, 0xff70ca, 0x53e9f5, 0xddd7ef, 0x958aaf,
        0xff91ab, 0x92ffd8, 0xffdc91, 0xb0caff, 0xffa3df, 0x93ffff, 0xfffaff,
    ];
    let mut p = [[0u8; 3]; 256];
    for (i, c) in THEME.iter().enumerate() {
        p[i] = [(c >> 16) as u8, (c >> 8) as u8, *c as u8];
    }
    let shade = |i: usize| if i == 0 { 0 } else { (55 + i * 40) as u8 };
    for i in 0..216 {
        p[i + 16] = [shade(i / 36), shade(i / 6 % 6), shade(i % 6)];
    }
    for i in 0..24 {
        let a = (8 + i * 10) as u8;
        p[i + 232] = [a, a, a];
    }
    p
}

/// Rune colours are linear light; ADHD's are sRGB bytes.
pub fn color(c: Rgb) -> Color {
    Color::srgb_u8(c[0], c[1], c[2])
}

fn mix(a: Rgb, b: Rgb) -> Rgb {
    [
        ((a[0] as u16 + b[0] as u16) / 2) as u8,
        ((a[1] as u16 + b[1] as u16) / 2) as u8,
        ((a[2] as u16 + b[2] as u16) / 2) as u8,
    ]
}

/// Resolves a cell colour: an OSC override first, then ADHD's palette.
fn resolve(c: Ansi, colors: &Colors, pal: &[Rgb; 256]) -> Rgb {
    let own = |i: usize| colors[i].map(|c| [c.r, c.g, c.b]);
    match c {
        Ansi::Spec(c) => [c.r, c.g, c.b],
        Ansi::Indexed(i) => own(i as usize).unwrap_or(pal[i as usize]),
        Ansi::Named(n) => {
            let i = n as usize;
            if let Some(c) = own(i) {
                return c;
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => {
                    FOREGROUND
                }
                NamedColor::Background => BACKGROUND,
                NamedColor::DimForeground => mix(FOREGROUND, BACKGROUND),
                _ if i < 16 => pal[i],
                _ => {
                    // DimBlack..DimWhite follow Cursor in the enum.
                    let base = i - NamedColor::DimBlack as usize;
                    mix(pal[base.min(7)], BACKGROUND)
                }
            }
        }
    }
}

/// One cell, resolved. Plain characters need no allocation, so reading a screen makes none.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Cell {
    /// The character, or a space for a hidden cell and the second half of a wide one.
    pub ch: char,
    /// Combining marks after the character.
    pub marks: Option<Box<str>>,
    pub fg: Rgb,
    pub bg: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// 2 for the first half of a wide character, 0 for its spacer, else 1.
    pub width: u8,
}

impl Cell {
    /// Whether nothing is drawn but the background.
    pub fn blank(&self) -> bool {
        self.ch == ' ' && self.marks.is_none()
    }

    /// Whether the other cell shows the same character, whatever its colours.
    pub fn same_text(&self, other: &Cell) -> bool {
        self.ch == other.ch && self.marks == other.marks
    }

    fn ascii(&self) -> bool {
        matches!(self.ch, ' '..='~') && self.marks.is_none()
    }

    pub fn push_to(&self, out: &mut String) {
        out.push(self.ch);
        if let Some(marks) = &self.marks {
            out.push_str(marks);
        }
    }

    fn text(&self) -> String {
        let mut text = String::new();
        self.push_to(&mut text);
        text
    }
}

pub fn read_cell(
    cell: &alacritty_terminal::term::cell::Cell,
    colors: &Colors,
    pal: &[Rgb; 256],
) -> Cell {
    let mut fg = resolve(cell.fg, colors, pal);
    let mut bg = resolve(cell.bg, colors, pal);
    let f = cell.flags;
    if f.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    // graphics.h: faint text is the average of its ink and background.
    if f.contains(Flags::DIM) {
        fg = mix(fg, bg);
    }
    let width =
        if f.contains(Flags::WIDE_CHAR_SPACER) || f.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            0
        } else if f.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };
    // A tab stays in the grid as '\t' over the blank cells it skipped.
    let shown = !f.contains(Flags::HIDDEN) && width != 0;
    let ch = if shown && !cell.c.is_control() {
        cell.c
    } else {
        ' '
    };
    let marks = cell
        .zerowidth()
        .filter(|z| shown && !z.is_empty())
        .map(|z| z.iter().collect());
    Cell {
        ch,
        marks,
        fg,
        bg,
        bold: f.contains(Flags::BOLD),
        italic: f.contains(Flags::ITALIC),
        underline: f.intersects(Flags::ALL_UNDERLINES),
        strike: f.contains(Flags::STRIKEOUT),
        width,
    }
}

pub fn row_hash(cells: &[Cell]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    cells.hash(&mut h);
    h.finish()
}

/// The span for a cell's ink over `start..end`, or `None` for plain foreground text.
fn ink(c: &Cell, start: usize, end: usize) -> Option<Span> {
    if c.fg == FOREGROUND && !c.bold && !c.italic {
        return None;
    }
    let mut s = Span::new(start, end).color(color(c.fg));
    if c.bold {
        s = s.weight(700.0);
    }
    if c.italic {
        s = s.italic();
    }
    Some(s)
}

/// Builds one `GridRow`. As in `graphics.h`, runs of ASCII are one line of text and every other
/// cell is drawn on its own at its column, so a fallback glyph cannot move the ones after it.
/// Background runs are fills. `cell` is the cell size in points and `px` one pixel in points.
pub fn build_row(cells: &[Cell], style: TextStyle, cell: (f32, f32), px: f32) -> Rc<GridRow> {
    let mut line = String::with_capacity(cells.len());
    let mut spans: Vec<Span> = Vec::new();
    let mut fills: Vec<(u16, u16, Rgb)> = Vec::new();
    let mut pinned: Vec<(u16, &Cell)> = Vec::new();
    // graphics.h: one-pixel rules, the underline at `ch-2` and the strikethrough at `ch/2`.
    let ch = (cell.1 / px).round();
    let mut rules: Vec<(u16, u16, f32, Rgb)> = Vec::new();

    for (col, c) in cells.iter().enumerate() {
        let col = col as u16;
        if c.bg != BACKGROUND {
            match fills.last_mut() {
                Some((_, end, rgb)) if *end == col && *rgb == c.bg => *end += 1,
                _ => fills.push((col, col + 1, c.bg)),
            }
        }
        for (on, y) in [(c.underline, ch - 2.0), (c.strike, (ch / 2.0).floor())] {
            if !on {
                continue;
            }
            match rules
                .iter_mut()
                .rev()
                .take(2)
                .find(|r| r.1 == col && r.2 == y && r.3 == c.fg)
            {
                Some(rule) => rule.1 += 1,
                None => rules.push((col, col + 1, y, c.fg)),
            }
        }
        let start = line.len();
        let ascii = c.ascii();
        line.push(if ascii { c.ch } else { ' ' });
        if ascii {
            // One span per run of equal ink, not per cell.
            let same = col > 0 && {
                let p = &cells[col as usize - 1];
                p.ascii() && (p.fg, p.bold, p.italic) == (c.fg, c.bold, c.italic)
            };
            match (spans.last_mut(), ink(c, start, line.len())) {
                (Some(last), Some(_)) if same => last.end = line.len() as _,
                (_, Some(span)) => spans.push(span),
                _ => {}
            }
        } else {
            pinned.push((col, c));
        }
    }

    let mut row = GridRow::new(line, spans, style).color(color(FOREGROUND));
    for (start, end, rgb) in fills {
        row = row.fill(start, end, color(rgb));
    }
    if !rules.is_empty() {
        let shape = rules
            .iter()
            .fold(Shape::new(), |shape, &(start, end, y, rgb)| {
                let (x, w) = (start as f32 * cell.0, (end - start) as f32 * cell.0);
                shape.rect([x, y * px, w, px], color(rgb))
            });
        row = row.shape(shape);
    }
    for (col, c) in pinned {
        let text = c.text();
        let spans = ink(c, 0, text.len()).into_iter().collect();
        row = row.cell_rich(col, c.width.max(1) as u16, text, spans, style, color(c.fg));
    }
    Rc::new(row)
}
