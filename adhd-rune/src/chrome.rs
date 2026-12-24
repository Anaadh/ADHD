//! The tab strip in the title bar and the footer, `bar.h`. Their moving light is drawn by the
//! effects, over these.

use rune::{Color, Cursor, El, LineCap, Shape, TextStyle, Tx, el, row, text};

use crate::fx::{ACCENTS, LEVELS, SCENES, rgb};
use crate::layout::{Layout, PaneId, Rect};
use crate::music::Command;
use crate::screen::color;
use crate::settings::Id;
use crate::view::label;
use crate::{MONO, State};

/// `graphics.h`: the heights of the tab strip and the footer, in points.
pub const HEAD: f32 = 34.0;
pub const FOOT: f32 = 60.0;

const BAR: u32 = 0x19132f;
const LINE: u32 = 0x37254f;
const TEXT: u32 = 0xf5f0ff;
const DIM: u32 = 0xb0a2cc;
const FAINT: u32 = 0x8f82ad;
const AQUA: u32 = 0x52f6ec;
const PINK: u32 = 0xff5bad;

pub struct Tab {
    /// What agents call it.
    pub id: u32,
    pub layout: Layout,
    /// A name the user or an agent gave it, instead of the program's title.
    pub name: Option<String>,
    pub unread: bool,
}

impl Tab {
    pub fn new(id: u32, pane: PaneId) -> Tab {
        Tab {
            id,
            layout: Layout::new(pane),
            name: None,
            unread: false,
        }
    }
}

/// Frame times, for the footer's numbers and its graph.
pub struct Meter {
    times: [f32; 35],
    head: usize,
    since_mark: f64,
    /// The usual time between frames.
    pace: f64,
    frames: u32,
    sampled: f64,
    pub fps: f32,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter {
            times: [0.0; 35],
            head: 0,
            since_mark: 0.0,
            pace: 0.0,
            frames: 0,
            sampled: 0.0,
            fps: 0.0,
        }
    }
}

impl Meter {
    /// Counts a drawn frame.
    pub fn frame(&mut self, dt: f64) {
        self.frames += 1;
        // The window rests between keys when the effects are off; that is no slow frame.
        if dt <= 0.0 || dt > 0.25 {
            return;
        }
        self.pace = if self.pace == 0.0 {
            dt
        } else {
            self.pace + (dt - self.pace) * 0.05
        };
        self.since_mark += dt;
        if self.since_mark >= 0.045 {
            // A usual frame sits low; a dropped one reaches full height.
            self.times[self.head] = (((dt / self.pace) as f32 - 0.85) * 0.9).clamp(0.08, 1.0);
            self.head = (self.head + 1) % self.times.len();
            self.since_mark = 0.0;
        }
    }

    /// Works out the frame rate twice a second. Returns whether the number shown changes.
    pub fn sample(&mut self, t: f64) -> bool {
        let passed = t - self.sampled;
        if passed < 0.5 {
            return false;
        }
        let fps = (self.frames as f64 / passed) as f32;
        let fps = if passed < 1.0 { fps } else { 0.0 };
        let changed = fps.round() != self.fps.round();
        (self.fps, self.frames, self.sampled) = (fps, 0, t);
        changed
    }

    /// The graph, oldest first.
    pub fn history(&self) -> [f32; 35] {
        std::array::from_fn(|i| self.times[(self.head + i) % self.times.len()])
    }
}

/// `bar.h` `drawTabs`: where each tab is. Tabs that do not fit have no place.
pub fn tab_rects(s: &State) -> Vec<Rect> {
    let (leading, trailing) = s.insets.get();
    let (start, limit) = (leading + 10.0, s.area.0 - trailing - mini_width(s) - 46.0);
    let w = ((limit - start) / s.tabs.len() as f32 - 4.0).clamp(84.0, 200.0);
    (0..s.tabs.len())
        .map(|i| Rect {
            x: start + i as f32 * (w + 4.0),
            y: 4.0,
            w,
            h: HEAD - 8.0,
        })
        .take_while(|r| r.x + r.w <= limit)
        .collect()
}

fn hex(c: u32) -> Color {
    color(rgb(c))
}

/// Small figures in the terminal's font.
fn mono() -> TextStyle {
    TextStyle::new(11.5, 400.0).family(rune::Family::intern(MONO))
}

/// A line of text in a box of its own, cut at the right edge.
fn line(content: String, [x, y, w, h]: [f32; 4], font: TextStyle, c: u32) -> El {
    row()
        .absolute(x, y)
        .size(w, h)
        .center_y()
        .child(text(content).font(font).color(hex(c)).truncate())
}

fn cross(c: u32) -> Shape {
    let c = hex(c);
    Shape::new()
        .line([6.0, 9.0], [14.0, 17.0], 1.4, LineCap::Round, c)
        .line([6.0, 17.0], [14.0, 9.0], 1.4, LineCap::Round, c)
}

pub fn tabs(s: &State) -> El {
    let accent = ACCENTS[s.fx.scene()];
    let mut strip = el()
        .key("tabs")
        .absolute(0.0, 0.0)
        .size(s.area.0, HEAD)
        .fill(hex(BAR))
        .window_drag()
        .child(
            el().absolute(0.0, HEAD - 1.0)
                .size(s.area.0, 1.0)
                .fill(hex(LINE)),
        );
    let rects = tab_rects(s);
    for (i, r) in rects.iter().enumerate() {
        let (tab, on) = (&s.tabs[i], i == s.active);
        let name = s.tab_name(i);
        let mut view = el()
            .key(format!("tab-{i}"))
            .absolute(r.x, r.y)
            .size(r.w, r.h)
            .radius(7.0)
            .fill(hex(if on { 0x31244f } else { 0x1a1433 }))
            .cursor(Cursor::Default)
            .label(format!("Tab {}: {name}", i + 1))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.instant();
                if i != s.active {
                    s.select(i, tx);
                }
            })
            .on_middle_press(move |s: &mut State, tx: &mut Tx| {
                tx.instant();
                s.close_tab(i, tx);
            })
            .child(line(
                (i + 1).to_string(),
                [11.0, 0.0, 20.0, r.h],
                mono(),
                if on { accent } else { FAINT },
            ))
            .child(line(
                name,
                [27.0, 0.0, r.w - 53.0, r.h],
                label(13.0),
                if on { TEXT } else { DIM },
            ));
        if !on {
            view = view.hover_fill(hex(0x261d42));
        }
        if tab.unread {
            view = view.child(
                el().absolute(r.w - 18.0, r.h * 0.5 - 3.0)
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(hex(AQUA)),
            );
        } else {
            view = view.child(
                el().key(format!("close-{i}"))
                    .absolute(r.w - 25.0, 0.0)
                    .size(20.0, r.h)
                    .radius(9.0)
                    .hover_fill(hex(PINK).alpha(0.25))
                    .label(format!("Close tab {}", i + 1))
                    .shape(cross(if on { DIM } else { FAINT }))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        tx.instant();
                        s.close_tab(i, tx);
                    }),
            );
        }
        strip = strip.child(view);
    }
    let x = rects
        .last()
        .map_or(s.insets.get().0 + 10.0, |r| r.x + r.w + 4.0);
    let plus = Shape::new()
        .line([9.0, 13.0], [19.0, 13.0], 1.5, LineCap::Round, hex(DIM))
        .line([14.0, 8.0], [14.0, 18.0], 1.5, LineCap::Round, hex(DIM));
    strip = strip.child(
        el().key("new-tab")
            .absolute(x, 4.0)
            .size(28.0, HEAD - 8.0)
            .radius(7.0)
            .fill(hex(0x1a1433))
            .hover_fill(hex(0x31244f))
            .label("New tab")
            .shape(plus)
            .on_press(|s: &mut State, tx: &mut Tx| {
                tx.instant();
                s.new_tab(tx);
            }),
    );
    if mini_width(s) > 0.0 {
        strip.child(mini(s))
    } else {
        strip
    }
}

/// The room the mini player takes at the right of the tab strip, `main.cpp` `miniWidth`.
fn mini_width(s: &State) -> f32 {
    let w = (s.area.0 * 0.42).min(380.0);
    if s.music.on() && w >= 200.0 && s.area.0 > 620.0 {
        w + 8.0
    } else {
        0.0
    }
}

/// The mini player, `main.cpp` `drawMini`: the song, its controls and the beat.
fn mini(s: &State) -> El {
    let (w, h) = (mini_width(s) - 8.0, HEAD - 8.0);
    let accent = ACCENTS[s.fx.scene()];
    let sync = s.fx.prefs.on(Id::BeatSync);
    let song = s.music.song();
    let button =
        |key: &'static str, name: &'static str, icon: &'static str, x: f32, w: f32, ink: u32| {
            row()
                .key(key)
                .absolute(x, 2.0)
                .size(w, h - 4.0)
                .center()
                .radius(6.0)
                .hover_fill(hex(0x31244f))
                .label(name)
                .child(text(icon).font(mono()).color(hex(ink)).nowrap())
        };
    let playing = song.as_ref().is_some_and(|song| song.playing);
    // The dot flashes with the beat.
    let pulse = if playing { s.fx.beat } else { 0.0 };
    let r = 2.6 + 2.2 * pulse;
    let dot = hex(if playing { accent } else { 0x5d4f7d }).alpha(0.6 + 0.4 * pulse);
    let mut view = el()
        .key("mini")
        .absolute(s.area.0 - s.insets.get().1 - w - 8.0, 4.0)
        .size(w, h)
        .radius(7.0)
        .fill(hex(0x1a1433))
        .cursor(Cursor::Default)
        .hit()
        .child(
            el().absolute(13.0 - r, h * 0.5 - r)
                .size(r * 2.0, r * 2.0)
                .radius(r)
                .fill(dot),
        );
    let Some(song) = song else {
        return view
            .child(line(
                "No music playing".into(),
                [26.0, 0.0, w - 122.0, h],
                mono(),
                FAINT,
            ))
            .child(
                button(
                    "spotify",
                    "Open Spotify",
                    "\u{f1bc}  Spotify",
                    w - 92.0,
                    84.0,
                    0x1ed760,
                )
                .on_press(|s: &mut State, tx: &mut Tx| s.open_player(tx)),
            );
    };
    let (x, step) = (24.0, 22.0);
    let toggle = if song.playing { "\u{f04c}" } else { "\u{f04b}" };
    view = view
        .child(
            button("previous", "Previous song", "\u{f048}", x, step, 0xd8ccf5)
                .on_press(|s: &mut State| s.music.send(Command::Previous)),
        )
        .child(
            button("toggle", "Play or pause", toggle, x + step, step, 0xffffff)
                .on_press(|s: &mut State| s.music.send(Command::Toggle)),
        )
        .child(
            button(
                "next",
                "Next song",
                "\u{f051}",
                x + step * 2.0,
                step,
                0xd8ccf5,
            )
            .on_press(|s: &mut State| s.music.send(Command::Next)),
        )
        .child(
            button(
                "sync",
                "Beat sync",
                "\u{f001}",
                w - 28.0,
                24.0,
                if sync { accent } else { 0x5d4f7d },
            )
            .on_press(|s: &mut State, tx: &mut Tx| s.toggle_sync(tx)),
        );
    let x = x + step * 3.0 + 8.0;
    let room = w - 34.0 - x;
    view = view.child(line(song.line(), [x, -3.0, room, h], mono(), 0xf2ecff));
    if song.duration > 1.0 {
        let done = (song.now() / song.duration).clamp(0.0, 1.0) as f32;
        view = view
            .child(el().absolute(x, h - 6.0).size(room, 1.5).fill(hex(LINE)))
            .child(
                el().absolute(x, h - 6.0)
                    .size(room * done, 1.5)
                    .fill(hex(accent)),
            );
    }
    view
}

/// ADHD's mark: a striped sun with a prompt cut out of it.
fn sun() -> Shape {
    let (x, y) = (18.0, 30.0);
    let mut shape = Shape::new();
    for i in -8i32..=8 {
        let r = (81.0 - (i * i) as f32).sqrt() * 1.95;
        let c = match i {
            ..-3 => 0xffc47e,
            -3..1 => 0xff827f,
            1..5 => PINK,
            _ => 0xc85ada,
        };
        let h = if i < 0 { 2.0 } else { 1.3 };
        shape = shape.rect([x - r, y + i as f32 * 2.0, r * 2.0, h], hex(c));
    }
    let dark = hex(0x241236);
    shape
        .line([x - 7.0, y - 5.0], [x - 1.0, y], 3.0, LineCap::Butt, dark)
        .line([x - 1.0, y], [x - 7.0, y + 5.0], 3.0, LineCap::Butt, dark)
        .line(
            [x + 1.0, y + 5.0],
            [x + 9.0, y + 5.0],
            3.0,
            LineCap::Butt,
            dark,
        )
}

struct Button {
    icon: &'static str,
    name: &'static str,
    lit: bool,
    press: fn(&mut State, &mut Tx),
}

fn buttons(s: &State) -> [Button; 9] {
    let on = |yes: bool, a, b| if yes { a } else { b };
    let button = |icon, name, press| Button {
        icon,
        name,
        lit: false,
        press,
    };
    [
        Button {
            lit: s.panel.open,
            ..button("\u{f013}", "Settings", |s, _| s.panel.toggle())
        },
        Button {
            lit: s.pad.open,
            ..button("\u{f249}", "Notes", |s, tx| s.toggle_pad(tx))
        },
        button("\u{f16a}", "YouTube", |s, tx| s.open_youtube(false, tx)),
        button("\u{f0ac}", "Browser", |s, _| s.open_browser()),
        button("F6", LEVELS[s.fx.level()], |s, _| s.function(6)),
        button("F7", SCENES[s.fx.scene()], |s, _| s.function(7)),
        button("F8", on(s.fx.on, "FX on", "FX off"), |s, _| s.function(8)),
        button("F9", on(s.fx.demo, "Stop", "Demo"), |s, _| s.function(9)),
        button(
            "F10",
            if !s.sound.available() {
                "No SFX"
            } else {
                on(s.sound.enabled(), "SFX on", "Muted")
            },
            |s, _| s.function(10),
        ),
    ]
}

/// The first button's left edge, and the space from one to the next.
const BUTTONS: (f32, f32) = (176.0, 104.0);

/// Where the space after the buttons starts, for a window `w` points wide.
fn after_buttons(w: f32) -> f32 {
    let fit = ((w - 12.0 - 103.0 - BUTTONS.0) / BUTTONS.1)
        .ceil()
        .clamp(0.0, 9.0);
    BUTTONS.0 + fit * BUTTONS.1
}

/// Whether the frame graph has room.
pub fn graph_fits(w: f32) -> bool {
    after_buttons(w) + 235.0 < w - 12.0
}

pub fn footer(s: &State) -> El {
    let (w, h) = s.area;
    let mid = FOOT * 0.5;
    let grid = s.panes.get(&s.layout().focus()).map(|p| p.size);
    let grid = grid.map_or(String::new(), |g| format!("{} \u{d7} {}", g.cols, g.rows));
    let mut bar = el()
        .key("footer")
        .absolute(0.0, h - FOOT)
        .size(w, FOOT)
        .fill(hex(BAR))
        .cursor(Cursor::Default)
        .hit()
        .child(el().absolute(0.0, 0.0).size(w, 1.0).fill(hex(LINE)))
        .child(el().absolute(20.0, 0.0).size(36.0, FOOT).shape(sun()))
        .child(line(
            "ADHD".into(),
            [70.0, mid - 22.0, 100.0, 22.0],
            label(13.0),
            TEXT,
        ))
        .child(line(grid, [70.0, mid, 100.0, 22.0], mono(), DIM));
    let end = after_buttons(w);
    for (i, b) in buttons(s).into_iter().enumerate() {
        let x = BUTTONS.0 + i as f32 * BUTTONS.1;
        if x >= end {
            break;
        }
        let press = b.press;
        // The keys take two characters, the icons one.
        let name_x = if b.icon.starts_with('F') { 39.0 } else { 31.0 };
        bar = bar.child(
            el().key(format!("button-{i}"))
                .absolute(x, mid - 16.0)
                .size(96.0, 32.0)
                .radius(8.0)
                .fill(hex(if b.lit { 0x483462 } else { 0x2b2045 }))
                .hover_fill(hex(0x483462))
                .label(b.name)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    tx.instant();
                    press(s, tx);
                })
                .child(line(
                    b.icon.into(),
                    [11.0, 0.0, 26.0, 32.0],
                    mono(),
                    if i % 2 == 1 { PINK } else { AQUA },
                ))
                .child(line(
                    b.name.into(),
                    [name_x, 0.0, 95.0 - name_x, 32.0],
                    label(13.0),
                    0xece5ff,
                )),
        );
    }
    if end + 125.0 < w - 12.0 {
        let fps = s.meter.fps;
        let (rate, time) = if fps > 0.0 {
            (format!("{fps:.0} FPS"), format!("{:.2} ms", 1000.0 / fps))
        } else {
            ("Idle".into(), "0 FPS".into())
        };
        bar = bar
            .child(line(
                rate,
                [w - 120.0, mid - 22.0, 99.0, 22.0],
                mono(),
                AQUA,
            ))
            .child(line(time, [w - 120.0, mid, 99.0, 22.0], mono(), DIM));
    }
    bar
}
