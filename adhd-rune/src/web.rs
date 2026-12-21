use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{Pixels, TextEdit, text_input};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};
use ui::*;
struct Frame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}
fn decode(data: &str) -> Option<Frame> {
    let bytes = STANDARD.decode(data).ok()?;
    let opts = zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_core::colorspace::ColorSpace::RGBA);
    let mut decoder =
        zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(bytes), opts);
    let rgba = decoder.decode().ok()?;
    let (w, h) = decoder.dimensions()?;
    Some(Frame {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}
struct Browser {
    child: Option<Child>,
    input: Sender<Value>,
    output: Receiver<(Value, Option<Frame>)>,
}
impl Drop for Browser {
    fn drop(&mut self) {
        if let Some(mut p) = self.child.take() {
            thread::spawn(move || {
                let _ = p.wait();
            });
        }
    }
}
pub struct Web {
    pub mode: String,
    pub focus: bool,
    address: TextEdit,
    title: String,
    pixels: Pixels,
    process: Option<Browser>,
    size: (u32, u32),
    pub replies: Vec<Value>,
    pub full: bool,
    loading: bool,
    drag: Option<(f32, f32)>,
}
impl Default for Web {
    fn default() -> Self {
        Self {
            mode: String::new(),
            focus: false,
            address: TextEdit::new(""),
            title: String::new(),
            pixels: Pixels::new(),
            process: None,
            size: (0, 0),
            replies: vec![],
            full: false,
            loading: false,
            drag: None,
        }
    }
}
impl Web {
    pub fn video(&self) -> bool {
        matches!(self.mode.as_str(), "youtube" | "shorts")
    }
    pub fn send(&self, v: Value) {
        if let Some(p) = &self.process {
            let _ = p.input.send(v);
        }
    }
    pub fn close(&mut self) {
        *self = Self::default();
    }
    pub fn start(&mut self, mode: &str, wake: Waker) -> Result<(), String> {
        if self.process.is_none() {
            let mut child = Command::new("node")
                .args(["-e", include_str!("browser.cjs")])
                .env("ADHD_PROFILE", data_dir().join("Browser"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| format!("Node.js: {e}"))?;
            let mut stdin = child.stdin.take().unwrap();
            let stdout = child.stdout.take().unwrap();
            let (input, rx) = channel::<Value>();
            let (tx, output) = channel();
            thread::spawn(move || {
                for msg in rx {
                    if writeln!(stdin, "{msg}").is_err() {
                        break;
                    }
                }
            });
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(mut v) = serde_json::from_str::<Value>(&line) {
                        let frame = v["frame"].take().as_str().and_then(decode);
                        if tx.send((v, frame)).is_err() {
                            break;
                        }
                        wake();
                    }
                }
            });
            self.process = Some(Browser {
                child: Some(child),
                input,
                output,
            });
        }
        if self.mode != mode {
            self.mode = mode.into();
            self.focus = false;
            self.full = false;
            self.address.replace_text("");
        }
        Ok(())
    }
    pub fn poll(&mut self) -> bool {
        let Some(p) = &mut self.process else {
            return false;
        };
        if let Some(child) = &mut p.child
            && child.try_wait().ok().flatten().is_some()
        {
            self.process = None;
            self.title = "Chromium unavailable".into();
            self.loading = false;
            return true;
        }
        let mut changed = false;
        while let Ok((v, frame)) = p.output.try_recv() {
            changed = true;
            // Acknowledge only presented frames so Chromium limits frames in flight.
            if v["seq"].is_number() {
                if let Some(frame) = frame {
                    self.pixels.replace(frame.width, frame.height, frame.rgba);
                }
                let _ = p.input.send(json!({"tool":"ack","frame":v["seq"]}));
            } else if v["id"].is_number() {
                self.replies.push(v)
            } else {
                if let Some(title) = v["title"].as_str() {
                    self.title = title.into();
                }
                if let Some(url) = v["url"].as_str()
                    && !self.address.focused
                {
                    self.address
                        .replace_text(if url == "about:blank" { "" } else { url });
                }
                if let Some(loading) = v["loading"].as_bool() {
                    self.loading = loading;
                }
            }
        }
        changed
    }
    pub fn key(&mut self, e: &KeyEvent) {
        let key = match &e.key {
            Key::Text(t) => t.to_string(),
            Key::Command(c) => c.to_string(),
            Key::Up => "ArrowUp".into(),
            Key::Down => "ArrowDown".into(),
            Key::Left => "ArrowLeft".into(),
            Key::Right => "ArrowRight".into(),
            k => format!("{k:?}"),
        };
        self.send(json!({"tool":"browser_press","args":{"key":key,"modifiers":e.mods.alt as u8+2*e.mods.ctrl as u8+8*e.mods.shift as u8}}));
    }
    fn navigate(s: &mut State, tx: &mut Tx) {
        s.web.send(json!({"tool":if s.web.video(){"youtube"}else{"browser_navigate"},"args":{"url":s.web.address.text,"shorts":s.web.mode=="shorts"}}));
        tx.blur();
    }
    pub fn view(&self, s: &State) -> El {
        let video = self.video();
        let shorts = self.mode == "shorts";
        let cfg = &s.fx.cfg;
        let w = if self.full {
            s.width - 40.
        } else if video {
            (s.width * cfg.size[shorts as usize] as f32 / 100.)
                .max(260.)
                .min(s.width - 40.)
        } else {
            (s.width * 0.45).max(330.).min(s.width * 0.8)
        };
        let h = if self.full || !video {
            s.height - 122.
        } else {
            (w * if shorts { 1.77 } else { 0.5625 } + 74.).min(s.height - 122.)
        };
        let mut pane = col()
            .size(w, h.max(80.))
            .fill(color(BAR))
            .radius(8.)
            .padding(4.)
            .gap(3.);
        if self.full || video && !cfg.wrap {
            let (x, y) = self.drag.unwrap_or((
                if cfg.corner.is_multiple_of(2) {
                    20.
                } else {
                    s.width - 20. - w
                },
                if cfg.corner < 2 {
                    20.
                } else {
                    s.height - 102. - h
                },
            ));
            pane = pane.absolute(x, y);
        }
        let mut strip = row().w_full().center_y().child(btn("‹", false, |s, _| {
            s.web.send(json!({"tool":"browser_back"}))
        }));
        strip = strip.child(
            label(
                if self.loading {
                    "● Loading"
                } else if self.title.is_empty() {
                    "AGENT"
                } else {
                    &self.title
                },
                CYAN,
            )
            .grow(1.)
            .min_w(0.)
            .on_drag(move |s: &mut State, d, _| {
                if !video || s.web.full || s.fx.cfg.wrap {
                    return;
                }
                let right = s.width - 20. - w;
                let bottom = s.height - 102. - h;
                let x = if s.fx.cfg.corner % 2 == 1 { right } else { 20. };
                let y = if s.fx.cfg.corner >= 2 { bottom } else { 20. };
                let x = (x + d.dx).clamp(20., right.max(20.));
                let y = (y + d.dy).clamp(20., bottom.max(20.));
                s.web.drag = Some((x, y));
                if matches!(d.phase, rune::Phase::Up) {
                    s.web.drag = None;
                    s.fx.cfg.corner = usize::from(x + w * 0.5 > s.width * 0.5)
                        + 2 * usize::from(y + h * 0.5 > (s.height - 82.) * 0.5);
                    s.fx.save();
                }
            }),
        );
        if video {
            strip = strip
                .child(btn(
                    if cfg.wrap { "Wrap" } else { "Float" },
                    false,
                    |s, _| {
                        s.fx.cfg.wrap = !s.fx.cfg.wrap;
                        s.fx.save()
                    },
                ))
                .child(btn("⛶", false, |s, _| s.web.full = !s.web.full));
        }
        pane = pane.child(strip.child(btn("×", false, |s, tx| {
            s.web.close();
            tx.blur()
        })));
        let mut addr = row()
            .center_y()
            .child(
                text_input(&self.address, TextStyle::new(13., 400.))
                    .key("address")
                    .label("Address")
                    .single_line()
                    .grow(1.)
                    .min_w(0.)
                    .h(26.)
                    .color(color(DIM))
                    .placeholder(
                        if video {
                            "Paste a YouTube link"
                        } else {
                            "Search or enter a URL"
                        },
                        color(DIM),
                    )
                    .on_edit(|s: &mut State| &mut s.web.address)
                    .on_submit(Self::navigate),
            )
            .child(btn("Go", true, Self::navigate));
        if video {
            addr = addr
                .child(btn(
                    if shorts { "Video" } else { "Shorts" },
                    false,
                    move |s, tx| s.show(if shorts { "youtube" } else { "shorts" }, tx),
                ))
                .child(label("◢", ACCENT).on_drag(move |s: &mut State, d, _| {
                    let i = shorts as usize;
                    if matches!(d.phase, rune::Phase::Down) {
                        d.data = s.fx.cfg.size[i] as f32;
                    }
                    s.fx.cfg.size[i] = (d.data + d.dx * 100. / s.width)
                        .clamp(10., if shorts { 60. } else { 80. })
                        as u16;
                    if matches!(d.phase, rune::Phase::Up) {
                        s.fx.save()
                    }
                }));
        }
        let surface = el()
            .key("web")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .pixels(&self.pixels)
            .on_layout_tx(|s: &mut State, [_, _, w, h], _| {
                let size = (w.max(1.) as u32, h.max(1.) as u32);
                if size != s.web.size {
                    s.web.size = size;
                    s.web
                        .send(json!({"tool":"resize","width":size.0,"height":size.1}));
                }
            })
            .on_drag(|s: &mut State, d, tx| {
                tx.blur();
                s.web.focus = true;
                let kind = match d.phase {
                    rune::Phase::Down => "mousePressed",
                    rune::Phase::Move => "mouseMoved",
                    rune::Phase::Up => "mouseReleased",
                };
                s.web
                    .send(json!({"tool":"mouse","x":d.x,"y":d.y,"kind":kind}))
            })
            .on_wheel(move |s: &mut State, e, _| {
                if shorts {
                    let key = if e.dy < 0. { "ArrowDown" } else { "ArrowUp" };
                    s.web
                        .send(json!({"tool":"browser_press","args":{"key":key}}));
                } else {
                    s.web
                        .send(json!({"tool":"wheel","x":e.x,"y":e.y,"dy":-e.dy}));
                }
                true
            });
        pane.child(addr).child(surface)
    }
}
impl State {
    pub fn show(&mut self, mode: &str, tx: &mut Tx) {
        tx.blur();
        self.web.focus = false;
        if mode == "settings" {
            self.fx.panel = !self.fx.panel;
            return;
        }
        self.fx.panel = false;
        if mode == "notes" {
            self.web.close();
            self.notes.open = !self.notes.open;
            if self.notes.open && !self.notes.preview {
                tx.focus_when_shown("note", false)
            }
            return;
        }
        self.notes.open = false;
        if self.web.mode == mode {
            self.web.close();
            return;
        }
        if let Some(wake) = self.wake.clone()
            && let Err(e) = self.web.start(mode, wake)
        {
            self.notice(e);
            return;
        }
        if mode == "browser" {
            self.web.send(json!({"tool":"browser_open"}));
            tx.focus_when_shown("address", false);
        } else {
            tx.read_clipboard(|s: &mut State, c, tx| {
                if !s.web.video() {
                    return;
                }
                let url = c.text().trim();
                let url = if url.contains("youtu.be/") || url.contains("youtube.com/") {
                    url
                } else {
                    ""
                };
                let shorts = s.web.mode == "shorts" || url.contains("/shorts/");
                if shorts {
                    s.web.mode = "shorts".into();
                }
                if shorts || !url.is_empty() {
                    s.web
                        .send(json!({"tool":"youtube","args":{"url":url,"shorts":shorts}}));
                } else {
                    s.web.send(json!({"tool":"youtube","args":{}}));
                    tx.focus("address", false);
                }
            });
        }
    }
}
