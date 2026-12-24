//! Turns the running effects into quads. The formulas are the C++ ADHD's, with its fixed pixel
//! sizes scaled to the display.

use std::f32::consts::PI;

use super::{Area, Fx, Key, Kind, Place, Press, Quad, Scene, Scroll, Span, rgb, tile};
use crate::layout::PaneId;
use crate::screen::{BACKGROUND, Cell, Rgb};
use crate::settings::Id;

const AQUA: u32 = 0x52f6ec;
const PINK: u32 = 0xff5bad;

/// The quads of a frame, with the shift and clip the next ones get.
#[derive(Default)]
pub struct List {
    pub quads: Vec<Quad>,
    shift: [f32; 2],
    clip: [u16; 4],
}

impl List {
    fn push(
        &mut self,
        kind: Kind,
        center: [f32; 2],
        half: [f32; 2],
        color: u32,
        alpha: f32,
    ) -> &mut Quad {
        let [r, g, b] = rgb(color);
        self.quads.push(Quad {
            center: [center[0] + self.shift[0], center[1] + self.shift[1]],
            half,
            turn: [1.0, 0.0],
            alpha: alpha.clamp(0.0, 1.0),
            kind: kind as u32,
            color: [r, g, b, 255],
            pad: 0,
            clip: self.clip,
            uv: [0.0; 4],
        });
        let last = self.quads.len() - 1;
        &mut self.quads[last]
    }

    /// Clips what follows to a rectangle in window pixels.
    fn clip_to(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let edge = |v: f32| v.round().clamp(0.0, u16::MAX as f32) as u16;
        self.clip = [edge(x), edge(y), edge(x + w), edge(y + h)];
    }

    /// Clips what follows to a rectangle that moves with the shift.
    fn clip_shifted(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.clip_to(x + self.shift[0], y + self.shift[1], w, h);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32, alpha: f32) {
        if w > 0.0 && h > 0.0 && alpha > 0.002 {
            let half = [w * 0.5, h * 0.5];
            self.push(Kind::Rect, [x + half[0], y + half[1]], half, color, alpha);
        }
    }

    fn dot(&mut self, x: f32, y: f32, r: f32, color: u32, alpha: f32) {
        if r > 0.0 && alpha > 0.002 {
            self.push(Kind::Dot, [x, y], [r, r], color, alpha);
        }
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], color: u32, alpha: f32, thick: f32) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len > 0.001 && alpha > 0.002 {
            let center = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            self.push(Kind::Rect, center, [len * 0.5, thick * 0.5], color, alpha)
                .turn = [dx / len, dy / len];
        }
    }

    /// What `Kind::Lit` shows: the page and its glow over a whole window.
    pub fn lit([w, h]: [f32; 2], glow: f32) -> [Quad; 2] {
        let mut list = List::default();
        list.clip_to(0.0, 0.0, w, h);
        list.page(Kind::Page, [0.0, 0.0, w, h], 0.0, 1.0);
        list.page(Kind::Glow, [0.0, 0.0, w, h], 0.0, glow);
        [list.quads[0], list.quads[1]]
    }

    /// Part of a page texture, given in window pixels, drawn `offset` pixels lower.
    fn page(&mut self, kind: Kind, [x, y, w, h]: [f32; 4], offset: f32, alpha: f32) {
        let quad = self.push(
            kind,
            [x + w * 0.5, y + h * 0.5 + offset],
            [w * 0.5, h * 0.5],
            0xffffff,
            1.0,
        );
        // The glow is stronger than one on the highest settings.
        quad.alpha = alpha;
        quad.uv = [x, y, w, h];
    }
}

fn pack([r, g, b]: Rgb) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// `a` for odd numbers, else `b`, as the C++ ADHD tints its sparks.
fn alternate(i: u32, (a, b): (u32, u32)) -> u32 {
    if i % 2 == 1 { a } else { b }
}

/// Cosine and sine.
fn turn(degrees: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [cos, sin]
}

/// The Signal scene's line across the lower part of the window.
fn wave(h: f32, energy: f32, u: f32, t: f32, j: f32) -> f32 {
    h * (0.82
        + (0.04 + 0.05 * energy) * (u * 9.0 - t * 1.7 + j * 0.14).sin()
        + 0.04 * (u * 15.0 + t * 2.3 + j * 0.21).sin())
}

impl Fx {
    fn bloom(&mut self, x: f32, y: f32, rx: f32, ry: f32, alpha: f32, alt: bool) {
        // The Glow setting scales every light.
        let alpha = alpha * self.prefs.factor(Id::Glow);
        if rx > 0.0 && ry > 0.0 && alpha > 0.002 {
            let (a, b) = self.colors();
            self.list.push(
                Kind::Bloom,
                [x, y],
                [rx, ry],
                if alt { b } else { a },
                alpha,
            );
        }
    }

    /// Builds the quads of one frame.
    pub fn frame(&mut self, s: &Scene) {
        self.area = s.area;
        self.phase += s.dt as f64;
        self.list.quads.clear();
        if !self.on {
            self.scrolls.clear();
        }
        self.shake(s.time);
        let Area { w, h, top, .. } = s.area;
        // The page fills the window; only the terminal area of it is shown, moved by the camera.
        self.list.shift = self.camera;
        self.list.clip_to(0.0, top, w, h);
        let glow = self.text_glow();
        let kind = if glow > 0.0 { Kind::Lit } else { Kind::Page };
        self.list.page(kind, [0.0, top, w, h], 0.0, 1.0);
        self.scrolled(s, glow);
        // From here on places are relative to the terminal area.
        self.list.shift = [self.camera[0], self.camera[1] + top];
        if self.on {
            self.mask(s);
            self.list.clip_to(0.0, top, w, h);
            self.animate(s);
            self.neon(s);
            self.letters(s);
        }
        self.list.clip_to(0.0, top, w, h);
        self.selection(s);
        self.cursor(s);
        // The mark stays put while the text shakes.
        self.list.shift = [0.0, top];
        let accent = self.colors().0;
        for [x, y, w, h] in s.views.iter().filter_map(|v| v.mark) {
            self.list.rect(x, y, w, h, accent, 0.65);
        }
        let slower = (-s.dt * 35.0).exp();
        self.scrolls
            .iter_mut()
            .for_each(|scroll| scroll.left *= slower);
        self.scrolls.retain(|scroll| scroll.left.abs() >= 0.2);
    }

    /// How far a pane's text still is from its place.
    fn offset(&self, pane: PaneId) -> f32 {
        self.scrolls
            .iter()
            .find(|s| s.pane == pane)
            .map_or(0.0, |s| s.left)
    }

    /// `main.cpp` `paint`: the old page slides out while the new one slides in.
    fn scrolled(&mut self, s: &Scene, glow: f32) {
        let Area { top, cw, ch, .. } = s.area;
        let blur = self.prefs.on(Id::Blur);
        let list = &mut self.list;
        for &Scroll { pane, left, travel } in &self.scrolls {
            let Some(view) = s.views.iter().find(|v| v.id == pane) else {
                continue;
            };
            let p = view.place;
            let (x, y) = (p.x, p.y + top);
            let (w, h) = (p.cols as f32 * cw, p.rows as f32 * ch);
            let grid = [x, y, w, h];
            list.clip_shifted(x, y, w, h);
            list.rect(x, y, w, h, pack(BACKGROUND), 1.0);
            list.page(Kind::Previous, grid, left - travel, 1.0);
            list.rect(x, y, w, left, pack(BACKGROUND), 0.45);
            list.clip_shifted(x, y + left, w, h - left);
            list.page(Kind::Page, grid, left, 1.0);
            if glow > 0.0 {
                list.page(Kind::Glow, grid, left, glow);
            }
            // A short exposure along the direction of travel, two pixels at most.
            if left > 2.0 && blur {
                let blur = (left * 0.08).min(2.0);
                list.page(Kind::Page, grid, left + blur, 0.15);
                list.page(Kind::Page, grid, left + blur * 0.5, 0.2);
            }
        }
    }

    fn shake(&mut self, time: f64) {
        self.camera = [0.0; 2];
        if !self.on || !self.prefs.on(Id::ShakeOn) {
            return;
        }
        let strength = self.prefs.factor(Id::Shake) * self.area.scale;
        // A beat nudges the text down a little, then it springs back.
        self.camera[1] = (self.beat * self.beat * 3.5 * strength).round();
        let Some(impact) = self.impact else { return };
        let u = (time - impact) as f32 / if self.clearing { 0.22 } else { 0.155 };
        if (0.0..1.0).contains(&u) {
            let strength = strength * (0.45 + 0.56 * self.intensity()) * (1.0 - u) * (1.0 - u);
            let (x, y) = if self.clearing {
                (10.0, 7.0)
            } else {
                (4.0, 8.0)
            };
            self.camera[0] += (strength * x * (32.0 * u).sin()).round();
            self.camera[1] += (strength * y * (22.0 * u).sin()).round();
        }
    }

    /// Hides the letters that are still on their way, before any light crosses their cells.
    fn mask(&mut self, s: &Scene) {
        let Area { cw, ch, .. } = s.area;
        self.flights
            .retain(|f| s.time - f.start < f.duration as f64);
        for view in s.views {
            let p = view.place;
            let offset = self.offset(view.id);
            self.list
                .clip_shifted(p.x, p.y, p.cols as f32 * cw, p.rows as f32 * ch);
            for f in self
                .flights
                .iter()
                .filter(|f| !f.leaving && f.pane == view.id)
            {
                let Some(cell) = view
                    .cells
                    .get(f.y as usize)
                    .and_then(|r| r.get(f.x as usize))
                else {
                    continue;
                };
                let (x, y) = (p.x + f.x as f32 * cw, p.y + f.y as f32 * ch + offset);
                self.list.rect(x, y, f.width * cw, ch, pack(cell.bg), 1.0);
            }
        }
    }

    /// `ambient.h` `atmosphere`: the scene behind the glass.
    fn atmosphere(&mut self, energy: f32) {
        let Area { w, h, scale, .. } = self.area;
        let (scene, colors) = (self.scene(), self.colors());
        let (c, b) = colors;
        let t = self.phase as f32;
        let sway = [0.2 + 0.12 * (t * 0.33).sin(), 0.8 + 0.13 * (t * 0.26).cos()];
        self.bloom(
            w * sway[0],
            h,
            w * 0.55,
            h * 0.32,
            0.05 + 0.07 * energy,
            true,
        );
        self.bloom(
            w * sway[1],
            0.0,
            w * 0.48,
            h * 0.27,
            0.038 + 0.055 * energy,
            false,
        );
        let count = self.prefs.particles(150) as usize;
        let list = &mut self.list;
        for p in self.stars.iter().take(count) {
            let shimmer = 0.5 + 0.5 * (t * (1.5 + p.s) + p.phase).sin();
            let (mut x, mut y) = (p.u * w, p.v * h);
            match scene {
                0 => {
                    x += 28.0 * scale * (t * 0.38 + p.phase).sin();
                    y += 20.0 * scale * (t * 0.6 + 7.0 * p.v).cos();
                    let a = 0.045 + (0.26 + 0.16 * energy) * shimmer * p.s;
                    if p.s > 0.85 {
                        let r = 7.0 * scale;
                        list.push(Kind::Halo, [x, y], [r, r], 0xffffff, a * 0.19);
                    }
                    list.dot(
                        x,
                        y,
                        (0.6 + p.s * 0.85) * scale,
                        if p.u < 0.5 { c } else { b },
                        a,
                    );
                }
                1 => {
                    // Taken in f64: after days the distance fallen is too long for f32.
                    let fallen = self.phase * ((95.0 + 235.0 * p.s) * scale) as f64;
                    y = ((y as f64 + fallen) % (h + 64.0 * scale) as f64) as f32 - 32.0 * scale;
                    let len = (6.0 + 25.0 * p.s) * scale;
                    let a = 0.022 + 0.095 * p.s;
                    list.line([x, y], [x + len * 0.15, y - len], c, a, scale);
                    list.line([x, y], [x + len * 0.05, y - len * 0.33], c, a * 1.7, scale);
                    list.dot(x, y, scale, c, a * 2.0);
                }
                _ => {
                    y = wave(h, energy, p.u, t, 0.0) + (p.v - 0.5) * h * 0.25 * shimmer;
                    list.dot(x, y, (0.65 + p.s) * scale, c, 0.09 + 0.23 * shimmer);
                }
            }
        }
        if scene == 2 {
            for j in 0..5 {
                let (color, alpha) = if j > 0 { (b, 0.08) } else { (c, 0.21) };
                let at = |i: i32| {
                    let u = i as f32 / 160.0;
                    [u * w, wave(h, energy, u, t, j as f32)]
                };
                let mut last = at(0);
                for i in 1..=160 {
                    let next = at(i);
                    list.line(last, next, color, alpha, scale);
                    last = next;
                }
            }
        }
        for (x, color, side) in [(scale, c, 0.0), (w - 3.0 * scale, b, PI)] {
            let y = h * (0.5 + 0.47 * (t * 0.88 + side).sin());
            for j in -25..=25 {
                let j = j as f32;
                let alpha = 0.75 * (-j * j * 0.008).exp();
                list.rect(
                    x,
                    y + j * 4.0 * scale,
                    2.0 * scale,
                    4.0 * scale,
                    color,
                    alpha,
                );
            }
        }
    }

    fn impact_sparks(&mut self, time: f64) {
        let Some(impact) = self.impact else { return };
        let u = (time - impact) as f32 / if self.clearing { 0.44 } else { 0.36 };
        if !(0.0..1.0).contains(&u) {
            return;
        }
        let Area { w, h, ch, .. } = self.area;
        let colors = self.colors();
        let base = if self.clearing { 42 } else { 22 };
        for i in 0..self.prefs.particles(base * (self.level() as u32 + 1)) {
            let k = i as f32 * 2.399_963;
            let v = (u - 0.12 * k.sin().abs()) * (1.13 + 0.28 * (k * 3.0).cos());
            if v <= 0.0 || v >= 1.0 {
                continue;
            }
            let fade = (1.0 - v) * (1.0 - v) * (0.56 + 0.2 * self.intensity());
            let ease = v * (2.0 - v);
            let (from, dx, dy) = if self.clearing {
                let edge = if i % 2 == 1 { 1.0 } else { -1.0 };
                (
                    [w * (0.5 + 0.46 * edge), h * (0.54 + 0.43 * k.sin())],
                    -edge * ch * (2.6 + 2.3 * (k * 4.0).cos()),
                    ch * (k * 3.0).sin() * 2.0,
                )
            } else {
                (
                    [w * (0.5 + 0.48 * k.sin()), h],
                    ch * (k * 4.0).cos() * 1.5,
                    -ch * (1.8 + 1.6 * (3.0 * k).sin()),
                )
            };
            let (x, y) = (from[0] + dx * ease, from[1] + dy * ease + ch * v * v * 0.7);
            let color = alternate(i, colors);
            let tail = 0.115 * (1.0 - v);
            self.list.line(
                [x, y],
                [x - dx * tail, y - dy * tail],
                color,
                fade * 0.8,
                ch * 0.045,
            );
            self.list.dot(x, y, ch * 0.057, color, fade);
            if i % 4 == 0 {
                self.bloom(x, y, ch * 0.39, ch * 0.39, fade * 0.55, i % 8 == 0);
            }
        }
    }

    /// `reactive.h` `fadeClear`: cleared text drifts away.
    fn fade_clear(&mut self, s: &Scene) {
        if self.fading.runs.is_empty() {
            return;
        }
        let u = ((s.time - self.fading.start) / 0.11) as f32;
        let view = s.views.iter().find(|v| v.id == self.fading.pane);
        let Some(view) = view.filter(|_| u < 1.0) else {
            self.fading.runs.clear();
            return;
        };
        let Area { cw, ch, top, .. } = self.area;
        let several = self.fading.several_rows;
        let amount = (0.56 + 0.32 * self.intensity()) * if several { 0.82 } else { 1.0 };
        let alpha = (1.0 - u * u) * (1.0 - u * u);
        let p = u * (2.0 - u) * amount;
        let blank_row = |y: i32| {
            let cells = usize::try_from(y).ok().and_then(|y| view.cells.get(y));
            cells.is_some_and(|cells| cells.iter().all(Cell::blank))
        };
        let budget = 12 + 12 * self.level();
        let runs = std::mem::take(&mut self.fading.runs);
        let stride = runs.len().div_ceil(budget).max(2);
        let blur = self.prefs.factor(Id::Blur);
        let (mut row, mut blank, mut gap, mut drawn) = (-1, false, 0, 0);
        for r in &runs {
            // The whole prompt row stays clean, including the space after the cursor.
            if r.row != row {
                row = r.row;
                blank = blank_row(row);
                let dir = if row == 0 { 1 } else { -1 };
                gap = (1..=2).take_while(|n| blank_row(row + dir * n)).count();
            }
            if !blank {
                let cells = view.cells.get(row as usize);
                let under = cells.and_then(|cells| cells.get(r.col as usize..r.end as usize));
                if several || !under.is_some_and(|cells| cells.iter().all(Cell::blank)) {
                    continue;
                }
            }
            let (left, y) = (
                view.place.x + r.col as f32 * cw,
                view.place.y + row as f32 * ch,
            );
            let w = (r.end - r.col) as f32 * cw;
            let center = [left + w * 0.5, y + ch * 0.5];
            let dx = (r.drift * 1.12 - 0.4) * cw * p;
            let rise = (gap as f32 * 0.8 + 0.07).min((1.22 + 0.43 * r.drift) * p);
            let dy = if row == 0 { ch * rise } else { -ch * rise };
            let tilt =
                (2.0 * cw / w).min(1.0) * r.drift * 36.0 * p * if gap == 0 { 0.35 } else { 1.0 };
            let zoom = 1.0 - 0.38 * u * u;
            let mut copy = |part: f32, alpha: f32| {
                let at = [center[0] + dx * part, center[1] + dy * part];
                let half = [w * 0.5 * zoom, ch * 0.5 * zoom];
                let quad = self.list.push(Kind::Cleared, at, half, 0xffffff, alpha);
                quad.turn = turn(tilt * part);
                quad.uv = [left, y + top, w, ch];
            };
            if u > 0.08 && blur > 0.0 {
                copy(0.8, alpha * 0.18 * blur);
            }
            copy(1.0, alpha);
            if drawn % stride == 0 {
                self.exit_sparks(center[0] + dx, center[1] + dy * 0.5, u, r.drift, true);
            }
            drawn += 1;
        }
        self.fading.runs = runs;
    }

    fn exit_sparks(&mut self, x: f32, y: f32, u: f32, seed: f32, bulk: bool) {
        let ch = self.area.ch;
        let (p, scale) = (u * (2.0 - u), ch / 24.0);
        let fade =
            (PI * u).sin() * (0.52 + 0.18 * self.intensity()) * if bulk { 0.63 } else { 1.0 };
        let count = self
            .prefs
            .particles(if bulk { 3 } else { 4 + 2 * self.level() as u32 });
        for i in 0..count {
            let angle = seed * 0.38 + (i as f32 - (count as f32 - 1.0) * 0.5) * 0.94;
            let reach =
                ch * if bulk { 0.48 } else { 0.78 } * (0.9 + 0.19 * (i as f32 * 4.0 + seed).cos());
            let (vx, vy) = (angle.sin() * reach, -angle.cos() * reach);
            let (px, py) = (x + vx * p, y + vy * p + ch * 0.23 * u * u);
            let color = alternate(i, self.colors());
            let tail = 0.21 * (1.0 - u);
            self.list.line(
                [px - vx * tail, py - vy * tail],
                [px, py],
                color,
                fade * 0.66,
                scale,
            );
            self.list.dot(px, py, scale * (1.4 - 0.65 * u), color, fade);
        }
    }

    /// `reactive.h` `animate`: the background, and light on what was written and typed.
    fn animate(&mut self, s: &Scene) {
        let gain = 0.42 + 0.29 * self.intensity();
        let Area { w, h, cw, ch, .. } = self.area;
        let activity = self.keys.len() as f32 * 0.24
            + self.spans.len() as f32 * 0.042
            + self.beat * 0.85
            + self.music * 0.3;
        let activity = activity.min(1.0);
        let rate = if activity > self.energy { 15.0 } else { 4.0 };
        self.energy += (activity - self.energy) * (1.0 - (-s.dt * rate).exp());
        self.atmosphere(self.energy * gain);
        if self.beat > 0.02 {
            // Light from the sides on each beat.
            let (alpha, alt) = (self.beat * 0.3 * gain, self.scene() == 1);
            self.bloom(0.0, h * 0.5, w * 0.09, h * 0.6, alpha, alt);
            self.bloom(w, h * 0.5, w * 0.09, h * 0.6, alpha, !alt);
        }
        self.impact_sparks(s.time);
        self.fade_clear(s);
        self.spans.retain(|e| s.time - e.birth < 0.235);
        self.keys.retain(|e| s.time - e.birth < e.kind.duration());
        let place = |id| s.views.iter().find(|v| v.id == id).map(|v| v.place);
        let spans = std::mem::take(&mut self.spans);
        for e in &spans {
            let Some(p) = place(e.pane) else { continue };
            let x = p.x + e.col as f32 * cw;
            let y = p.y + e.row as f32 * ch + self.offset(e.pane);
            let u = (s.time - e.birth) as f32 / 0.235;
            self.written(e, x, y, u.max(0.0), gain, spans.len() < 12);
        }
        self.spans = spans;
        let keys = std::mem::take(&mut self.keys);
        for e in &keys {
            let Some(p) = place(e.pane) else { continue };
            let x = p.x + (e.col as f32 + 0.5) * cw;
            let y = p.y + (e.row as f32 + 0.5) * ch + self.offset(e.pane);
            let u = ((s.time - e.birth) / e.kind.duration()) as f32;
            self.typed(e, x, y, u.max(0.0), gain, keys.len());
        }
        self.keys = keys;
    }

    fn written(&mut self, e: &Span, left: f32, top: f32, u: f32, gain: f32, dots: bool) {
        let Area { cw, ch, .. } = self.area;
        let scale = ch / 24.0;
        let w = cw * e.len as f32;
        let fade = (1.0 - u) * (1.0 - u) * gain;
        let front = left + w * (1.0 - (1.0 - u) * (1.0 - u));
        self.bloom(front, top + ch * 0.64, ch, ch * 0.84, fade * 0.2, false);
        if e.len <= 2 {
            return;
        }
        let colors = self.colors();
        let baseline = top + ch * 0.91;
        self.bloom(
            front,
            baseline,
            w.min(2.0 * ch),
            3.0 * scale,
            fade * 0.7,
            false,
        );
        self.list.dot(front, baseline, 1.1 * scale, colors.0, fade);
        if dots {
            for i in 0..self.prefs.particles(2 + self.level() as u32) {
                let angle = 2.4 * i as f32 + (e.seed % 37) as f32;
                let x = front + cw * angle.cos() * u;
                let y = baseline - ch * u * (0.7 + 0.6 * angle.sin());
                self.list
                    .dot(x, y, scale, alternate(i, colors), fade * 0.83);
            }
        }
    }

    fn typed(&mut self, e: &Press, px: f32, py: f32, u: f32, gain: f32, together: usize) {
        let Area { w, cw, ch, .. } = self.area;
        let colors = self.colors();
        let scale = ch / 24.0;
        let p = 1.0 - (1.0 - u) * (1.0 - u);
        let fade = (1.0 - u) * gain;
        let level = self.level() as u32;
        let (reach, count) = match e.kind {
            Key::Erase => return self.bloom(px, py, cw * 1.5, ch * 0.7, fade * 0.3, true),
            Key::Submit => (3.6, 22 + 12 * level),
            Key::Paste => (2.4, 14 + 6 * level),
            Key::Tap => (1.42, 5 + 4 * level),
        };
        if e.kind != Key::Tap {
            // A pair of tapered neon strokes travels along the baseline.
            let y = py + ch * 0.44;
            for side in [-1.0, 1.0] {
                let alt = side < 0.0;
                let mut far = if alt { px } else { w - px };
                if e.kind == Key::Paste {
                    far = far.min(ch * 4.0);
                }
                let head = px + side * far * p;
                let tail = (far * p).min(6.0 * ch);
                for j in 0..18 {
                    let q = 1.0 - j as f32 / 18.0;
                    let x = head - side * tail * j as f32 / 18.0;
                    let color = if alt { colors.1 } else { colors.0 };
                    let end = [x - side * tail / 18.0, y];
                    self.list
                        .line([x, y], end, color, fade * q * q, scale * (0.6 + 1.2 * q));
                }
                self.bloom(
                    head - side * tail * 0.2,
                    y,
                    tail * 0.65,
                    ch * 0.33,
                    0.44 * fade,
                    alt,
                );
                self.bloom(head, y, ch * 0.65, ch * 0.5, 0.7 * fade, alt);
                self.list.dot(head, y, 1.55 * scale, 0xffffff, fade);
            }
            self.bloom(px, y, ch * 3.0, ch * 0.75, 0.44 * fade * fade, false);
        }
        let strength = fade / (1.0 + 0.13 * (together as f32 - 1.0));
        let reach = ch * reach * (0.7 + 0.32 * self.intensity());
        let scene = self.scene();
        for i in 0..self.prefs.particles(count) {
            let k = i as f32 * 2.39996 + (e.seed % 53) as f32 * 0.9;
            let d = reach * (0.68 + 0.32 * (3.0 * k).cos());
            let direction = if i % 2 == 1 { 1.0 } else { -1.0 };
            let position = |v: f32| {
                let ease = v * (2.0 - v);
                match scene {
                    0 => {
                        let theta = k + v * 1.65;
                        [
                            px + d * ease * theta.cos(),
                            py + d * ease * theta.sin() - v * ch * 0.45,
                        ]
                    }
                    1 => [px + d * ease * k.sin(), py - d * ease + ch * v * v * 0.72],
                    _ => [
                        px + direction * d * ease,
                        py + 0.28 * ch * (k + v * 5.0).sin() * ease,
                    ],
                }
            };
            let at = position(u);
            let before = position((u - if scene == 1 { 0.18 } else { 0.105 }).max(0.0));
            let color = alternate(i, colors);
            self.list
                .line(before, at, color, strength * 0.77, scale * 1.1);
            let r = scale * (0.75 + 0.65 * (1.0 - u));
            self.list.dot(at[0], at[1], r, color, strength);
            if i % 4 == 0 {
                self.bloom(at[0], at[1], ch * 0.31, ch * 0.31, strength * 0.55, true);
            }
        }
    }

    /// Light from the edges on Enter and clears, and a soft glow under the input line.
    fn neon(&mut self, s: &Scene) {
        let Area { w, h, cw, ch, .. } = self.area;
        if let Some(impact) = self.impact {
            let u = (s.time - impact) as f32 / if self.clearing { 0.5 } else { 0.38 };
            if u >= 1.0 {
                self.impact = None;
            } else {
                let u = u.max(0.0);
                let strength = if self.clearing { 0.5 } else { 0.32 };
                let a = (1.0 - u) * (1.0 - u) * strength * (0.7 + 0.3 * self.intensity());
                let r = ch * (1.6 + 2.6 * u);
                self.bloom(0.0, h * 0.5, r, h * 0.8, a, false);
                self.bloom(w, h * 0.5, r, h * 0.8, a, true);
                if self.clearing {
                    self.bloom(w * 0.5, 0.0, w * 0.7, r, a * 0.6, true);
                    self.bloom(w * 0.5, h, w * 0.7, r, a * 0.6, false);
                }
            }
        }
        if let Some((pane, col, row)) = s.caret.filter(|(_, col, _)| *col > 1)
            && let Some(view) = s.views.iter().find(|v| v.id == pane)
        {
            let typed = col as f32 * cw;
            let y = view.place.y + (row as f32 + 0.92) * ch + self.offset(pane);
            let (alpha, alt) = (0.05 + 0.13 * self.energy, self.scene() == 1);
            self.bloom(
                view.place.x + typed * 0.5,
                y,
                typed * 0.62 + ch,
                ch * 0.42,
                alpha,
                alt,
            );
        }
    }

    /// `letters.h` `letters`: letters pop in with a damped spring and fly out turning.
    fn letters(&mut self, s: &Scene) {
        let Area { cw, ch, .. } = self.area;
        let (level, blur) = (self.intensity(), self.prefs.factor(Id::Blur));
        let tile_h = tile(cw, ch)[1];
        let flights = std::mem::take(&mut self.flights);
        for f in &flights {
            let u = (s.time - f.start) as f32 / f.duration;
            let Some(view) = s.views.iter().find(|v| v.id == f.pane).filter(|_| u >= 0.0) else {
                continue;
            };
            let amount = (0.46 + level * 0.42) * f.motion;
            let px = view.place.x + (f.x as f32 + 0.5) * cw;
            let py = view.place.y + (f.y as f32 + 0.5) * ch + self.offset(f.pane);
            let last_row = f.y + 1 == view.place.rows as i32;
            let origin = self.slot_origin(f.slot);
            let list = &mut self.list;
            let mut sample = |v: f32, mut alpha: f32| {
                let q = 1.0 - v;
                let (zoom, dx, mut dy, rot);
                if f.leaving {
                    zoom = 1.0 + 0.16 * (v * 5.0).sin() - 0.46 * v * v;
                    dx = cw * (f.spin * 1.65 - 1.15) * v * amount;
                    dy = if f.y == 0 { ch } else { -ch } * (3.45 * v - 1.68 * v * v) * amount;
                    rot = (f.spin * 62.0 - 22.0) * v * amount;
                    alpha *= (1.0 - v * v) * (1.0 - v * v) * f.motion;
                } else {
                    // A damped landing. The squared envelope settles without speed.
                    let spring = q * q * (6.5 * v).cos();
                    zoom = 1.0 - 0.43 * amount * spring;
                    dx = cw * 0.28 * f.spin * q * q * q * amount;
                    dy = ch * amount * (0.36 * q * q * q * q + 0.14 * spring);
                    if last_row {
                        dy = -dy;
                    }
                    rot = f.spin * 8.0 * spring * amount;
                    alpha *= 1.0 - 0.45 * f.motion * (1.0 - v * 5.0).max(0.0);
                }
                // The letter turns around its first cell; a wide one's middle lies beside that.
                let [cos, sin] = turn(rot);
                let beside = (f.width - 1.0) * 0.5 * cw * zoom;
                let half = [(f.width * cw * 0.5 + 2.0) * zoom, tile_h * 0.5 * zoom];
                let at = [px + dx + beside * cos, py + dy + beside * sin];
                let quad = list.push(Kind::Letter, at, half, 0xffffff, alpha);
                quad.turn = [cos, sin];
                quad.uv = [origin[0] - 2.0, origin[1] - 2.0, f.width * cw + 4.0, tile_h];
            };
            let cutoff = if f.leaving { 0.87 } else { 0.48 };
            if blur > 0.0 && f.motion > 0.35 && u < cutoff {
                let exposure = 0.012 * blur / f.duration;
                let strength = f.motion * (1.0 - u / cutoff);
                for j in [3.0, 2.0, 1.0] {
                    let before = u - exposure * j / 3.0;
                    if before > 0.0 {
                        sample(before, strength * (0.22 - 0.045 * j));
                    }
                }
            }
            sample(u, 1.0);
            if f.leaving && f.motion > 0.6 {
                self.exit_sparks(px, py, u, f.spin, false);
            }
        }
        self.flights = flights;
    }

    fn selection(&mut self, s: &Scene) {
        let Some((pane, from, to)) = s.selection else {
            return;
        };
        let Some(view) = s.views.iter().find(|v| v.id == pane) else {
            return;
        };
        let Area { cw, ch, .. } = self.area;
        let Place { x, y, cols, .. } = view.place;
        for row in from / cols..=to / cols {
            let start = if row == from / cols { from % cols } else { 0 };
            let end = if row == to / cols {
                to % cols + 1
            } else {
                cols
            };
            let (left, top) = (x + start as f32 * cw, y + row as f32 * ch);
            self.list
                .rect(left, top, (end - start) as f32 * cw, ch, 0x699eff, 0.38);
        }
    }

    /// `main.cpp` `paint`: the cursor glides to its cell with a trail of light.
    fn cursor(&mut self, s: &Scene) {
        let Area { w, h, cw, ch, .. } = self.area;
        self.cursor_moving = false;
        let caret = s
            .caret
            .and_then(|(pane, col, row)| Some((s.views.iter().find(|v| v.id == pane)?, col, row)));
        let mut offset = 0.0;
        let target = if self.demo {
            let t = s.time as f32;
            [
                w * (0.5 + 0.37 * (t * 3.8).sin()),
                h * (0.54 + 0.22 * (t * 5.7).sin()),
            ]
        } else if let Some((view, col, row)) = caret {
            offset = self.offset(view.id);
            [
                view.place.x + col as f32 * cw,
                view.place.y + row as f32 * ch,
            ]
        } else {
            self.cursor = None;
            return;
        };
        let far = |[x, y]: [f32; 2]| (x - target[0]).hypot(y - target[1]) > w * 0.55;
        let old = match self.cursor {
            Some(at) if self.on && !self.fading() && !far(at) => at,
            _ => target,
        };
        let ease = 1.0 - (-s.dt * 72.0).exp();
        let mut at = [
            old[0] + (target[0] - old[0]) * ease,
            old[1] + (target[1] - old[1]) * ease,
        ];
        if (target[0] - at[0]).hypot(target[1] - at[1]) < 0.2 {
            at = target;
        } else {
            self.cursor_moving = true;
        }
        self.cursor = Some(at);
        let rate = 0.018 / s.dt.max(0.0001);
        let (dx, dy) = ((old[0] - at[0]) * rate, (old[1] - at[1]) * rate);
        let cap = (dx.hypot(dy) / (cw * 9.0)).max(1.0);
        let (dx, dy) = (dx / cap, dy / cap);
        let bar = if self.demo {
            cw
        } else {
            (cw / 4.0).floor().max(2.0)
        };
        if self.on {
            let speed = (dx.hypot(dy) / cw).min(1.0);
            let (cx, cy) = (at[0] + bar * 0.5, at[1] + offset + ch * 0.5);
            if speed > 0.03 {
                for i in (1..=12).rev() {
                    let f = i as f32 / 12.0;
                    let ry = ch * (0.76 - 0.48 * f);
                    let alpha = speed * 0.21 * (1.0 - f);
                    self.bloom(cx + dx * f, cy + dy * f, cw * 0.74, ry, alpha, i > 6);
                }
            }
            let breath = 0.045 * (self.phase * 4.0).sin() as f32;
            let alpha = 0.19 + 0.085 * self.energy + breath;
            self.bloom(cx, cy, ch * 0.94, ch * 1.16, alpha, false);
        }
        let accent = self.colors().0;
        self.list.rect(at[0], at[1] + offset, bar, ch, accent, 1.0);
    }

    /// Light on the tab strip and the footer, drawn over them. `tab` is the active tab and
    /// `footer` the top of the footer, in window pixels. Returns where these quads start.
    pub fn chrome(
        &mut self,
        [w, h]: [f32; 2],
        tab: Option<[f32; 4]>,
        footer: Option<f32>,
        graph: &[f32],
    ) -> usize {
        let start = self.list.quads.len();
        let s = self.area.scale;
        self.list.shift = [0.0; 2];
        if let Some([x, y, tw, th]) = tab {
            let (accent, bottom) = (self.colors().0, y + th);
            self.list.clip_to(x, y, tw, th);
            self.bloom(x + tw * 0.5, bottom - s, tw * 0.55, 7.0 * s, 0.55, false);
            self.list.rect(
                x + 9.0 * s,
                bottom - 2.0 * s,
                tw - 18.0 * s,
                2.0 * s,
                accent,
                1.0,
            );
        }
        let Some(top) = footer else { return start };
        self.list.clip_to(0.0, top, w, h - top);
        let base = top + (h - top) * 0.5 + 9.0 * s;
        for (i, v) in graph.iter().enumerate() {
            // One refresh interval sits low; a dropped frame reaches full height.
            let tall = (3.0 + v * 24.0) * s;
            let color = if *v > 0.6 { PINK } else { AQUA };
            let x = w - (238.0 - i as f32 * 3.0) * s;
            self.list.rect(
                x,
                base - tall,
                1.7 * s,
                tall,
                color,
                0.36 + 0.018 * i as f32,
            );
        }
        if self.on {
            let center = w * (0.5 + 0.46 * (self.phase * 0.64).sin() as f32);
            for i in -36..=36 {
                let color = if i < 0 { PINK } else { AQUA };
                let alpha = 0.82 * (-(i * i) as f32 * 0.004).exp();
                let x = center + i as f32 * 4.0 * s;
                self.list
                    .rect(x, top, 4.0 * s, s.round().max(1.0), color, alpha);
            }
        }
        start
    }
}
