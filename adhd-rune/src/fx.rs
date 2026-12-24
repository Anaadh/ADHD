//! ADHD's effects: the living background, the light on keys, output, clears and the cursor, and
//! the flying letters. A port of `ambient.h`, `letters.h`, `reactive.h` and the cursor and
//! scrolling in `main.cpp`.
//!
//! This is the CPU half. Events (keys, screen changes) come in here, and `draw.rs` turns the
//! running effects into a list of `Quad`s in pixels each frame, which `gfx.rs` draws in one
//! instanced call.

mod draw;
pub use draw::List;

use std::collections::VecDeque;
use std::f32::consts::PI;

use crate::layout::PaneId;
use crate::pane::{Change, Delta};
use crate::screen::{Cell, Rgb};
use crate::settings::{Id, Settings};

pub const ACCENTS: [u32; 3] = [0x38f4ef, 0xff61b8, 0xffae72];
const SECONDARY: [u32; 3] = [0xff56b2, 0x52e8ff, 0xff509e];
pub const SCENES: [&str; 3] = ["Orbit", "Rain", "Signal"];
pub const LEVELS: [&str; 3] = ["Soft", "Vivid", "Max"];

/// The letter atlas: 16 by 14 tiles, each two cells wide with a two-pixel margin.
pub const SLOTS: [u32; 2] = [16, 14];
const SLOT_COUNT: usize = (SLOTS[0] * SLOTS[1]) as usize;

pub fn rgb(c: u32) -> Rgb {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// What a quad shows. `gfx.rs` has the same numbers in its shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    Rect,
    Dot,
    Bloom,
    Halo,
    Page,
    Previous,
    Glow,
    Letter,
    Cleared,
    /// The page with its glow in it.
    Lit,
}

/// One instance for the GPU, in window pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Quad {
    pub center: [f32; 2],
    pub half: [f32; 2],
    /// Cosine and sine of the clockwise rotation.
    pub turn: [f32; 2],
    pub alpha: f32,
    pub kind: u32,
    pub color: [u8; 4],
    pub pad: u32,
    /// Left, top, right, bottom.
    pub clip: [u16; 4],
    /// The source rectangle in the texture, in its pixels: left, top, width, height.
    pub uv: [f32; 4],
}

/// Copies one cell's ink out of a drawn page, for a letter that will move.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Capture {
    /// Left, top, width and height in the page, in pixels.
    pub src: [f32; 4],
    /// The left top corner in the target.
    pub dst: [f32; 2],
    pub fg: [u8; 4],
    pub bg: [u8; 4],
}

/// Where a pane's grid is, in pixels below the tab strip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub cols: usize,
    pub rows: usize,
}

/// A pane as the effects see it.
pub struct View<'a> {
    pub id: PaneId,
    pub place: Place,
    pub cells: &'a [Vec<Cell>],
    /// Where the mark of a scrolled-back pane is: left, top, width, height.
    pub mark: Option<[f32; 4]>,
}

/// The terminal area and the cell size, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub w: f32,
    pub h: f32,
    /// The height of the tab strip above it.
    pub top: f32,
    pub cw: f32,
    pub ch: f32,
    pub scale: f32,
}

/// What to draw in a frame.
pub struct Scene<'a> {
    pub time: f64,
    pub dt: f32,
    pub area: Area,
    pub views: &'a [View<'a>],
    /// The focused pane's cursor.
    pub caret: Option<(PaneId, u16, u16)>,
    /// Selected cells: the pane, and the first and last index in reading order.
    pub selection: Option<(PaneId, usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tap,
    Submit,
    Erase,
    Paste,
}

impl Key {
    fn duration(self) -> f64 {
        match self {
            Key::Tap => 0.29,
            Key::Submit => 0.56,
            Key::Erase => 0.10,
            Key::Paste => 0.4,
        }
    }
}

struct Star {
    u: f32,
    v: f32,
    s: f32,
    phase: f32,
}

struct Flight {
    pane: PaneId,
    x: i32,
    y: i32,
    /// Cells across.
    width: f32,
    start: f64,
    slot: usize,
    leaving: bool,
    spin: f32,
    motion: f32,
    duration: f32,
}

struct Press {
    pane: PaneId,
    kind: Key,
    col: i32,
    row: i32,
    birth: f64,
    seed: u32,
}

/// Freshly written text.
struct Span {
    pane: PaneId,
    col: i32,
    row: i32,
    len: i32,
    birth: f64,
    seed: u32,
}

/// Cleared cells that leave together.
struct Run {
    col: i32,
    row: i32,
    end: i32,
    drift: f32,
}

#[derive(Default)]
struct Fading {
    pane: PaneId,
    runs: Vec<Run>,
    start: f64,
    several_rows: bool,
}

struct Scroll {
    pane: PaneId,
    /// Pixels still to go, and pixels at the start.
    left: f32,
    travel: f32,
}

pub struct Fx {
    pub prefs: Settings,
    pub on: bool,
    pub demo: bool,
    /// The strength of the current beat and the loudness of the music, 0 to 1.
    pub beat: f32,
    pub music: f32,
    pub list: List,
    /// Letters to copy from the page before it is redrawn, and after.
    pub leaving: Vec<Capture>,
    pub arriving: Vec<Capture>,
    /// Cleared cells to copy from the page before it is redrawn.
    pub cleared: Vec<Capture>,
    /// The page before a scroll is wanted, so the next drawing must keep it.
    pub keep_previous: bool,
    area: Area,
    stars: Vec<Star>,
    flights: VecDeque<Flight>,
    next_slot: usize,
    keys: VecDeque<Press>,
    spans: VecDeque<Span>,
    fading: Fading,
    scrolls: Vec<Scroll>,
    /// When Enter or a clear last hit, and which it was.
    impact: Option<f64>,
    clearing: bool,
    last_clear: f64,
    energy: f32,
    sequence: u32,
    cursor: Option<[f32; 2]>,
    cursor_moving: bool,
    camera: [f32; 2],
    phase: f64,
    active_until: f64,
}

impl Fx {
    pub fn new(prefs: Settings) -> Fx {
        // The stars are the same on every start.
        let mut seed = 1337u32;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        for _ in 0..8 {
            random();
        }
        let stars = (0..300)
            .map(|_| Star {
                u: random(),
                v: random(),
                s: random(),
                phase: random() * 2.0 * PI,
            })
            .collect();
        Fx {
            on: prefs.on(Id::Visual),
            prefs,
            demo: false,
            beat: 0.0,
            music: 0.0,
            list: List::default(),
            leaving: Vec::new(),
            arriving: Vec::new(),
            cleared: Vec::new(),
            keep_previous: false,
            area: Area::default(),
            stars,
            flights: VecDeque::new(),
            next_slot: 0,
            keys: VecDeque::new(),
            spans: VecDeque::new(),
            fading: Fading::default(),
            scrolls: Vec::new(),
            impact: None,
            clearing: false,
            last_clear: -1.0,
            energy: 0.0,
            sequence: 0,
            cursor: None,
            cursor_moving: false,
            camera: [0.0; 2],
            phase: 0.0,
            active_until: 0.0,
        }
    }

    pub fn scene(&self) -> usize {
        self.prefs.get(Id::Scene) as usize
    }

    pub fn level(&self) -> usize {
        self.prefs.get(Id::Level) as usize
    }

    fn intensity(&self) -> f32 {
        self.level() as f32
    }

    /// The scene's accent and second colour.
    pub fn colors(&self) -> (u32, u32) {
        (ACCENTS[self.scene()], SECONDARY[self.scene()])
    }

    /// Ends every running effect.
    pub fn reset(&mut self) {
        self.keys.clear();
        self.spans.clear();
        self.flights.clear();
        self.fading.runs.clear();
        self.scrolls.clear();
        self.captured();
        self.energy = 0.0;
        self.impact = None;
    }

    /// Ends the effects in one pane.
    pub fn reset_pane(&mut self, pane: PaneId) {
        self.keys.retain(|e| e.pane != pane);
        self.spans.retain(|e| e.pane != pane);
        self.flights.retain(|e| e.pane != pane);
        self.scrolls.retain(|e| e.pane != pane);
        if self.fading.pane == pane {
            self.fading.runs.clear();
        }
    }

    /// The panes moved or the text has another size: old places mean nothing now.
    pub fn rearranged(&mut self) {
        self.reset();
        self.cursor = None;
    }

    /// Whether anything but the ambient background moves, so frames are worth the full rate.
    pub fn busy(&self, time: f64) -> bool {
        self.demo
            || self.cursor_moving
            || !self.scrolls.is_empty()
            || (self.on && (time < self.active_until || self.beat > 0.0 || self.energy > 0.02))
    }

    fn active(&mut self, until: f64) {
        self.active_until = self.active_until.max(until);
    }

    /// `reactive.h` `press`: light for a key at the cursor.
    pub fn press(&mut self, kind: Key, pane: PaneId, caret: Option<(u16, u16)>, time: f64) {
        let Some((col, row)) = caret.filter(|_| self.on) else {
            return;
        };
        if kind == Key::Submit {
            self.impact = Some(time);
            self.clearing = false;
        }
        if self.keys.len() >= 16 {
            self.keys.pop_front();
        }
        self.sequence += 1;
        self.keys.push_back(Press {
            pane,
            kind,
            col: (col as i32 - (kind == Key::Erase) as i32).max(0),
            row: row as i32,
            birth: time,
            seed: self.sequence,
        });
        self.active(time + 0.6);
    }

    /// Takes in what changed in a pane: scrolls, letters that come and go, and clears.
    /// `undrawn` is how far the page on screen is behind, in lines. Returns whether it was a
    /// clear, which has a sound.
    pub fn change(
        &mut self,
        view: &View,
        change: &Change,
        undrawn: i32,
        area: Area,
        time: f64,
    ) -> bool {
        self.area = area;
        if !change.live || change.dropped {
            self.reset_pane(view.id);
        }
        if !change.live {
            return false;
        }
        if change.moved > 0 {
            self.scroll(view.id, change, time);
        }
        self.transition(view, &change.cells, undrawn, time)
    }

    fn scroll(&mut self, pane: PaneId, change: &Change, time: f64) {
        self.scrolls.retain(|s| s.pane != pane);
        if self.on && change.moved <= 6 {
            let travel = change.moved as f32 * self.area.ch;
            self.scrolls.push(Scroll {
                pane,
                left: travel,
                travel,
            });
            self.keep_previous = true;
            self.active(time + 0.3);
        }
        // Everything tied to the text moves up with it.
        if self.fading.pane == pane {
            self.fading.runs.clear();
        }
        let rows = change.shift as i32;
        for f in self.flights.iter_mut().filter(|f| f.pane == pane) {
            f.y -= rows;
        }
        for e in self.keys.iter_mut().filter(|e| e.pane == pane) {
            e.row -= rows;
        }
        for e in self.spans.iter_mut().filter(|e| e.pane == pane) {
            e.row -= rows;
        }
        self.flights.retain(|f| f.y >= 0);
        self.keys.retain(|e| e.row >= 0);
        self.spans.retain(|e| e.row >= 0);
    }

    fn transition(&mut self, view: &View, deltas: &[Delta], undrawn: i32, time: f64) -> bool {
        let empty = |d: &Delta| view.cells[d.row as usize][d.col as usize].blank();
        let added = deltas.iter().filter(|d| !d.removed).count();
        let cleared = deltas.iter().filter(|d| d.removed && empty(d)).count();
        let Some((first, last)) = deltas.first().zip(deltas.last()) else {
            return false;
        };
        // A clear is one event, even if the terminal rewrites its prompt in the same frame.
        // Old ink never moves over replacement text.
        if cleared >= 6 && cleared > added / 2 {
            let clear = (added < 12 || cleared > added * 2)
                && time - self.last_clear > 0.35
                && (cleared >= 18 || first.row != last.row);
            if clear {
                self.last_clear = time;
            }
            if self.on {
                self.fade(view, deltas, cleared, clear, undrawn, time);
            }
            return clear;
        }
        if !self.on {
            return false;
        }
        self.active(time + 0.3);
        let motion = (16.0 / added.max(16) as f32).clamp(0.16, 1.0);
        let (mut order, mut exits) = (0, 0);
        for d in deltas {
            let (x, y) = (d.col as i32, d.row as i32);
            if d.removed {
                self.flights
                    .retain(|f| (f.pane, f.x, f.y) != (view.id, x, y));
                // Mixed updates can erase cells while streaming new output. Small replacements
                // stay animated without replaying a full redraw.
                let erased = empty(d);
                if exits < 24 && (erased || added <= 6) {
                    exits += 1;
                    self.launch(
                        view,
                        d,
                        true,
                        undrawn,
                        time,
                        if erased { 1.0 } else { 0.55 },
                    );
                }
                continue;
            }
            order += 1;
            if order + SLOT_COUNT <= added {
                continue;
            }
            let delay = (order - 1).min(16) as f64 * 0.0025 * motion as f64;
            self.launch(view, d, false, 0, time + delay, motion);
            if added > 64 {
                continue;
            }
            if let Some(e) = self.spans.back_mut()
                && (e.pane, e.birth, e.row) == (view.id, time, y)
                && x <= e.col + e.len + 1
            {
                e.len = x - e.col + 1;
                continue;
            }
            if self.spans.len() >= 30 {
                self.spans.pop_front();
            }
            self.sequence += 1;
            self.spans.push_back(Span {
                pane: view.id,
                col: x,
                row: y,
                len: 1,
                birth: time,
                seed: self.sequence,
            });
        }
        false
    }

    /// Where a changed cell's ink is on the page, `undrawn` lines below its new row.
    fn source(&self, view: &View, d: &Delta, undrawn: i32) -> [f32; 4] {
        let Area { cw, ch, top, .. } = self.area;
        [
            view.place.x + d.col as f32 * cw,
            top + view.place.y + (d.row as i32 + undrawn) as f32 * ch,
            cw * d.cell.width.max(1) as f32,
            ch,
        ]
    }

    /// `letters.h` `launch`: a letter starts to land or to leave.
    fn launch(
        &mut self,
        view: &View,
        d: &Delta,
        leaving: bool,
        undrawn: i32,
        start: f64,
        motion: f32,
    ) {
        let (x, y) = (d.col as i32, d.row as i32);
        let slot = self.next_slot;
        self.next_slot = (slot + 1) % SLOT_COUNT;
        // A rewrite cancels the incoming copy before the old letter departs.
        self.flights.retain(|f| {
            f.slot != slot && ((f.pane, f.x, f.y) != (view.id, x, y) || (f.leaving && !leaving))
        });
        let capture = Capture {
            src: self.source(view, d, undrawn),
            dst: self.slot_origin(slot),
            fg: opaque(d.cell.fg),
            bg: opaque(d.cell.bg),
        };
        // Copies wait for the next frame. A tile taken again before that needs only the last one.
        if self.leaving.len() + self.arriving.len() >= SLOT_COUNT {
            self.leaving.retain(|c| c.dst != capture.dst);
            self.arriving.retain(|c| c.dst != capture.dst);
        }
        if leaving {
            self.leaving.push(capture);
        } else {
            self.arriving.push(capture);
        }
        self.flights.push_back(Flight {
            pane: view.id,
            x,
            y,
            width: d.cell.width.max(1) as f32,
            start,
            slot,
            leaving,
            spin: (x as f32 * 11.31 + y as f32 * 3.54 + 1.0).sin(),
            motion,
            duration: if leaving { 0.12 } else { 0.09 + 0.085 * motion },
        });
    }

    /// The left top corner of the ink in an atlas tile.
    fn slot_origin(&self, slot: usize) -> [f32; 2] {
        let [w, h] = tile(self.area.cw, self.area.ch);
        let across = SLOTS[0] as usize;
        [
            (slot % across) as f32 * w + 2.0,
            (slot / across) as f32 * h + 2.0,
        ]
    }

    /// Lifts cleared text off the page, to drift away in `draw.rs`.
    fn fade(
        &mut self,
        view: &View,
        deltas: &[Delta],
        count: usize,
        clear: bool,
        undrawn: i32,
        time: f64,
    ) {
        self.reset_pane(view.id);
        self.impact = clear.then_some(time);
        self.clearing = clear;
        self.active(time + 0.55);
        // Small clears move by letter, dense clears in short groups so the screen stays coherent.
        let group = count.div_ceil(160).max(1) as i32;
        let mut runs: Vec<Run> = std::mem::take(&mut self.fading.runs);
        runs.clear();
        for d in deltas {
            let (x, y) = (d.col as i32, d.row as i32);
            if !d.removed || !view.cells[y as usize][x as usize].blank() {
                continue;
            }
            let src = self.source(view, d, undrawn);
            self.cleared.push(Capture {
                src,
                dst: [src[0], src[1] - undrawn as f32 * self.area.ch],
                fg: opaque(d.cell.fg),
                bg: opaque(d.cell.bg),
            });
            if let Some(r) = runs.last_mut()
                && r.row == y
                && r.end == x
                && r.end - r.col < group
            {
                r.end += 1;
                continue;
            }
            runs.push(Run {
                col: x,
                row: y,
                end: x + 1,
                drift: (2.31 * x as f32 + 1.97 * y as f32).sin(),
            });
        }
        self.fading = Fading {
            pane: view.id,
            several_rows: runs.first().map(|r| r.row) != runs.last().map(|r| r.row),
            runs,
            start: time,
        };
    }

    /// The waiting copies have been made, or are not wanted any more.
    pub fn captured(&mut self) {
        self.leaving.clear();
        self.arriving.clear();
        self.cleared.clear();
        self.keep_previous = false;
    }

    /// Whether cleared text is still on its way out.
    pub fn fading(&self) -> bool {
        !self.fading.runs.is_empty()
    }

    /// The strength of the neon glow of the text, 0 for none.
    pub fn text_glow(&self) -> f32 {
        if self.on {
            0.6 * self.prefs.factor(Id::Glow) * (0.8 + 0.2 * self.intensity())
        } else {
            0.0
        }
    }
}

/// The size of an atlas tile for a cell size.
pub fn tile(cw: f32, ch: f32) -> [f32; 2] {
    [cw * 2.0 + 4.0, ch + 4.0]
}

fn opaque([r, g, b]: Rgb) -> [u8; 4] {
    [r, g, b, 255]
}
