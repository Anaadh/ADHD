//! The effect settings, `panel.h`: five sliders and a switch that apply while they move.

use rune::{Color, Cursor, Drag, El, Key, LineCap, Phase, Shape, TextStyle, Tx, el, row, text};

use crate::fx::{Key as Touch, rgb};
use crate::screen::color;
use crate::settings::{DEFAULTS, Id, LIMITS, SLIDERS};
use crate::view::{BOX_EDGE, BOX_FILL, label};
use crate::{FOOT, MONO, State};

const W: f32 = 368.0;
const H: f32 = 479.0;
const LEFT: f32 = 26.0;
const RIGHT: f32 = W - 26.0;

const WHITE: u32 = 0xf7f3ff;
const DIM: u32 = 0xb4a6d1;
const MINT: u32 = 0x53f7e8;
const PINK: u32 = 0xff72b9;
const COLORS: [u32; 5] = [PINK, 0xffb782, 0xb69aff, MINT, 0xffe27a];
const LABELS: [&str; 5] = [
    "Screen shake",
    "Particle amount",
    "Motion blur",
    "SFX volume",
    "Glow",
];

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    focus: usize,
    drag: Option<usize>,
}

impl Panel {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.drag = None;
    }
}

impl State {
    /// `main.cpp` `panelKey`. Keys the panel does not use go on to the shell.
    pub fn panel_key(&mut self, key: &Key) -> bool {
        let n = SLIDERS.len();
        match key {
            Key::Escape => self.panel.open = false,
            Key::Up => self.panel.focus = (self.panel.focus + n - 1) % n,
            Key::Down => self.panel.focus = (self.panel.focus + 1) % n,
            Key::Left | Key::Right => {
                let id = SLIDERS[self.panel.focus];
                let step = if *key == Key::Left { -5 } else { 5 };
                self.set(id, self.fx.prefs.get(id) as i32 + step, true);
            }
            Key::Enter => self.touch(Touch::Submit),
            _ => return false,
        }
        true
    }

    fn reset_defaults(&mut self) {
        for id in SLIDERS.into_iter().chain([Id::ShakeOn]) {
            self.set(id, DEFAULTS[id as usize] as i32, false);
        }
        self.fx.prefs.save();
    }

    fn slide(&mut self, i: usize, d: &Drag) {
        let id = SLIDERS[i];
        // The hit area is wider than the track by 11 points on each side.
        let part = ((d.x - 11.0) / (RIGHT - LEFT)).clamp(0.0, 1.0);
        self.panel.focus = i;
        self.panel.drag = (d.phase != Phase::Up).then_some(i);
        self.set(
            id,
            (part * LIMITS[id as usize] as f32).round() as i32,
            d.phase == Phase::Up,
        );
    }
}

fn hex(c: u32) -> Color {
    color(rgb(c))
}

fn mono() -> TextStyle {
    TextStyle::new(11.5, 400.0).family(rune::Family::intern(MONO))
}

fn write(content: impl Into<String>, x: f32, y: f32, c: u32, font: TextStyle) -> El {
    row()
        .absolute(x, y)
        .h(24.0)
        .center_y()
        .child(text(content.into()).font(font).color(hex(c)).nowrap())
}

fn bar(x: f32, y: f32, w: f32, h: f32, radius: f32, fill: Color) -> El {
    el().absolute(x, y).size(w, h).radius(radius).fill(fill)
}

fn dot(x: f32, y: f32, r: f32, fill: Color) -> El {
    bar(x - r, y - r, r * 2.0, r * 2.0, r, fill)
}

pub fn view(s: &State) -> El {
    let (w, h) = s.area;
    let prefs = &s.fx.prefs;
    let x = (w - W - 16.0).max(6.0).round();
    let y = (h - FOOT - H - 10.0).max(6.0).round();
    let status = if prefs.failed {
        "Save failed  \u{b7}  check settings.ini"
    } else if s.panel.drag.is_some() {
        "Release to save"
    } else if !s.fx.on {
        "Visual FX off  \u{b7}  F8 to enable"
    } else {
        "Changes save automatically"
    };
    let cross = Shape::new()
        .line([10.0, 10.0], [20.0, 20.0], 1.5, LineCap::Round, hex(WHITE))
        .line([10.0, 20.0], [20.0, 10.0], 1.5, LineCap::Round, hex(WHITE));
    let mut panel = el()
        .key("panel")
        .absolute(x, y)
        .size(W, H)
        .radius(16.0)
        .border(1.0, color(BOX_EDGE))
        .fill(color(BOX_FILL))
        .shadow(4.0, 30.0, hex(0x050314).alpha(0.6))
        .cursor(Cursor::Default)
        .hit()
        .on_background_press(|_: &mut State| {})
        .child(bar(24.0, 22.0, 4.0, 17.0, 2.0, hex(PINK)))
        .child(write("Effect settings", 38.0, 18.0, WHITE, label(13.0)))
        .child(write(
            status,
            LEFT,
            44.0,
            if prefs.failed { PINK } else { DIM },
            mono(),
        ))
        .child(
            bar(W - 48.0, 15.0, 30.0, 30.0, 8.0, hex(0x30254b))
                .key("panel-close")
                .hover_fill(hex(0x554172))
                .label("Close settings")
                .shape(cross)
                .on_press(|s: &mut State| s.panel.open = false),
        );
    let shake = prefs.on(Id::ShakeOn);
    panel = panel
        .child(
            bar(
                150.0,
                84.0,
                38.0,
                20.0,
                10.0,
                hex(if shake { PINK } else { 0x44385e }),
            )
            .key("shake-switch")
            .label("Screen shake on")
            .on_press(|s: &mut State| s.set(Id::ShakeOn, !s.fx.prefs.on(Id::ShakeOn) as i32, true))
            .child(dot(if shake { 28.0 } else { 10.0 }, 10.0, 7.0, hex(WHITE))),
        )
        .child(write(
            if shake { "On" } else { "Off" },
            196.0,
            82.0,
            if shake { WHITE } else { DIM },
            mono(),
        ));
    for (i, id) in SLIDERS.into_iter().enumerate() {
        let cy = 118.0 + i as f32 * 65.0;
        let v = prefs.get(id);
        let knob = LEFT + (RIGHT - LEFT) * v as f32 / LIMITS[id as usize] as f32;
        let c = if i == 0 && !shake { DIM } else { COLORS[i] };
        panel = panel
            .child(write(LABELS[i], LEFT, cy - 36.0, WHITE, label(13.0)))
            .child(write(format!("{v:3}%"), RIGHT - 28.0, cy - 36.0, c, mono()))
            .child(bar(LEFT, cy - 2.5, RIGHT - LEFT, 5.0, 2.5, hex(0x44385e)))
            .child(bar(LEFT, cy - 2.5, knob - LEFT, 5.0, 2.5, hex(c)));
        if id == Id::Volume {
            if !s.sound.enabled() || v == 0 {
                let why = if s.sound.available() {
                    "Muted"
                } else {
                    "No audio"
                };
                panel = panel.child(write(why, 126.0, cy - 36.0, DIM, mono()));
            }
        } else {
            // The middle is 100%.
            panel = panel.child(bar(
                W * 0.5 - 1.0,
                cy - 5.0,
                2.0,
                10.0,
                1.0,
                hex(WHITE).alpha(0.47),
            ));
        }
        if s.panel.focus == i || s.panel.drag == Some(i) {
            panel = panel.child(dot(knob, cy, 12.0, hex(c).alpha(0.19)));
        }
        panel = panel
            .child(dot(knob, cy, 7.0, hex(c)))
            .child(dot(knob, cy, 3.6, hex(WHITE)))
            .child(
                el().key(format!("slider-{i}"))
                    .absolute(LEFT - 11.0, cy - 17.0)
                    .size(RIGHT - LEFT + 22.0, 34.0)
                    .cursor(Cursor::Pointer)
                    .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
                        tx.instant();
                        s.slide(i, d);
                    }),
            );
    }
    let button = |name: &'static str, x: f32, w: f32, fill: u32, hover: u32, ink: u32| {
        row()
            .key(name)
            .absolute(x, H - 56.0)
            .size(w, 36.0)
            .center()
            .radius(8.0)
            .fill(hex(fill))
            .hover_fill(hex(hover))
            .child(text(name).font(label(13.0)).color(hex(ink)).nowrap())
    };
    panel = panel
        .child(bar(LEFT, H - 73.0, RIGHT - LEFT, 1.0, 0.0, hex(0x403554)))
        .child(
            button("Reset defaults", LEFT, 112.0, 0x30254b, 0x49365e, WHITE)
                .on_press(|s: &mut State| s.reset_defaults()),
        )
        .child(
            button(
                "Preview  \u{21b5}",
                W - 148.0,
                122.0,
                MINT,
                0x98fff7,
                0x17122e,
            )
            .on_press(|s: &mut State| s.touch(Touch::Submit)),
        );
    // A click beside the panel closes it.
    el().key("panel-outside")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .cursor(Cursor::Default)
        .on_background_press(|s: &mut State| s.panel.open = false)
        .child(panel)
}
