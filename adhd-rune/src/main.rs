//! ADHD Miami Vice terminal for Rune.
mod control;
mod effects;
mod media;
mod notes;
mod ui;
mod web;
use rune::{Key, row, text};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

fn data_dir() -> PathBuf {
    std::env::var_os("ADHD_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
                })
                .join("adhd")
        })
}

struct Tab {
    id: u32,
    label: String,
    title: String,
    unread: bool,
    session: Session,
}
impl Tab {
    fn name(&self) -> &str {
        if self.label.is_empty() {
            &self.title
        } else {
            &self.label
        }
    }
    fn visible(&self) -> String {
        let term = self.session.term.lock();
        let pal = palette();
        let mut lines = vec![String::new(); term.screen_lines()];
        let content = term.renderable_content();
        for c in content.display_iter {
            let y = (c.point.line.0 + content.display_offset as i32) as usize;
            if let Some(line) = lines.get_mut(y) {
                line.push_str(&read_cell(c.cell, content.colors, &pal).text);
            }
        }
        lines
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .into()
    }
}
mod input;
mod screen;
mod session;

use std::rc::Rc;
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, VoidListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::CursorShape;
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
use rune::{AppSpec, Cx, El, GridRow, KeyEvent, TextStyle, Tx, Waker, col, el, grid};

use screen::{BACKGROUND, Cell, Rgb, build_row, color, palette, read_cell, row_hash};
use session::{Session, Size};

/// `main.cpp`: `int points=18`.
const POINTS: f32 = 18.0;
/// `graphics.h`: `pad=int(20*scale)`, in points.
const PAD: f32 = 20.0;
/// `main.cpp`: `COLORREF ... ink=RGB(255,117,186)`, the cursor and accent colour.
const ACCENT: Rgb = [255, 117, 186];
const MONO: &str = "JetBrainsMonoNL NFM";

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
    refresh: std::time::Duration,
}

struct State {
    tabs: Vec<Tab>,
    active: usize,
    next: u32,
    wake: Option<Waker>,
    points: f32,
    selection: Option<(usize, usize)>,
    fx: effects::Effects,
    notes: notes::Notes,
    media: media::Media,
    web: web::Web,
    control: control::Control,
    banner: Option<(String, Instant)>,
    fps: f32,
    frames: u32,
    last: Instant,
    width: f32,
    height: f32,

    /// The fixed terminal of the `sample` scene; it replaces the shell when set.
    sample: Option<Term<VoidListener>>,
    error: Option<String>,
    rows: Vec<Rc<GridRow>>,
    hashes: Vec<u64>,
    size: Size,
    scale: f32,
    area: (f32, f32),
    dirty: bool,
    caret: Option<(u16, u16)>,
    palette: [Rgb; 256],
    stats: Stats,
    bench: bool,
}

impl State {
    fn cell(&self) -> (f32, f32, f32) {
        metrics(self.points, self.scale)
    }

    fn style(&self) -> TextStyle {
        let (_, ch, size) = self.cell();
        TextStyle::new(size, 400.0)
            .family(rune::Family::intern(MONO))
            .lh(ch)
    }

    /// Fits the grid to the area the layout gave it and tells the shell.
    fn layout(&mut self, w: f32, h: f32, scale: f32) {
        if scale != self.scale {
            self.scale = scale;
            self.hashes.clear();
        }
        self.area = (w, h);
        let (cw, ch, _) = self.cell();
        let size = Size {
            cols: ((w / cw).floor() as u16).max(2),
            rows: ((h / ch).floor() as u16).max(1),
        };
        let px = ((cw * scale).round() as u16, (ch * scale).round() as u16);
        if size != self.size {
            self.reset();
        }
        for tab in &mut self.tabs {
            tab.session.resize(size, px);
        }
        if let Some(term) = &mut self.sample {
            term.resize(size);
        }
        self.size = size;
        self.dirty = true;
    }

    /// Reads the terminal and rebuilds the rows whose cells changed.
    fn refresh(&mut self) {
        let started = Instant::now();
        let (cells, caret) = if let Some(term) = &self.sample {
            self.read(term)
        } else if let Some(tab) = self.tabs.get(self.active) {
            self.read(&tab.session.term.lock())
        } else {
            return;
        };
        self.render_cells(cells, caret);
        self.stats.refresh += started.elapsed();
        self.stats.changed += 1;
    }

    /// Copies the visible cells and the cursor out of `term`.
    fn read<T: EventListener>(&self, term: &Term<T>) -> (Vec<Vec<Cell>>, Option<(u16, u16)>) {
        let content = term.renderable_content();
        let (cols, lines) = (term.columns(), term.screen_lines());
        let offset = content.display_offset as i32;
        let mut cells: Vec<Vec<Cell>> = (0..lines).map(|_| Vec::with_capacity(cols)).collect();
        for item in content.display_iter {
            let y = item.point.line.0 + offset;
            if (0..lines as i32).contains(&y) {
                cells[y as usize].push(read_cell(item.cell, content.colors, &self.palette));
            }
        }
        let c = content.cursor;
        let shown = content.mode.contains(TermMode::SHOW_CURSOR) && c.shape != CursorShape::Hidden;
        let y = c.point.line.0 + offset;
        let caret = (shown && (0..lines as i32).contains(&y))
            .then_some((c.point.column.0 as u16, y as u16));
        (cells, caret)
    }

    fn render_cells(&mut self, cells: Vec<Vec<Cell>>, caret: Option<(u16, u16)>) {
        self.fx.diff(&cells);
        self.caret = caret;
        let style = self.style();
        let (cw, ch, _) = self.cell();
        self.rows
            .resize_with(cells.len(), || Rc::new(GridRow::new("", vec![], style)));
        self.hashes.resize(cells.len(), u64::MAX);
        let mut rebuilt = 0;
        for (y, row) in cells.iter().enumerate() {
            let h = row_hash(row);
            if self.hashes[y] != h {
                self.hashes[y] = h;
                self.rows[y] = build_row(row, style, (cw, ch), 1.0 / self.scale);
                rebuilt += 1;
            }
        }
        self.fx.prev = cells;
        self.stats.rows += rebuilt;
    }

    fn report(&mut self) {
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
                self.size.cols,
                self.size.rows
            );
            *st = Stats {
                on: true,
                since: Some(Instant::now()),
                ..Stats::default()
            };
        }
    }
}

fn init() -> State {
    State {
        tabs: vec![],
        active: 0,
        next: 1,
        wake: None,
        points: POINTS,
        selection: None,
        fx: effects::Effects::new(),
        notes: notes::Notes::new(),
        media: Default::default(),
        web: Default::default(),
        control: Default::default(),
        banner: None,
        fps: 0.,
        frames: 0,
        last: Instant::now(),
        width: 1100.,
        height: 710.,

        sample: None,
        error: None,
        rows: Vec::new(),
        hashes: Vec::new(),
        size: Size { cols: 80, rows: 24 },
        scale: 1.0,
        area: (0.0, 0.0),
        dirty: false,
        caret: None,
        palette: palette(),
        stats: Stats {
            on: std::env::var_os("ADHD_STATS").is_some(),
            ..Stats::default()
        },
        bench: std::env::var_os("ADHD_BENCH").is_some(),
    }
}

fn setup(s: &mut State, wake: Waker) {
    if s.sample.is_some() {
        return;
    }
    s.control = control::Control::start(wake.clone());
    s.wake = Some(wake);
    if let Err(e) = s.open(&json!({})) {
        s.error = Some(e);
    }
    if s.bench {
        s.send(bench_command().into_bytes());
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

mod terminal;
use terminal::{on_key, poll, view};
/// A fixed screen for headless snapshots: `adhd --snap out.png --scene sample` (debug builds).
fn sample(s: &mut State) {
    let mut term = Term::new(Config::default(), &s.size, VoidListener);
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
    Processor::<StdSyncHandler>::new().advance(&mut term, text.as_bytes());
    // The rows are built by `refresh`, once layout has set the scale and the grid size.
    s.tabs.clear();
    s.sample = Some(term);
    s.dirty = true;
}

static FONTS: &[&[u8]] = &[
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf"),
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-Bold.ttf"),
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-Italic.ttf"),
    include_bytes!("../../fonts/JetBrainsMonoNLNerdFontMono-BoldItalic.ttf"),
];

fn main() {
    if control::cli() {
        return;
    }
    rune::run(AppSpec::<State> {
        title: "ADHD     /     Miami Vice".into(),
        size: (1100.0, 710.0),
        min_size: Some((320.0, 200.0)),
        init,
        view,
        scenes: &[("sample", sample)],
        fonts: FONTS,
        families: ("Inter", MONO),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
    });
}

#[test]
fn scaled_cells_are_whole_pixels() {
    for scale in [1., 1.25, 1.5, 2.] {
        for points in (10..=40).step_by(2) {
            let (w, h, _) = metrics(points as f32, scale);
            assert!((w * scale).fract().abs() < 0.001);
            assert!((h * scale).fract().abs() < 0.001);
        }
    }
}
