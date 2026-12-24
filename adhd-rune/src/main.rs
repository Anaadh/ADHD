//! ADHD, the Miami Vice terminal, on Rune, for Windows, macOS and Linux.
//!
//! Live shells in tabs and split panes, drawn as Rune `grid`s with ADHD's font, cell metrics and
//! palette. `fx.rs` and `gfx.rs` are its effects, `chrome.rs` the tab strip and the footer,
//! `panel.rs` the effect settings, `splash.rs` the launch screen and `sound.rs` the typing sounds.
//! `pad.rs` is the notes pane, `music.rs` the player and the beats, and `web.rs` the browser.
//! Agents reach all of it through `mcp.rs`, `control.rs` and `tools.rs`.

// A release build opens no console window on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod chrome;
mod control;
mod fx;
mod gfx;
mod input;
mod layout;
mod mcp;
mod music;
mod notes;
mod pad;
mod pane;
mod panel;
mod screen;
mod session;
mod settings;
mod shells;
mod sound;
mod splash;
#[cfg(test)]
mod tests;
mod tools;
mod view;
mod web;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event;
use alacritty_terminal::term::TermMode;
use rune::{
    App, AppSpec, ClipboardContent, Drag, Key, KeyEvent, Phase, TextStyle, Tx, Waker, WheelEvent,
};

use chrome::{FOOT, HEAD, Tab};
use control::{Control, Job};
use fx::{Area, Fx, Key as Touch, Place, View};
use layout::{Axis, Dir, Divider, Layout, PaneId, Rect};
use music::{Command, Music};
use pad::Pad;
use pane::{Pane, Source, clean_paste};
use panel::Panel;
use screen::{Rgb, palette};
use session::{Session, Size};
use settings::{Id, Settings};
use shells::Launch;
use sound::{Cue, Sound};
use web::{Task, Web};

/// `main.cpp`: `int points=18`, changed two at a time between 10 and 40.
const POINTS: f32 = 18.0;
/// `graphics.h`: `pad=int(20*scale)`, in points.
const PAD: f32 = 20.0;
/// Around the frames of split panes, and between a frame's edge and its text.
const FRAME_MARGIN: f32 = 8.0;
const FRAME_PAD: f32 = 11.0;
const MONO: &str = "JetBrainsMonoNL NFM";
/// `main.cpp` `maxTabs`.
const MAX_TABS: usize = 12;

/// `graphics.h`: `cw=round(points*scale*.6)`, `ch=round(cw*2.23)`, font size `cw/.6`, all in
/// pixels. Returned in points so a cell is whole pixels at this scale, as in ADHD.
fn metrics(points: f32, scale: f32) -> (f32, f32, f32) {
    let cw = (points * scale * 0.6).round().max(5.0);
    let ch = (cw * 2.23).round();
    (cw / scale, ch / scale, cw / 0.6 / scale)
}

#[derive(Default)]
struct Stats {
    on: bool,
    since: Option<Instant>,
    frames: u32,
    changed: u32,
    rows: u32,
    refresh: Duration,
}

/// What the next key means. The prefix is Ctrl+B, as in herdr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Shell,
    Prefix,
    Resize,
}

/// Selected cells of one pane, both ends included, as places on its visible screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Selection {
    pane: PaneId,
    anchor: usize,
    end: usize,
}

struct Toast {
    text: String,
    until: f64,
}

/// A paste of several lines waiting for a yes.
struct Confirm {
    pane: PaneId,
    text: String,
    yes: bool,
}

struct State {
    /// The panes of every tab. Those of hidden tabs keep running.
    panes: BTreeMap<PaneId, Pane>,
    next_pane: PaneId,
    tabs: Vec<Tab>,
    next_tab: u32,
    active: usize,
    dividers: Vec<Divider>,
    mode: Mode,
    selection: Option<Selection>,
    /// The cell of the pressed button, while a program has the mouse.
    held: Option<usize>,
    toast: Option<Toast>,
    confirm: Option<Confirm>,
    wake: Option<Waker>,
    error: Option<String>,
    points: f32,
    scale: f32,
    /// The window's content size.
    area: (f32, f32),
    palette: [Rgb; 256],
    /// The clock of the last `poll`, in seconds.
    time: f64,
    stats: Stats,
    bench: bool,
    fx: Fx,
    sound: Sound,
    panel: Panel,
    pad: Pad,
    music: Music,
    /// When the last beat moved the effects.
    beat_at: f64,
    /// The whole seconds of the song that the mini player shows.
    song_second: u64,
    launch: Launch,
    control: Option<Control>,
    /// Requests whose answer comes at a later time.
    waiting: Vec<(f64, Job)>,
    web: Option<Web>,
    /// Changes whenever something in the terminal area looks different, so the effects know when
    /// their picture of it is old.
    page_version: u64,
    meter: chrome::Meter,
    /// The space the window's own buttons take from the tab strip, at the left and the right.
    insets: std::cell::Cell<(f32, f32)>,
    no_gpu: std::cell::Cell<bool>,
    /// When a computer without a GPU draws again.
    next_frame: f64,
    /// When the launch screen began, while it is shown.
    splash: Option<f64>,
    /// Plays input into a snapshot; runs in every `poll`.
    script: Option<fn(&mut State)>,
    scripted: usize,
}

impl State {
    fn layout(&self) -> &Layout {
        &self.tabs[self.active].layout
    }

    fn layout_mut(&mut self) -> &mut Layout {
        &mut self.tabs[self.active].layout
    }

    fn new_id(&mut self) -> PaneId {
        self.next_pane += 1;
        self.next_pane - 1
    }

    /// The terminal area, between the tab strip and the footer.
    fn body(&self) -> Rect {
        let (w, h) = self.area;
        Rect {
            x: 0.0,
            y: HEAD,
            w: (w - self.pad_width()).max(1.0),
            h: (h - HEAD - FOOT).max(1.0),
        }
    }

    /// The terminal area as the effects see it, in pixels.
    fn fx_area(&self) -> Area {
        let (body, (cw, ch), scale) = (self.body(), self.cell_px(), self.scale);
        Area {
            w: body.w * scale,
            h: body.h * scale,
            top: (HEAD * scale).round(),
            cw: cw as f32,
            ch: ch as f32,
            scale,
        }
    }

    /// Builds the light for a frame. Returns where the light of the tab strip and footer starts.
    fn compose(&mut self, dt: f64, size: [u32; 2]) -> usize {
        self.meter.frame(dt);
        let area = self.fx_area();
        let ids = self.visible();
        let views: Vec<View> = ids
            .iter()
            .filter_map(|id| Some(view_of(*id, self.panes.get(id)?, &area)))
            .collect();
        let focus = self.tabs[self.active].layout.focus();
        let caret = self.panes.get(&focus).and_then(|p| p.caret);
        self.fx.frame(&fx::Scene {
            time: self.time,
            dt: (dt as f32).clamp(0.0001, 0.04),
            area,
            views: &views,
            caret: caret.map(|(col, row)| (focus, col, row)),
            selection: self
                .selection
                .map(|sel| (sel.pane, sel.anchor.min(sel.end), sel.anchor.max(sel.end))),
        });
        let scale = self.scale;
        let tab = chrome::tab_rects(self)
            .get(self.active)
            .map(|r| [r.x, r.y, r.w, r.h].map(|v| v * scale));
        let graph = chrome::graph_fits(self.area.0).then(|| self.meter.history());
        self.fx.chrome(
            size.map(|v| v as f32),
            tab,
            Some(((self.area.1 - FOOT) * scale).round()),
            graph.as_ref().map_or(&[], |g| g.as_slice()),
        )
    }

    /// The page has been drawn as it now is.
    fn page_drawn(&mut self) {
        self.panes.values_mut().for_each(|p| p.undrawn = 0);
    }

    /// Whether the next frame will look different.
    fn busy(&self) -> bool {
        // Without a GPU `poll` sets the pace.
        !self.paced() && (self.fx.on || self.active())
    }

    fn active(&self) -> bool {
        self.splash.is_some() || self.fx.busy(self.time)
    }

    /// Whether frames come at a lower rate, because the computer draws them without a GPU.
    fn paced(&self) -> bool {
        self.no_gpu.get() && self.fx.on
    }

    /// `main.cpp` `set`: changes a setting and applies it. `save` writes the file.
    fn set(&mut self, id: Id, value: i32, save: bool) {
        self.fx.prefs.set(id, value);
        match id {
            Id::Volume => self.sound.set_volume(self.fx.prefs.get(Id::Volume)),
            Id::Audio => self.sound.enable(self.fx.prefs.on(Id::Audio)),
            Id::Visual => {
                self.fx.on = self.fx.prefs.on(Id::Visual);
                self.fx.reset();
            }
            _ => {}
        }
        if save {
            self.fx.prefs.save();
        }
    }

    /// F6 to F10, which the footer's buttons press too.
    fn function(&mut self, n: u8) {
        let next = |v: u16| (v as i32 + 1) % 3;
        match n {
            6 | 7 => {
                let id = if n == 6 { Id::Level } else { Id::Scene };
                if !self.fx.on {
                    self.set(Id::Visual, 1, false);
                }
                self.set(id, next(self.fx.prefs.get(id)), true);
            }
            8 => self.set(Id::Visual, !self.fx.on as i32, true),
            9 => self.fx.demo = !self.fx.demo,
            10 => self.set(Id::Audio, !self.sound.enabled() as i32, true),
            _ => {}
        }
    }

    /// Light and sound for a key at the cursor.
    fn touch(&mut self, kind: Touch) {
        let focus = self.layout().focus();
        let Some(caret) = self.panes.get(&focus).and_then(|p| p.caret) else {
            return;
        };
        let cue = match kind {
            Touch::Tap => Cue::Key,
            Touch::Erase => Cue::Back,
            Touch::Submit => Cue::Enter,
            Touch::Paste => Cue::Paste,
        };
        self.sound.play(cue, self.time);
        self.fx.press(kind, focus, Some(caret), self.time);
    }

    /// Opens a tab with a shell and shows it.
    fn new_tab(&mut self, tx: &mut Tx) {
        if self.tabs.len() >= MAX_TABS {
            return self.say("That is the most tabs ADHD keeps open.", 2.0, tx);
        }
        match self.add_tab(None, None) {
            Ok(i) => self.select(i, tx),
            Err(e) => self.say(&format!("Could not start the shell: {e}"), 5.0, tx),
        }
    }

    /// Adds a tab with a shell behind the others. Returns its place.
    fn add_tab(&mut self, cwd: Option<PathBuf>, name: Option<String>) -> std::io::Result<usize> {
        let (id, tab) = (self.new_id(), self.next_tab);
        self.open(id, tab, cwd)?;
        self.next_tab += 1;
        self.tabs.push(Tab {
            name,
            ..Tab::new(tab, id)
        });
        Ok(self.tabs.len() - 1)
    }

    /// The tab's own name, or its program's title.
    fn tab_name(&self, i: usize) -> String {
        let tab = &self.tabs[i];
        let title = self
            .panes
            .get(&tab.layout.focus())
            .and_then(|p| p.title.as_deref());
        let shell = if cfg!(windows) { "PowerShell" } else { "Shell" };
        let name = tab.name.as_deref().or(title).unwrap_or(shell);
        // Windows titles a program with its path until the program sets a title.
        match name
            .rsplit(['\\', '/'])
            .next()
            .and_then(|file| file.strip_suffix(".exe"))
        {
            Some("powershell") => "PowerShell".into(),
            Some(program) => program.into(),
            None => name.into(),
        }
    }

    /// Lays out a tab that is not shown, so its shell starts with the right size.
    fn arrange_tab(&mut self, i: usize) {
        let shown = std::mem::replace(&mut self.active, i);
        self.arrange();
        self.active = shown;
        self.arrange();
    }

    fn toggle_sync(&mut self, tx: &mut Tx) {
        let on = !self.fx.prefs.on(Id::BeatSync);
        self.set(Id::BeatSync, on as i32, true);
        let text = if on {
            "Beat sync on. The effects follow the music."
        } else {
            "Beat sync off."
        };
        self.say(text, 2.5, tx);
    }

    fn open_player(&mut self, tx: &mut Tx) {
        if tx.open_url("spotify:").is_err() {
            self.say("Spotify could not be opened.", 2.5, tx);
        }
    }

    fn open_browser(&mut self) {
        self.web_task("browser_open", serde_json::json!({}));
    }

    /// Plays the YouTube link on the clipboard, or opens YouTube.
    fn open_youtube(&mut self, shorts: bool, tx: &mut Tx) {
        tx.read_clipboard(move |s: &mut State, content: &ClipboardContent, tx| {
            let link = web::youtube_address(content.text().trim())
                .filter(|l| l.contains('/') && l.len() < 300);
            s.say("Opening YouTube.", 2.0, tx);
            s.web_task(
                "youtube",
                serde_json::json!({"url": link, "shorts": shorts}),
            );
        });
    }

    fn web_task(&mut self, tool: &str, args: serde_json::Value) {
        if let Some(web) = &self.web {
            web.send(Task {
                tool: tool.into(),
                args,
                job: None,
            });
        }
    }

    /// `main.cpp`: moves the effects with the music. Returns whether the mini player changes.
    fn follow_music(&mut self) -> bool {
        if !self.music.on() {
            return false;
        }
        let song = self.music.song();
        let sync = self.fx.on && self.fx.prefs.on(Id::BeatSync);
        self.music.listen(sync);
        let (beats, level) = self.music.heard();
        for beat in beats {
            let at = self.time - beat.elapsed().as_secs_f64();
            // ADHD's own typing sounds reach the speakers too.
            if sync && at - self.sound.last() > 0.12 {
                self.beat_at = at;
            }
        }
        let before = self.fx.beat;
        let beat = if sync {
            (-(self.time - self.beat_at) * 7.0).exp() as f32
        } else {
            0.0
        };
        self.fx.beat = if beat < 0.01 { 0.0 } else { beat.min(1.0) };
        self.fx.music = if sync { level } else { 0.0 };
        let second = song.map_or(0, |song| song.now() as u64 + 1);
        let moved = std::mem::replace(&mut self.song_second, second) != second;
        moved || before != self.fx.beat
    }

    /// Shows tab `i`, without effects for what it wrote meanwhile.
    fn select(&mut self, i: usize, tx: &mut Tx) {
        if i >= self.tabs.len() {
            return;
        }
        self.active = i;
        self.tabs[i].unread = false;
        self.mode = Mode::Shell;
        for id in self.layout().ids() {
            if let Some(pane) = self.panes.get_mut(&id) {
                pane.show();
            }
        }
        self.focus_changed(tx);
    }

    /// Closes a tab and its shells. The window closes with the last one.
    fn close_tab(&mut self, i: usize, tx: &mut Tx) {
        if self.tabs.len() <= 1 {
            return tx.close_window();
        }
        if i >= self.tabs.len() {
            return;
        }
        for id in self.tabs.remove(i).layout.ids() {
            self.drop_pane(id);
        }
        let shown = self.active;
        if i < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        if i <= shown {
            self.select(self.active, tx);
        }
    }

    fn drop_pane(&mut self, id: PaneId) {
        self.panes.remove(&id);
        self.fx.reset_pane(id);
        if self.confirm.as_ref().is_some_and(|c| c.pane == id) {
            self.confirm = None;
        }
    }

    fn cell(&self) -> (f32, f32, f32) {
        metrics(self.points, self.scale)
    }

    fn cell_px(&self) -> (u16, u16) {
        let (cw, ch, _) = self.cell();
        (
            (cw * self.scale).round() as u16,
            (ch * self.scale).round() as u16,
        )
    }

    fn style(&self) -> TextStyle {
        let (_, ch, size) = self.cell();
        TextStyle::new(size, 400.0)
            .family(rune::Family::intern(MONO))
            .lh(ch)
    }

    /// Fits every visible pane to the window and tells its shell.
    fn arrange(&mut self) {
        let framed = self.layout().framed();
        let (bounds, inset) = if framed {
            (self.body().inset(FRAME_MARGIN), FRAME_PAD)
        } else {
            (self.body(), PAD)
        };
        let (placed, dividers) = self.layout().place(bounds);
        self.dividers = dividers;
        let (cw, ch, _) = self.cell();
        let px = self.cell_px();
        let scale = self.scale;
        let snap = |v: f32| (v * scale).round() / scale;
        for (id, r) in placed {
            let Some(pane) = self.panes.get_mut(&id) else {
                continue;
            };
            let (x, y) = (snap(r.x), snap(r.y));
            pane.rect = Rect {
                x,
                y,
                w: snap(r.x + r.w) - x,
                h: snap(r.y + r.h) - y,
            };
            pane.inset = snap(inset);
            let mut inner = pane.rect.inset(pane.inset);
            if !framed {
                // As in ADHD, a lone pane's text may reach down to the footer.
                inner.h += pane.inset;
            }
            // The small addition keeps a width of exactly n cells at n columns.
            let size = Size {
                cols: ((inner.w / cw + 0.001).floor() as u16).max(2),
                rows: ((inner.h / ch + 0.001).floor() as u16).max(1),
            };
            pane.resize(size, px);
        }
        self.selection = None;
        self.fx.rearranged();
        self.page_version += 1;
    }

    /// The window has a new size or scale.
    fn resized(&mut self, w: f32, h: f32, scale: f32) {
        if scale != self.scale {
            self.scale = scale;
            self.panes.values_mut().for_each(Pane::restyle);
        }
        self.area = (w, h);
        self.arrange();
    }

    /// `main.cpp` `key`: Ctrl with + or - changes the text size.
    fn zoom_text(&mut self, points: f32) {
        self.points = points.clamp(10.0, 40.0);
        self.panes.values_mut().for_each(Pane::restyle);
        self.arrange();
    }

    fn visible(&self) -> Vec<PaneId> {
        let layout = self.layout();
        if layout.zoomed() {
            vec![layout.focus()]
        } else {
            layout.ids()
        }
    }

    /// Rebuilds the visible panes that changed. Returns whether any did.
    fn refresh(&mut self) -> bool {
        let (style, (cw, ch, _), px) = (self.style(), self.cell(), 1.0 / self.scale);
        let (area, time) = (self.fx_area(), self.time);
        // The sound of a clear needs the changes too.
        let effects = self.fx.on || self.sound.enabled();
        let mut changed = false;
        for id in self.visible() {
            let Some(pane) = self.panes.get_mut(&id).filter(|p| p.dirty) else {
                continue;
            };
            let started = Instant::now();
            let change = pane.refresh(&self.palette, style, (cw, ch), px, effects);
            if self
                .fx
                .change(&view_of(id, pane, &area), &change, pane.undrawn, area, time)
            {
                self.sound.play(Cue::Clear, time);
            }
            self.stats.rows += change.rows;
            self.stats.refresh += started.elapsed();
            self.page_version += (change.rows > 0) as u64;
            self.stats.changed += 1;
            changed = true;
        }
        changed
    }

    /// Starts a shell for pane `id` of a tab. Without a waker (snapshots and tests) the pane is blank.
    fn open(&mut self, id: PaneId, tab: u32, cwd: Option<PathBuf>) -> std::io::Result<()> {
        let size = Size { cols: 80, rows: 24 };
        let pane = match &self.wake {
            None => Pane::fixed("", size),
            Some(wake) => {
                let session =
                    Session::start(size, self.cell_px(), cwd, &self.launch, tab, wake.clone())?;
                Pane::new(Source::Shell(session), size)
            }
        };
        self.panes.insert(id, pane);
        Ok(())
    }

    fn split(&mut self, axis: Axis, tx: &mut Tx) {
        // A zoomed pane is halved in its own place, not across the window.
        self.layout_mut().set_zoom(false);
        self.arrange();
        let Some(pane) = self.panes.get(&self.layout().focus()) else {
            return;
        };
        let small = match axis {
            Axis::Row => pane.size.cols < 16,
            Axis::Column => pane.size.rows < 6,
        };
        if small {
            return self.say("This pane is too small to split.", 1.6, tx);
        }
        let cwd = match &pane.source {
            Source::Shell(session) => session.cwd(),
            Source::Fixed { .. } => None,
        };
        let id = self.new_id();
        match self.open(id, self.tabs[self.active].id, cwd) {
            Ok(()) => self.layout_mut().split(axis, id),
            Err(e) => self.say(&format!("Could not start the shell: {e}"), 5.0, tx),
        }
        self.focus_changed(tx);
    }

    /// Closes a pane and its shell, and its tab with the last one.
    fn close(&mut self, id: PaneId, tx: &mut Tx) {
        let Some(tab) = self.tabs.iter().position(|t| t.layout.ids().contains(&id)) else {
            return;
        };
        if !self.tabs[tab].layout.close(id) {
            return self.close_tab(tab, tx);
        }
        self.drop_pane(id);
        if tab == self.active {
            if !self.layout().framed() {
                self.mode = Mode::Shell;
            }
            self.focus_changed(tx);
        }
    }

    fn focus_changed(&mut self, tx: &mut Tx) {
        self.arrange();
        self.show_title(tx);
    }

    /// A click moves the focus without moving any pane.
    fn focus_on(&mut self, id: PaneId, tx: &mut Tx) {
        if self.layout().focus() != id {
            self.layout_mut().set_focus(id);
            self.page_version += 1;
            self.show_title(tx);
        }
    }

    fn show_title(&self, tx: &mut Tx) {
        let title = self
            .panes
            .get(&self.layout().focus())
            .and_then(|p| p.title.as_deref());
        tx.set_title(format!("ADHD     /     {}", title.unwrap_or("Miami Vice")));
    }

    fn say(&mut self, text: &str, seconds: f64, tx: &mut Tx) {
        self.toast = Some(Toast {
            text: text.into(),
            until: self.time + seconds,
        });
        tx.wake_after(Duration::from_secs_f64(seconds + 0.02));
    }

    /// `main.cpp` `input`: typing or pasting ends the selection and scrolls to the bottom.
    fn input(&mut self, id: PaneId, bytes: Vec<u8>, kind: Touch) {
        self.selection = None;
        if id == self.layout().focus() {
            self.touch(kind);
        }
        if let Some(pane) = self.panes.get_mut(&id) {
            pane.input(bytes);
        }
    }

    /// Copies the selection, if there is one, and ends it.
    fn copy(&mut self, tx: &mut Tx) -> bool {
        let Some(sel) = self.selection.take() else {
            return false;
        };
        if let Some(pane) = self.panes.get(&sel.pane) {
            tx.copy(pane.text(sel.anchor, sel.end));
        }
        true
    }

    fn paste(&mut self, id: PaneId, tx: &mut Tx) {
        tx.read_clipboard(move |s: &mut State, content, tx| s.pasted(id, content, tx));
    }

    /// `main.cpp` `paste`, once the clipboard has been read.
    fn pasted(&mut self, id: PaneId, content: &ClipboardContent, tx: &mut Tx) {
        tx.instant();
        let Some(pane) = self.panes.get(&id) else {
            return;
        };
        if content.text().is_empty() {
            // An image pastes as the path of a saved PNG, which Claude Code and Codex attach.
            let Some(image) = content.image() else { return };
            match save_image(image.png()) {
                Ok(path) => {
                    let mut path = path.display().to_string();
                    if path.contains(' ') {
                        path = format!("\"{path}\"");
                    }
                    self.input(id, path.into_bytes(), Touch::Paste);
                    self.say("Image saved and pasted as a file path.", 2.5, tx);
                }
                Err(e) => self.say(&format!("Could not save the image: {e}"), 5.0, tx),
            }
            return;
        }
        let text = clean_paste(content.text());
        if pane.mode().contains(TermMode::BRACKETED_PASTE) {
            self.input(
                id,
                format!("\x1b[200~{text}\x1b[201~").into_bytes(),
                Touch::Paste,
            );
        } else if text.contains('\r') {
            self.confirm = Some(Confirm {
                pane: id,
                text,
                yes: false,
            });
        } else {
            self.input(id, text.into_bytes(), Touch::Paste);
        }
    }

    /// Types the paths of files that were dropped on a pane, quoted where the shell needs it.
    fn dropped(&mut self, id: PaneId, files: &[PathBuf], tx: &mut Tx) {
        let quoted: Vec<String> = files
            .iter()
            .map(|file| file.display().to_string())
            .filter(|path| !path.contains(char::is_control))
            .map(|path| quote(&path))
            .collect();
        if !quoted.is_empty() {
            self.focus_on(id, tx);
            let content = ClipboardContent::new(quoted.join(" ") + " ");
            self.pasted(id, &content, tx);
        }
    }

    /// Answers the question about pasting several lines.
    fn answer(&mut self, yes: bool) {
        if let Some(c) = self.confirm.take()
            && yes
        {
            self.input(c.pane, c.text.into_bytes(), Touch::Paste);
        }
    }

    /// A drag over a pane's text selects; a click only focuses the pane.
    fn drag(&mut self, id: PaneId, d: &Drag, tx: &mut Tx) {
        tx.instant();
        let (cw, ch, _) = self.cell();
        let Some(pane) = self.panes.get(&id) else {
            return;
        };
        let at = pane.cell_at(d.x, d.y, (cw, ch));
        let mods = d.press_mods();
        match d.phase {
            Phase::Down if mods.ctrl || mods.cmd => {
                if let Some(url) = pane.link(at) {
                    let _ = tx.open_url(&url);
                    return;
                }
            }
            Phase::Down => {}
            // A program that has the button gets the rest of its movement.
            Phase::Move | Phase::Up if self.held.is_some() => {
                let up = d.phase == Phase::Up;
                if let Some(pane) = self.panes.get_mut(&id)
                    && (up || self.held != Some(at))
                {
                    pane.mouse(if up { 0 } else { 32 }, at, !up, mods);
                }
                self.held = (!up).then_some(at);
                return;
            }
            _ => {}
        }
        match d.phase {
            Phase::Down => {
                // The keyboard comes back from the notes.
                tx.blur();
                self.focus_on(id, tx);
                self.mode = Mode::Shell;
                if self
                    .panes
                    .get_mut(&id)
                    .is_some_and(|pane| pane.mouse(0, at, true, mods))
                {
                    self.held = Some(at);
                    self.selection = None;
                    return;
                }
                self.selection = Some(Selection {
                    pane: id,
                    anchor: at,
                    end: at,
                });
            }
            Phase::Move => {
                if let Some(sel) = self.selection.as_mut().filter(|sel| sel.pane == id) {
                    sel.end = at;
                }
            }
            Phase::Up => self.selection = self.selection.filter(|sel| sel.anchor != sel.end),
        }
    }

    /// `main.cpp`: the right button copies a selection, else pastes.
    fn secondary(&mut self, id: PaneId, tx: &mut Tx) {
        tx.instant();
        if !self.copy(tx) {
            self.focus_on(id, tx);
            self.paste(id, tx);
        }
    }

    fn wheel(&mut self, id: PaneId, e: WheelEvent, tx: &mut Tx) -> bool {
        tx.instant();
        let (cw, ch, _) = self.cell();
        let lines = e.ticks.map_or(e.dy / ch, |t| t * 3.0);
        if let Some(pane) = self.panes.get_mut(&id)
            && pane.wheel(lines, pane.cell_at(e.x, e.y, (cw, ch)), e.mods)
        {
            self.selection = None;
        }
        true
    }

    /// The key after the prefix, with herdr's default bindings.
    fn command(&mut self, e: &KeyEvent, tx: &mut Tx) {
        self.mode = Mode::Shell;
        let area = self.body().inset(FRAME_MARGIN);
        if let Some(dir) = direction(e) {
            if e.mods.shift {
                self.layout_mut().swap(dir, area);
            } else {
                self.layout_mut().move_focus(dir, area);
            }
            return self.focus_changed(tx);
        }
        if ctrl(e) == Some('b') {
            // The prefix twice sends it on, for a multiplexer running inside.
            return self.input(self.layout().focus(), vec![0x02], Touch::Tap);
        }
        match &e.key {
            Key::Tab => {
                self.layout_mut().cycle(e.mods.shift);
                self.focus_changed(tx);
            }
            Key::Text(t) => match t.as_str() {
                "v" => self.split(Axis::Row, tx),
                "-" => self.split(Axis::Column, tx),
                "x" => self.close(self.layout().focus(), tx),
                "z" => {
                    let zoomed = self.layout().zoomed();
                    self.layout_mut().set_zoom(!zoomed);
                    self.arrange();
                }
                "r" if self.layout().framed() => self.mode = Mode::Resize,
                _ => {}
            },
            _ => {}
        }
    }

    fn report(&mut self) {
        let size = self
            .panes
            .get(&self.layout().focus())
            .map_or(Size { cols: 0, rows: 0 }, |p| p.size);
        let st = &mut self.stats;
        let Some(since) = st.since else {
            st.since = Some(Instant::now());
            return;
        };
        let secs = since.elapsed().as_secs_f64();
        if secs >= 1.0 {
            let per = if st.changed > 0 {
                st.refresh.as_secs_f64() * 1000.0 / st.changed as f64
            } else {
                0.0
            };
            eprintln!(
                "frames/s {:>5.0}  updates/s {:>5.0}  rows rebuilt/s {:>6.0}  refresh {:>6.3} ms  grid {}x{}",
                st.frames as f64 / secs,
                st.changed as f64 / secs,
                st.rows as f64 / secs,
                per,
                size.cols,
                size.rows
            );
            *st = Stats {
                on: true,
                since: Some(Instant::now()),
                ..Stats::default()
            };
        }
    }
}

/// A pane as the effects see it: its place in pixels, below the tab strip.
fn view_of<'a>(id: PaneId, pane: &'a Pane, area: &Area) -> View<'a> {
    let px = |v: f32| (v * area.scale).round();
    let (x, y) = (
        px(pane.rect.x + pane.inset),
        px(pane.rect.y + pane.inset) - area.top,
    );
    // main.cpp: a 3-pixel mark at the right edge while scrolled back, at least 8 pixels tall.
    let mark = (pane.offset > 0).then(|| {
        let rows = pane.size.rows as f32;
        let (total, track) = (pane.history as f32 + rows, rows * area.ch);
        let top = (pane.history - pane.offset) as f32;
        let right = px(pane.rect.x + pane.rect.w);
        [
            right - 6.0,
            y + track * top / total,
            3.0,
            (track * rows / total).max(8.0),
        ]
    });
    View {
        id,
        place: Place {
            x,
            y,
            cols: pane.size.cols as usize,
            rows: pane.size.rows as usize,
        },
        cells: &pane.cells,
        mark,
    }
}

/// hjkl or an arrow key.
fn direction(e: &KeyEvent) -> Option<Dir> {
    Some(match &e.key {
        Key::Left => Dir::Left,
        Key::Down => Dir::Down,
        Key::Up => Dir::Up,
        Key::Right => Dir::Right,
        Key::Text(t) if !e.mods.ctrl => match t.to_ascii_lowercase().as_str() {
            "h" => Dir::Left,
            "j" => Dir::Down,
            "k" => Dir::Up,
            "l" => Dir::Right,
            _ => return None,
        },
        _ => return None,
    })
}

/// The character typed with the Control key, on every platform.
fn ctrl(e: &KeyEvent) -> Option<char> {
    match &e.key {
        Key::Command(c) if e.mods.ctrl => Some(*c),
        Key::Text(t) if e.mods.ctrl => t.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    }
}

/// `main.cpp` `clipboardImage`: `ADHD/paste/image-*.png` in the temporary folder.
fn save_image(png: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("ADHD").join("paste");
    std::fs::create_dir_all(&dir)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let path = dir.join(format!("image-{}.png", now.as_millis()));
    std::fs::write(&path, png)?;
    Ok(path)
}

/// A path as one word of a shell command.
fn quote(path: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/\\:._-+=".contains(c);
    if path.chars().all(plain) && (cfg!(windows) || !path.contains('\\')) {
        path.into()
    } else {
        // Nothing inside single quotes has a meaning.
        format!(
            "'{}'",
            path.replace('\'', if cfg!(windows) { "''" } else { r"'\''" })
        )
    }
}

/// Tells the program in the focused pane whether the window has the keyboard.
fn on_focus(s: &mut State, on: bool, _: &mut Tx) {
    if let Some(pane) = s.panes.get_mut(&s.tabs[s.active].layout.focus()) {
        pane.window_focus(on);
    }
}

/// Saves what the notes pane has not saved yet.
fn on_close(s: &mut State, _: &mut Tx) {
    s.pad.save();
}

/// The state for snapshots and tests: default settings, silent, no launch screen.
fn init() -> State {
    State {
        panes: BTreeMap::new(),
        next_pane: 1,
        tabs: vec![Tab::new(1, 0)],
        next_tab: 2,
        active: 0,
        dividers: Vec::new(),
        mode: Mode::Shell,
        selection: None,
        held: None,
        toast: None,
        confirm: None,
        wake: None,
        error: None,
        points: POINTS,
        scale: 1.0,
        area: (0.0, 0.0),
        palette: palette(),
        time: 0.0,
        stats: Stats {
            on: std::env::var_os("ADHD_STATS").is_some(),
            ..Stats::default()
        },
        bench: std::env::var_os("ADHD_BENCH").is_some(),
        fx: Fx::new(Settings::default()),
        sound: Sound::silent(),
        panel: Panel::default(),
        pad: Pad::default(),
        music: Music::default(),
        beat_at: -10.0,
        song_second: 0,
        launch: Launch::default(),
        control: None,
        waiting: Vec::new(),
        web: None,
        page_version: 0,
        meter: chrome::Meter::default(),
        insets: Default::default(),
        no_gpu: Default::default(),
        next_frame: 0.0,
        splash: None,
        script: None,
        scripted: 0,
    }
}

fn setup(s: &mut State, wake: Waker) {
    if !s.panes.is_empty() {
        return;
    }
    s.control = Control::start(wake.clone());
    s.launch = Launch::new(s.control.as_ref().map(|c| c.name.as_str()));
    s.music = Music::start(wake.clone());
    s.web = Web::start(wake.clone());
    s.wake = Some(wake);
    // A window has the user's settings, sound and the launch screen.
    s.fx = Fx::new(Settings::load());
    s.sound = Sound::start(s.fx.prefs.get(Id::Volume), s.fx.prefs.on(Id::Audio));
    s.splash = (!s.bench).then_some(f64::NAN);
    match s.open(0, 1, None) {
        Ok(()) if s.bench => s.input(0, bench_command().into_bytes(), Touch::Submit),
        Ok(()) => {}
        Err(e) => s.error = Some(format!("Could not start the shell: {e}")),
    }
}

/// Floods the terminal with coloured lines, to measure throughput under load.
fn bench_command() -> String {
    if cfg!(windows) {
        "$e=[char]27; $l='#'*150; $t=[Diagnostics.Stopwatch]::StartNew(); for($i=0;$i -lt 20000;$i++){ \"$e[3$($i%8)mline $i $e[1m$l$e[0m\" }; \"done in $($t.Elapsed.TotalSeconds) s\"\r".into()
    } else {
        "l=$(printf '#%.0s' $(seq 150)); start=$(date +%s.%N); for i in $(seq 20000); do printf '\\033[3%dmline %d \\033[1m%s\\033[0m\\n' $((i%8)) $i \"$l\"; done; echo \"done in $(echo \"$(date +%s.%N) - $start\" | bc) s\"\r".into()
    }
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    s.time = t;
    let mut changed = false;
    let mut titled = false;
    let mut exited = Vec::new();
    if let Some(from) = &mut s.splash {
        // The first frame starts its clock.
        if from.is_nan() {
            *from = t;
        }
        if t - *from >= splash::LENGTH {
            s.splash = None;
        }
        changed = true;
    }
    changed |= s.meter.sample(t);
    changed |= s.follow_music();
    changed |= s.serve(tx);
    changed |= s.pad.tick(t, tx);
    if let Some(why) = s.web.as_ref().and_then(|web| web.messages.try_recv().ok()) {
        s.say(&why, 5.0, tx);
        changed = true;
    }
    let cell_px = s.cell_px();
    for (id, pane) in &mut s.panes {
        let Source::Shell(session) = &mut pane.source else {
            continue;
        };
        while let Ok(event) = session.events.try_recv() {
            match event {
                Event::Wakeup => pane.dirty = true,
                Event::PtyWrite(text) => session.write(text.into_bytes()),
                // Programs ask for the colours to choose a light or a dark theme.
                Event::ColorRequest(i, reply) => {
                    let [r, g, b] = match i {
                        0..=255 => s.palette[i],
                        257 => screen::BACKGROUND,
                        _ => screen::FOREGROUND,
                    };
                    session
                        .write(reply(alacritty_terminal::vte::ansi::Rgb { r, g, b }).into_bytes());
                }
                Event::TextAreaSizeRequest(reply) => {
                    let (size, (w, h)) = (session.size, cell_px);
                    session.write(reply(session::window_size(size, (w, h))).into_bytes());
                }
                // A program may set the clipboard, also over SSH. None may read it.
                Event::ClipboardStore(_, text) => tx.copy(text),
                Event::Title(title) => {
                    pane.title = Some(title);
                    titled = true;
                }
                Event::ResetTitle => {
                    pane.title = None;
                    titled = true;
                }
                Event::Exit | Event::ChildExit(_) => session.exited = true,
                _ => {}
            }
        }
        if session.exited {
            exited.push(*id);
        }
    }
    if titled {
        s.show_title(tx);
        changed = true;
    }
    // Output in a hidden tab marks it.
    for i in 0..s.tabs.len() {
        if i != s.active && !s.tabs[i].unread {
            let ids = s.tabs[i].layout.ids();
            s.tabs[i].unread = ids
                .iter()
                .any(|id| s.panes.get(id).is_some_and(|p| p.dirty));
            changed |= s.tabs[i].unread;
        }
    }
    // ADHD closes a tab when its shell exits, and the window with the last tab.
    for id in exited {
        s.close(id, tx);
        tx.instant();
        changed = true;
    }
    if s.toast.as_ref().is_some_and(|toast| t >= toast.until) {
        s.toast = None;
        changed = true;
    }
    if s.stats.on {
        s.stats.frames += 1;
    }
    if let Some(script) = s.script {
        script(s);
        changed = true;
    }
    changed |= s.refresh();
    if s.paced() {
        // A frame for what the user does, half as often for the background alone.
        if t >= s.next_frame {
            s.next_frame = t + if s.active() { 1.0 / 30.0 } else { 1.0 / 15.0 };
            changed = true;
        }
        tx.wake_at(s.next_frame);
    }
    if s.stats.on {
        s.report();
    }
    changed
}

impl State {
    /// The shortcuts that work wherever the keyboard is, also in the notes.
    fn shortcut(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let shift = e.mods.shift;
        match &e.key {
            Key::Function(n @ 6..=10) if !shift && !e.mods.alt && !e.mods.ctrl => self.function(*n),
            Key::Tab if e.mods.ctrl => {
                let n = self.tabs.len();
                if n > 1 {
                    self.select((self.active + if shift { n - 1 } else { 1 }) % n, tx);
                }
            }
            Key::Command(',') => self.panel.toggle(),
            Key::Command(c) if !e.mods.alt => match c.to_ascii_lowercase() {
                't' if shift || cfg!(target_os = "macos") => self.new_tab(tx),
                'w' if shift || cfg!(target_os = "macos") => self.close_tab(self.active, tx),
                'n' if shift => self.toggle_pad(tx),
                'y' if shift => self.open_youtube(false, tx),
                's' if shift => self.open_youtube(true, tx),
                'b' if shift => self.open_browser(),
                'm' if shift => self.toggle_sync(tx),
                'p' if shift => self.music.send(Command::Toggle),
                ']' | '}' if shift => self.music.send(Command::Next),
                '[' | '{' if shift => self.music.send(Command::Previous),
                _ => return false,
            },
            _ => return false,
        }
        true
    }
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    // Ctrl and Shift going down or up are events too. They must not end the prefix.
    if matches!(e.key, Key::Modifier { .. }) {
        return false;
    }
    tx.instant();
    if let Some(c) = &mut s.confirm {
        match &e.key {
            Key::Left | Key::Right | Key::Tab => c.yes = !c.yes,
            Key::Enter => {
                let yes = c.yes;
                s.answer(yes);
            }
            Key::Escape => s.answer(false),
            Key::Text(t) if t.eq_ignore_ascii_case("y") => s.answer(true),
            Key::Text(t) if t.eq_ignore_ascii_case("n") => s.answer(false),
            _ => {}
        }
        return true;
    }
    match s.mode {
        Mode::Prefix => {
            s.command(e, tx);
            return true;
        }
        Mode::Resize => {
            match direction(e) {
                Some(dir) => {
                    s.layout_mut().resize(dir);
                    s.arrange();
                }
                None => s.mode = Mode::Shell,
            }
            return true;
        }
        Mode::Shell => {}
    }
    if s.shortcut(e, tx) {
        return true;
    }
    if s.panel.open && !e.mods.ctrl && !e.mods.cmd && s.panel_key(&e.key) {
        return true;
    }
    if ctrl(e) == Some('b') && !e.mods.shift && !e.mods.alt {
        s.mode = Mode::Prefix;
        return true;
    }
    let focus = s.layout().focus();
    let shift = e.mods.shift;
    match &e.key {
        // ADHD's Ctrl shortcuts; `Command` is Ctrl on Windows and Linux and ⌘ on macOS.
        Key::Command(c) if !e.mods.alt => match c.to_ascii_lowercase() {
            'c' if shift || cfg!(target_os = "macos") => {
                s.copy(tx);
                return true;
            }
            // Ctrl+C copies when text is selected, else it interrupts as usual.
            'c' if s.copy(tx) => {
                s.say("Copied.", 1.2, tx);
                return true;
            }
            'v' => {
                s.paste(focus, tx);
                return true;
            }
            '=' | '+' => {
                s.zoom_text(s.points + 2.0);
                return true;
            }
            '-' | '_' => {
                s.zoom_text(s.points - 2.0);
                return true;
            }
            '0' | ')' => {
                s.zoom_text(POINTS);
                return true;
            }
            _ => {}
        },
        Key::Insert if shift => {
            s.paste(focus, tx);
            return true;
        }
        Key::PageUp | Key::PageDown if shift => {
            if let Some(pane) = s.panes.get_mut(&focus) {
                let page = pane.size.rows as i32;
                pane.scroll_lines(if e.key == Key::PageUp { page } else { -page });
                s.selection = None;
            }
            return true;
        }
        _ => {}
    }
    let Some(mode) = s.panes.get(&focus).map(Pane::mode) else {
        return false;
    };
    match input::encode(e, mode) {
        Some(bytes) => {
            let kind = match &e.key {
                Key::Enter => Touch::Submit,
                Key::Backspace | Key::Delete => Touch::Erase,
                // Alt+V lets a program attach the image on the clipboard.
                Key::Text(t) if e.mods.alt && t.eq_ignore_ascii_case("v") => Touch::Paste,
                _ => Touch::Tap,
            };
            s.input(focus, bytes, kind);
            true
        }
        None => false,
    }
}

/// A fixed screen for headless snapshots: `adhd --snap out.png --scene sample` (debug builds).
fn sample(s: &mut State) {
    let mut text = String::from(
        "PS C:\\> plain \x1b[1mbold\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munderline\x1b[0m \x1b[2mfaint\x1b[0m \x1b[7minverse\x1b[0m \x1b[9mstrike\x1b[0m \x1b[4;9;31mboth\x1b[0m\r\n",
    );
    for base in [30, 90, 40, 100] {
        for i in 0..8 {
            text += &format!("\x1b[{}m color{i} \x1b[0m", base + i);
        }
        text += "\r\n";
    }
    for i in 16..88 {
        text += &format!("\x1b[48;5;{i}m \x1b[0m");
    }
    text += "\r\n\x1b[38;2;255;128;0mtruecolor\x1b[0m\r\n|\u{65e5}\u{672c}\u{8a9e}|wide\r\n|\u{f001}|\u{f04b}|\u{2714}|\u{2500}\u{2524}icons\r\n|123456|ruler\r\n> ";
    // The rows are built by `refresh`, once layout has set the scale and the grid size.
    s.panes
        .insert(0, Pane::fixed(&text, Size { cols: 80, rows: 24 }));
}

/// The question before a paste of several lines.
fn confirm_sample(s: &mut State) {
    sample(s);
    s.confirm = Some(Confirm {
        pane: 0,
        text: "a\rb".into(),
        yes: false,
    });
}

/// The sample beside two more panes, the last one scrolled back.
fn split_sample(s: &mut State) {
    let size = Size { cols: 80, rows: 24 };
    sample(s);
    let id = s.new_id();
    s.layout_mut().split(Axis::Row, id);
    s.panes.insert(id, Pane::fixed("top right", size));
    let id = s.new_id();
    s.layout_mut().split(Axis::Column, id);
    let lines: String = (1..=80).map(|i| format!("line {i}\r\n")).collect();
    let mut pane = Pane::fixed(&lines, size);
    pane.scroll_lines(30);
    s.panes.insert(id, pane);
}

/// Several tabs, one with news, and the settings panel.
fn panel_sample(s: &mut State) {
    sample(s);
    for _ in 0..2 {
        let id = s.new_id();
        s.panes
            .insert(id, Pane::fixed("", Size { cols: 80, rows: 24 }));
        s.tabs.push(Tab::new(id + 1, id));
    }
    s.tabs[2].unread = true;
    s.panel.toggle();
}

/// Types a command, runs it and clears the screen, over and over.
fn demo_script(s: &mut State) {
    const STEP: f64 = 0.09;
    let text = "git commit -m 'neon'";
    let at = (s.time / STEP) as usize % 48;
    if at == s.scripted {
        return;
    }
    s.scripted = at;
    let (out, kind) = match at {
        1..=20 => (text[at - 1..at].to_string(), Touch::Tap),
        21 | 22 => ("\x08 \x08".into(), Touch::Erase),
        24 => (
            "\r\n\x1b[36mcompiling\x1b[0m adhd v0.1.0\r\n\x1b[35mrunning\x1b[0m 17 tests\r\n\x1b[32mok\x1b[0m\r\n> ".into(),
            Touch::Submit,
        ),
        40 => ("\x1b[2J\x1b[H> ".into(), Touch::Submit),
        _ => return,
    };
    s.touch(kind);
    if let Some(pane) = s.panes.get_mut(&0) {
        pane.feed(&out);
    }
}

/// Everything at once: a key, Enter's light and fresh text, frozen while they play.
fn effects_sample(s: &mut State) {
    sample(s);
    s.script = Some(demo_script);
}

fn splash_sample(s: &mut State) {
    sample(s);
    s.splash = Some(f64::NAN);
}

/// The notes pane and a song.
fn notes_sample(s: &mut State) {
    sample(s);
    s.music = Music::sample(music::Song {
        playing: true,
        title: "Nightcall".into(),
        artist: "Kavinsky".into(),
        position: 81.0,
        duration: 258.0,
        read: std::time::Instant::now(),
    });
    let text = "# Ideas\n\nShip the **Rust** port with *all* the `fx`, not ~~some~~.\n\n## Tasks\n- [x] neon\n- [ ] \
                macOS check\n  - ask a friend\n1. first\n2. second\n\n> Keep it weird.\n\n---\n\n| os | state |\n\
                |---|---|\n| Windows | runs |\n\n```\ncargo run --release\n```\nSee [the site](https://example.com).";
    s.pad = Pad::sample(text, false);
}

fn view_sample(s: &mut State) {
    notes_sample(s);
    s.pad.reading = true;
}

static FONTS: &[&[u8]] = &[
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf"),
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-Bold.ttf"),
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-Italic.ttf"),
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-BoldItalic.ttf"),
];

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--mcp") => return mcp::serve(),
        Some("--music") => std::process::exit(mcp::music(&args.next().unwrap_or_default())),
        _ => {}
    }
    let spec = AppSpec::<State> {
        title: "ADHD     /     Miami Vice".into(),
        size: (1100.0, 710.0),
        min_size: Some((420.0, 260.0)),
        init,
        view: view::view,
        scenes: &[
            ("sample", sample),
            ("split", split_sample),
            ("confirm", confirm_sample),
            ("panel", panel_sample),
            ("effects", effects_sample),
            ("splash", splash_sample),
            ("notes", notes_sample),
            ("view", view_sample),
        ],
        fonts: FONTS,
        families: ("Inter", MONO),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
    };
    App::new(spec)
        // Direct2D blends sRGB values, and so do ADHD's colours.
        .srgb_blend(true)
        .titlebar(rune::Titlebar::new(HEAD))
        .color_scheme(rune::ColorScheme::Dark)
        // Full rate while the user types or scrolls, less while only the background moves.
        .ambient_fps(60.0)
        .unfocused_fps(30.0)
        .on_focus(on_focus)
        .on_close(on_close)
        .compositor(gfx::Gfx::default())
        .run();
}
