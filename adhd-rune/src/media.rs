use super::*;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};

// Keep synthesis and all blocking desktop calls off Rune's render thread.
#[derive(Default)]
pub struct Sound(Option<SyncSender<(usize, f32)>>);
impl Sound {
    pub fn play(&mut self, k: usize, v: f32) {
        if v <= 0. {
            return;
        }
        let sender = self.0.get_or_insert_with(|| {
            let (tx, rx) = mpsc::sync_channel::<(usize, f32)>(4);
            thread::spawn(move || {
                let mut player: Option<Child> = None;
                while let Ok((k, vol)) = rx.recv() {
                    if player.is_none() {
                        player = Command::new("paplay")
                            .args([
                                "--raw",
                                "--channels=1",
                                "--rate=24000",
                                "--format=s16le",
                                "--latency-msec=25",
                                "--stream-name=ADHD",
                            ])
                            .stdin(Stdio::piped())
                            .spawn()
                            .ok();
                    }
                    let mut bytes = vec![];
                    for i in 0..[700, 2300, 1450, 900, 3300][k] {
                        let t = i as f32 / 24000.;
                        let hz = [1280., 360., 760., 620., 185.][k];
                        let value = (std::f32::consts::TAU * hz * t * (1. - t * 2.)).sin()
                            * (-t * if k == 0 { 155. } else { 40. }).exp()
                            * vol
                            * 8500.;
                        bytes.extend((value as i16).to_le_bytes());
                    }
                    if let Some(p) = &mut player
                        && p.stdin.as_mut().unwrap().write_all(&bytes).is_err()
                    {
                        let _ = p.wait();
                        player = None;
                    }
                }
                if let Some(mut p) = player {
                    let _ = p.wait();
                }
            });
            tx
        });
        let _ = sender.try_send((k, v));
    }
}
#[derive(Default)]
pub struct Media {
    pub title: String,
    pub playing: bool,
    monitor: Option<Child>,
    beats: Option<Receiver<f32>>,
    info: Option<Receiver<(String, bool)>>,
    last: Option<Instant>,
}
fn dbus(args: &[&str]) -> String {
    Command::new("qdbus6")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}
fn player() -> Option<String> {
    dbus(&[])
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("org.mpris.MediaPlayer2."))
        .min_by_key(|l| !l.to_lowercase().contains("spotify"))
        .map(String::from)
}
fn call(name: &str, method: &str) -> String {
    dbus(&[
        name,
        "/org/mpris/MediaPlayer2",
        &format!("org.mpris.MediaPlayer2.Player.{method}"),
    ])
}
impl Media {
    fn stop(&mut self) {
        if let Some(mut p) = self.monitor.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        self.beats = None;
    }
    fn monitor(&mut self, wake: Waker) {
        let Ok(mut p) = Command::new("parec")
            .args([
                "--device=@DEFAULT_MONITOR@",
                "--channels=1",
                "--format=s16le",
                "--rate=8000",
                "--latency-msec=40",
            ])
            .stdout(Stdio::piped())
            .spawn()
        else {
            return;
        };
        let mut input = p.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(2);
        self.monitor = Some(p);
        self.beats = Some(rx);
        thread::spawn(move || {
            let mut buf = [0u8; 640];
            let mut avg = 0.01;
            let mut last = Instant::now();
            while input.read_exact(&mut buf).is_ok() {
                let energy = (buf
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| (i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).powi(2))
                    .sum::<f32>()
                    / 320.)
                    .sqrt();
                if energy > avg * 1.36 && energy > 0.024 && last.elapsed().as_millis() > 210 {
                    last = Instant::now();
                    let _ = tx.try_send((energy * 7.).clamp(0.4, 1.));
                    wake();
                }
                avg = 0.91 * avg + 0.09 * energy;
            }
        });
    }
    pub fn poll(&mut self, fx: &mut effects::Effects, wake: Option<Waker>) -> bool {
        let Some(wake) = wake else { return false };
        let mut changed = false;
        if let Some(rx) = &self.info
            && let Ok((title, playing)) = rx.try_recv()
        {
            self.title = title;
            self.playing = playing;
            self.info = None;
            changed = true;
        }
        if !fx.cfg.sync || !fx.cfg.visual {
            self.stop();
            fx.beat = 0.;
        }
        if let Some(rx) = &self.beats {
            while let Ok(v) = rx.try_recv() {
                fx.beat = v;
                changed = true;
            }
        }
        if self.last.is_none_or(|t| t.elapsed().as_secs_f32() > 2.) {
            self.last = Some(Instant::now());
            if fx.cfg.sync && fx.cfg.visual && self.monitor.is_none() {
                self.monitor(wake.clone());
            }
            if self.info.is_none() {
                let (tx, rx) = mpsc::channel();
                self.info = Some(rx);
                thread::spawn(move || {
                    let info = player()
                        .map(|p| {
                            let meta = call(&p, "Metadata");
                            let field = |name: &str| {
                                meta.lines()
                                    .find_map(|l| l.trim().strip_prefix(name))
                                    .unwrap_or("")
                                    .trim()
                            };
                            let title = [field("xesam:title:"), field("xesam:artist:")]
                                .into_iter()
                                .filter(|v| !v.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            (title, call(&p, "PlaybackStatus") == "Playing")
                        })
                        .unwrap_or_default();
                    let _ = tx.send(info);
                    wake();
                });
            }
        }
        changed
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        self.stop()
    }
}
impl State {
    pub fn music(&mut self, action: &str) -> String {
        match action {
            "sync" | "sync_on" | "sync_off" => {
                self.fx.cfg.sync = if action == "sync" {
                    !self.fx.cfg.sync
                } else {
                    action == "sync_on"
                };
                self.fx.save();
            }
            "status" => {}
            "open" if !self.media.title.is_empty() => {}
            "open" | "play" | "pause" | "next" | "previous" | "toggle" => {
                let method = match action {
                    "play" => "Play",
                    "pause" => "Pause",
                    "next" => "Next",
                    "previous" => "Previous",
                    _ => "PlayPause",
                };
                thread::spawn(move || {
                    if let Some(p) = player() {
                        call(&p, method);
                    } else {
                        let _ = Command::new("xdg-open").arg("spotify:").status();
                    }
                });
            }
            _ => return "Unknown music action".into(),
        }
        format!(
            "{} · {} · Beat sync {}",
            if self.media.title.is_empty() {
                "No track"
            } else {
                &self.media.title
            },
            if self.media.playing {
                "Playing"
            } else {
                "Paused"
            },
            if self.fx.cfg.sync { "on" } else { "off" }
        )
    }
}
