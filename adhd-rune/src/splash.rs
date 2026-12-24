//! The launch screen, `splash.h`: an ASCII plasma with a rainbow ADHD logo, for half a second.

use std::rc::Rc;

use rune::{Color, El, GridRow, Span, el, grid};

use crate::State;
use crate::screen::color;

pub const LENGTH: f64 = 0.5;
const FADE: f64 = 0.15;

/// Colours of the xterm palette, around the rainbow.
const RAINBOW: [u8; 30] = [
    196, 202, 208, 214, 220, 226, 190, 154, 118, 82, 46, 47, 48, 49, 50, 51, 45, 39, 33, 27, 21,
    57, 93, 129, 165, 201, 200, 199, 198, 197,
];
const RAMP: &[u8] = b" .:-=+*#%@";
const LOGO: [&[u8]; 5] = [
    br"    _    ____  _   _ ____  ",
    br"   / \  |  _ \| | | |  _ \ ",
    br"  / _ \ | | | | |_| | | | |",
    br" / ___ \| |_| |  _  | |_| |",
    br"/_/   \_\____/|_| |_|____/ ",
];

pub fn view(s: &State, age: f64) -> El {
    let age = if age.is_nan() { 0.0 } else { age };
    let (w, h) = s.area;
    let (cw, ch, _) = s.cell();
    let (cols, rows) = (((w / cw) as usize).max(1), ((h / ch) as usize).max(1));
    let ink: Vec<Color> = RAINBOW
        .iter()
        .map(|c| color(s.palette[*c as usize]))
        .collect();
    let (left, top) = (
        (cols as i32 - LOGO[0].len() as i32) / 2,
        (rows as i32 - LOGO.len() as i32) / 2,
    );
    let (t, frame) = (age * 4.0 + 1.7, age * 60.0);
    let count = RAINBOW.len();
    let mut lines = Vec::with_capacity(rows);
    for y in 0..rows {
        let mut line = String::with_capacity(cols);
        let mut spans: Vec<Span> = Vec::new();
        let mut last = None;
        for x in 0..cols {
            let at = |v: i32| usize::try_from(v).ok();
            let logo = at(y as i32 - top)
                .and_then(|row| LOGO.get(row))
                .zip(at(x as i32 - left))
                .and_then(|(row, col)| row.get(col))
                .filter(|c| **c != b' ');
            let (c, tint, bold) = match logo {
                Some(c) => (*c, (frame * 0.5 + x as f64) as usize % count, true),
                None => {
                    let (x, y) = (x as f64, y as f64);
                    let v = (x / 6.0 + t).sin()
                        + (y / 3.0 + t * 0.7).sin()
                        + ((x + y) / 8.0 + t * 1.3).sin()
                        + ((x * x / 4.0 + y * y).sqrt() / 3.0 - t).sin();
                    let n = ((v + 4.0) / 8.0).clamp(0.0, 1.0);
                    let tint = (n * (count - 1) as f64 + frame * 0.3) as usize % count;
                    (RAMP[(n * (RAMP.len() - 1) as f64) as usize], tint, false)
                }
            };
            let start = line.len();
            line.push(c as char);
            match spans.last_mut() {
                Some(span) if last == Some((tint, bold)) => span.end = line.len() as _,
                _ => {
                    let span = Span::new(start, line.len()).color(ink[tint]);
                    spans.push(if bold { span.weight(700.0) } else { span });
                }
            }
            last = Some((tint, bold));
        }
        lines.push(Rc::new(GridRow::new(line, spans, s.style())));
    }
    el().key("splash")
        .absolute(0.0, 0.0)
        .size(w, h)
        .fill(color([5, 3, 12]))
        .opacity(((LENGTH - age) / FADE).clamp(0.0, 1.0) as f32)
        .child(
            el().absolute((w - cols as f32 * cw) * 0.5, (h - rows as f32 * ch) * 0.5)
                .child(grid(cols as u16, cw, ch, lines)),
        )
}
