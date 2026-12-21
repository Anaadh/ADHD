use super::*;
use serde::{Deserialize, Serialize};
use ui::*;
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub values: [u16; 5],
    pub level: usize,
    pub scene: usize,
    pub visual: bool,
    pub audio: bool,
    pub shake: bool,
    pub sync: bool,
    pub corner: usize,
    pub size: [u16; 2],
    pub wrap: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            values: [100, 100, 100, 50, 100],
            level: 1,
            scene: 0,
            visual: true,
            audio: true,
            shake: true,
            sync: true,
            corner: 3,
            size: [34, 26],
            wrap: false,
        }
    }
}
struct Letter {
    at: Instant,
    x: f32,
    y: f32,
    c: Cell,
    out: bool,
}
pub struct Effects {
    pub cfg: Config,
    pub prev: Vec<Vec<Cell>>,
    letters: Vec<Letter>,
    start: Instant,
    impact: Instant,
    duration: f32,
    pub beat: f32,
    pub panel: bool,
    pub demo: bool,
    slider: usize,
    audio: media::Sound,
}
impl Effects {
    pub fn new() -> Self {
        let mut cfg: Config = std::fs::read(data_dir().join("settings.json"))
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        cfg.level %= 3;
        cfg.scene %= 3;
        cfg.corner %= 4;
        for (i, v) in cfg.values.iter_mut().enumerate() {
            *v = (*v).min(if i == 3 { 100 } else { 200 });
        }
        Self {
            cfg,
            prev: vec![],
            letters: vec![],
            start: Instant::now(),
            impact: Instant::now(),
            duration: 0.,
            beat: 0.,
            panel: false,
            demo: false,
            slider: 0,
            audio: Default::default(),
        }
    }
    pub fn save(&self) {
        if let Err(e) = notes::save(
            &data_dir().join("settings.json"),
            &serde_json::to_vec_pretty(&self.cfg).unwrap(),
        ) {
            eprintln!("Settings: {e}")
        }
    }
    pub fn accent(&self) -> Rgb {
        [[56, 244, 239], [255, 97, 184], [255, 174, 114]][self.cfg.scene]
    }
    pub fn light(&self) -> f32 {
        if self.cfg.visual { self.factor(4) } else { 0. }
    }
    fn factor(&self, i: usize) -> f32 {
        self.cfg.values[i] as f32 / 100.
    }
    fn strength(&self) -> f32 {
        [0.55, 1., 1.55][self.cfg.level]
    }
    pub fn reset(&mut self) {
        self.prev.clear();
        self.letters.clear();
    }
    pub fn toggle(&mut self, n: u8) {
        let c = &mut self.cfg;
        match n {
            6 => {
                c.level = (c.level + 1) % 3;
                c.visual = true
            }
            7 => {
                c.scene = (c.scene + 1) % 3;
                c.visual = true
            }
            8 => {
                c.visual = !c.visual;
                self.reset()
            }
            9 => self.demo = !self.demo,
            10 => c.audio = !c.audio,
            _ => return,
        }
        self.save();
    }
    pub fn hit(&mut self, k: usize) {
        if self.cfg.audio {
            self.audio.play(k, self.factor(3))
        }
        if k != 0 && k != 3 {
            self.impact = Instant::now();
            self.duration = match k {
                1 => 0.155,
                2 => 0.09,
                _ => 0.22,
            };
        }
    }
    pub fn diff(&mut self, cells: &[Vec<Cell>]) {
        if self.cfg.visual && !self.prev.is_empty() {
            let mut edits = vec![];
            let mut erased = 0;
            for (y, (new, old)) in cells.iter().zip(&self.prev).enumerate() {
                for (x, (a, b)) in new.iter().zip(old).enumerate() {
                    if a.text == b.text {
                        continue;
                    }
                    let out = a.text.trim().is_empty();
                    if out {
                        erased += 1;
                    }
                    if edits.len() < 225 {
                        edits.push(Letter {
                            at: Instant::now(),
                            x: x as f32,
                            y: y as f32,
                            c: if out { b } else { a }.clone(),
                            out,
                        })
                    }
                }
            }
            if erased > 48
                && cells
                    .iter()
                    .flatten()
                    .filter(|c| !c.text.trim().is_empty())
                    .count()
                    < 40
            {
                self.hit(4);
            }
            if edits.len() <= 80 || erased > 48 && self.pulse() > 0. {
                self.letters.extend(edits.into_iter().take(128));
            }
            self.letters.drain(..self.letters.len().saturating_sub(160));
        }
    }
    pub fn tick(&mut self) -> bool {
        self.letters.retain(|l| l.at.elapsed().as_secs_f32() < 0.32);
        self.beat *= 0.88;
        self.cfg.visual || self.demo
    }
    fn pulse(&self) -> f32 {
        (1. - self.impact.elapsed().as_secs_f32() / self.duration.max(0.001)).max(0.)
    }
    pub fn shift(&self) -> (f32, f32) {
        if !self.cfg.shake || !self.cfg.visual {
            return (0., 0.);
        }
        let p = self.factor(0) * self.strength() * (self.pulse() * 5. + self.beat * 1.8);
        let t = self.start.elapsed().as_secs_f32() * 112.;
        (p * t.sin(), p * (t * 1.4).cos())
    }
    pub fn draw(&self, s: &State, mut area: El) -> El {
        let (cw, ch, _) = s.cell();
        let (w, h) = s.area;
        let t = self.start.elapsed().as_secs_f32();
        let cursor = if self.demo {
            Some((
                w * (0.48 + 0.42 * t.sin()),
                h * (0.45 + 0.36 * (1.7 * t).sin()),
            ))
        } else {
            s.caret.map(|(x, y)| (x as f32 * cw, y as f32 * ch))
        };
        let a = color(self.accent());
        let light = self.light();
        if let Some((x, y)) = cursor {
            if light > 0. {
                for r in [4., 10., 18.] {
                    area = area.child(
                        el().absolute(x - r, y - r * 0.4)
                            .size(2. * r, ch + r * 0.8)
                            .radius(r)
                            .fill(a.alpha(light * 0.06)),
                    );
                }
            }
            area = area.child(el().absolute(x, y).size((cw / 4.).max(2.), ch).fill(a));
        }
        if !self.cfg.visual {
            return area;
        }
        let pulse = self.pulse();
        for x in [-PAD, w + PAD - 3.] {
            area = area.child(el().absolute(x, 0.).size(3., h).fill(
                a.alpha((light * (0.08 + 0.04 * t.sin() + pulse * 0.7 + self.beat * 0.6)).min(1.)),
            ));
        }
        if let Some((x, y)) = cursor {
            area = area.child(
                el().absolute(0., y + ch)
                    .size(w, 2.)
                    .fill(a.alpha(light * (0.04 + self.beat * 0.09))),
            );
            if pulse > 0. {
                for sign in [-1., 1.] {
                    area = area.child(
                        el().absolute(x + sign * (1. - pulse) * 200. - 38., y + ch)
                            .size(76., 2.)
                            .fill(a.alpha((pulse * light).min(1.))),
                    );
                }
            }
        }
        for (i, l) in self.letters.iter().enumerate() {
            let age = l.at.elapsed().as_secs_f32();
            let p = age / 0.12;
            let x = l.x * cw;
            let y = l.y * ch;
            if p < 1. {
                let off = if l.out {
                    -p * ch * 0.8
                } else {
                    (1. - p) * (p * 5.).cos() * ch * 0.48
                };
                if !l.out {
                    area = area.child(
                        el().absolute(x, y)
                            .size(cw * l.c.width as f32, ch)
                            .fill(color(l.c.bg)),
                    );
                }
                for j in (0..3).rev() {
                    let alpha = if j == 0 { 1. } else { self.factor(2) * 0.13 };
                    area = area.child(
                        text(l.c.text.clone())
                            .font(s.style())
                            .absolute(x, y + off * (1. + 0.45 * j as f32))
                            .rotate(if l.out { p * 0.38 } else { 0. })
                            .color(color(l.c.fg).alpha(alpha * if l.out { 1. - p } else { 1. })),
                    );
                }
            }
            let f = age / 0.32;
            if i < 28 {
                for j in 0..((if l.out { 6. } else { 4. }) * self.factor(1) * self.strength())
                    .round() as usize
                {
                    let q = j as f32 * 2.4 + x + f * 3.;
                    let (dx, dy) = match self.cfg.scene {
                        0 => (q.cos() * 34. * f, q.sin() * 26. * f - 22. * f),
                        1 => (q.sin() * 14., f * 55. - 14.),
                        _ => (48. * f - 10., (q + f * 5.).sin() * 13.),
                    };
                    area = area.child(
                        el().absolute(x + cw / 2. + dx, y + dy + ch / 2.)
                            .size(2., if self.cfg.scene == 1 { 6. } else { 2. })
                            .radius(1.)
                            .fill(if j % 2 == 0 { a } else { color(CYAN) }.alpha(1. - f)),
                    );
                }
            }
        }
        area
    }
    fn set(&mut self, i: usize, v: i32) {
        self.slider = i;
        self.cfg.values[i] = v.clamp(0, if i == 3 { 100 } else { 200 }) as u16;
        self.save();
    }
    pub fn key(&mut self, k: &Key) -> bool {
        let i = self.slider;
        match k {
            Key::Escape => self.panel = false,
            Key::Up => self.slider = (i + 4) % 5,
            Key::Down => self.slider = (i + 1) % 5,
            Key::Left | Key::Right => self.set(
                i,
                self.cfg.values[i] as i32 + if matches!(k, Key::Left) { -5 } else { 5 },
            ),
            Key::Enter => self.hit(1),
            _ => return false,
        }
        true
    }
    pub fn settings(&self, w: f32, h: f32) -> El {
        let width = (w - 24.).min(420.);
        let mut panel = col()
            .absolute((w - width) / 2., ((h - 340.) / 2.).max(0.))
            .w(width)
            .padding(20.)
            .radius(14.)
            .gap(13.)
            .fill(color(BAR))
            .border(1., color(LIT))
            .child(
                row()
                    .center_y()
                    .child(label("EFFECT SETTINGS", CYAN).grow(1.))
                    .child(btn("Preview", true, |s, _| s.fx.hit(1)))
                    .child(btn("×", false, |s, _| s.fx.panel = false)),
            );
        for (i, name) in [
            "Screen shake",
            "Particles",
            "Motion blur",
            "SFX volume",
            "Glow",
        ]
        .into_iter()
        .enumerate()
        {
            let max = if i == 3 { 100. } else { 200. };
            let v = self.cfg.values[i];
            let mut r = row()
                .center_y()
                .child(label(name, if self.slider == i { ACCENT } else { DIM }).grow(1.));
            if i == 0 {
                r = r.child(btn(
                    if self.cfg.shake { "On" } else { "Off" },
                    self.cfg.shake,
                    |s, _| {
                        s.fx.cfg.shake = !s.fx.cfg.shake;
                        s.fx.save()
                    },
                ));
            }
            panel = panel.child(r.child(label(format!("  {v}%"), CYAN))).child(
                el().key(format!("slider{i}"))
                    .h(12.)
                    .w_full()
                    .radius(5.)
                    .fill(color(LIT))
                    .child(
                        el().size((width - 42.) * v as f32 / max, 12.)
                            .radius(5.)
                            .fill(color(self.accent())),
                    )
                    .on_drag(move |s: &mut State, d, _| {
                        s.fx.set(i, (d.x / d.w * max).round() as i32)
                    }),
            );
        }
        panel
    }
}
impl Effects {
    // Same xterm rainbow, plasma function and 500 ms fade as splash.h.
    pub fn splash(&self, s: &State) -> Option<El> {
        let age = self.start.elapsed().as_secs_f32();
        if !self.cfg.visual || age >= 0.5 || s.sample.is_some() || s.bench {
            return None;
        }
        const LOGO: [&str; 5] = [
            r"    _    ____  _   _ ____  ",
            r"   / \  |  _ \| | | |  _ \ ",
            r"  / _ \ | | | | |_| | | | |",
            r" / ___ \| |_| |  _  | |_| |",
            r"/_/   \_\____/|_| |_|____/ ",
        ];
        let colors = [
            196, 202, 208, 214, 220, 226, 190, 154, 118, 82, 46, 47, 48, 49, 50, 51, 45, 39, 33,
            27, 21, 57, 93, 129, 165, 201, 200, 199, 198, 197,
        ];
        let (cw, ch, _) = s.cell();
        let cols = (s.width / cw) as usize;
        let rows = (s.height / ch) as usize;
        let mut lines = Vec::new();
        let t = age * 4. + 1.7;
        let alpha = ((0.5 - age) / 0.15).min(1.);
        for j in 0..rows {
            let mut line = String::new();
            let mut spans = vec![];
            for i in 0..cols {
                let x = i as f32;
                let y = j as f32;
                let logo = LOGO
                    .get((j + 2).wrapping_sub(rows / 2))
                    .and_then(|r| r.as_bytes().get((i + 13).wrapping_sub(cols / 2)))
                    .filter(|c| **c != b' ');
                let (c, index) = if let Some(&c) = logo {
                    (c, (age * 30.) as usize + i)
                } else {
                    let n = ((x / 6. + t).sin()
                        + (y / 3. + t * 0.7).sin()
                        + ((x + y) / 8. + t * 1.3).sin()
                        + ((x * x / 4. + y * y).sqrt() / 3. - t).sin()
                        + 4.)
                        / 8.;
                    (
                        b" .:-=+*#%@"[(n * 9.) as usize],
                        (n * 29. + age * 18.) as usize,
                    )
                };
                line.push(c as char);
                spans.push(
                    rune::Span::new(i, i + 1)
                        .weight(if logo.is_some() { 700. } else { 400. })
                        .color(color(s.palette[colors[index % 30]]).alpha(alpha)),
                );
            }
            lines.push(Rc::new(GridRow::new(line, spans, s.style())));
        }
        Some(
            el().absolute(0., 0.)
                .size(s.width, s.height)
                .fill(color([5, 3, 12]).alpha(alpha))
                .child(grid(cols as u16, cw, ch, lines)),
        )
    }
}

impl Effects {
    // Background uses one Rune shape, keeping hundreds of moving stars out of layout.
    pub fn sky(&self, w: f32, h: f32) -> El {
        let mut shape = rune::Shape::new();
        let t = self.start.elapsed().as_secs_f32();
        let c = color(self.accent());
        let b = color([[255, 86, 178], [82, 232, 255], [255, 80, 158]][self.cfg.scene]);
        let wave = |u: f32, j: f32| {
            h * (0.82
                + (0.04 + 0.05 * self.beat) * (u * 9. - t * 1.7 + j * 0.14).sin()
                + 0.04 * (u * 15. + t * 2.3 + j * 0.21).sin())
        };
        let mut seed = 1337u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as f32 / u32::MAX as f32
        };
        for _ in 0..(150. * self.factor(1)) as usize {
            let (u, v, r, angle) = (rnd(), rnd(), rnd(), rnd() * std::f32::consts::TAU);
            let shimmer = 0.5 + 0.5 * (t * (1.5 + r) + angle).sin();
            let x = u * w;
            let y = v * h;
            shape = match self.cfg.scene {
                0 => shape.rect(
                    [
                        x + 28. * (t * 0.38 + angle).sin(),
                        y + 20. * (t * 0.6 + 7. * v).cos(),
                        1. + r,
                        1. + r,
                    ],
                    if u < 0.5 { c } else { b }
                        .alpha(0.045 + (0.26 + 0.16 * self.beat) * shimmer * r),
                ),
                1 => {
                    let y = (y + t * (95. + 235. * r)) % (h + 64.) - 32.;
                    let len = 6. + 25. * r;
                    shape.line(
                        [x, y],
                        [x + len * 0.15, y - len],
                        1.,
                        rune::LineCap::Round,
                        c.alpha(0.022 + 0.095 * r),
                    )
                }
                _ => shape.rect(
                    [
                        x,
                        wave(u, 0.) + (v - 0.5) * h * 0.25 * shimmer,
                        1. + r,
                        1. + r,
                    ],
                    c.alpha(0.09 + 0.23 * shimmer),
                ),
            }
        }
        if self.cfg.scene == 2 {
            for j in 0..5 {
                let points = (0..=160)
                    .map(|i| {
                        let u = i as f32 / 160.;
                        [u * w, wave(u, j as f32)]
                    })
                    .collect::<Vec<_>>();
                shape = shape.stroke(
                    points,
                    1.,
                    if j == 0 { c.alpha(0.21) } else { b.alpha(0.08) },
                );
            }
        }
        for (x, ink, sign) in [(1., c, 1.), (w - 3., b, -1.)] {
            let y = h * (0.5 + 0.47 * sign * (t * 0.88).sin());
            for j in -25..=25 {
                let j = j as f32;
                shape = shape.rect(
                    [x, y + j * 4., 2., 4.],
                    ink.alpha((self.light() * 0.75 * (-j * j * 0.008).exp()).min(1.)),
                );
            }
        }
        el().absolute(0., 0.)
            .size(w, h)
            .clip_rounded(0.)
            .shape(shape)
    }
}
