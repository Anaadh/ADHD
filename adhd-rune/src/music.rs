//! Music, `music.h`: what a music app is playing, and the beats in the sound the computer plays.
//!
//! | | the song and its controls | the sound |
//! |---|---|---|
//! | Windows | the media controls every player reports to | loopback capture |
//! | Linux | `playerctl` (MPRIS) | `parec`, of PulseAudio or PipeWire |
//! | macOS | Spotify or Music, by AppleScript | a loopback device such as BlackHole |
//!
//! Everything runs on threads that sleep until there is something to do. The sound is captured
//! only while beat sync needs it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
}

/// A song. Its position was read at `read`.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub position: f64,
    pub duration: f64,
    pub read: Instant,
}

impl Song {
    pub fn now(&self) -> f64 {
        let moved = if self.playing {
            self.read.elapsed().as_secs_f64()
        } else {
            0.0
        };
        let at = self.position + moved;
        if self.duration > 0.0 {
            at.min(self.duration)
        } else {
            at
        }
    }

    /// Title and artist in one line.
    pub fn line(&self) -> String {
        match (self.title.as_str(), self.artist.as_str()) {
            ("", artist) => artist.into(),
            (title, "") => title.into(),
            (title, artist) => format!("{title}  \u{b7}  {artist}"),
        }
    }
}

/// `main.cpp` `clockText`.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// What the capture thread has heard.
#[derive(Default)]
struct Heard {
    beats: Vec<Instant>,
    level: f32,
}

#[derive(Default)]
pub struct Music {
    song: Arc<Mutex<Option<Song>>>,
    commands: Option<Sender<Command>>,
    heard: Arc<Mutex<Heard>>,
    listen: Arc<AtomicBool>,
    listener: Option<std::thread::Thread>,
}

impl Music {
    /// Starts the threads. `wake` is called when the song changes.
    pub fn start(wake: rune::Waker) -> Music {
        let mut music = Music::default();
        let (tx, rx) = channel();
        let song = music.song.clone();
        let report = move |new: Option<Song>| {
            let Ok(mut song) = song.lock() else { return };
            let differs = |a: &Song, b: &Song| {
                (a.playing, &a.title, &a.artist) != (b.playing, &b.title, &b.artist)
                    || (a.now() - b.now()).abs() > 1.5
                    || (a.duration - b.duration).abs() > 0.5
            };
            let changed = match (&*song, &new) {
                (Some(a), Some(b)) => differs(a, b),
                (None, None) => false,
                _ => true,
            };
            if changed {
                *song = new;
                drop(song);
                wake();
            }
        };
        let started = std::thread::Builder::new()
            .name("music".into())
            .spawn(move || player::run(&rx, report));
        music.commands = started.is_ok().then_some(tx);
        let (heard, listen) = (music.heard.clone(), music.listen.clone());
        music.listener = std::thread::Builder::new()
            .name("beats".into())
            .spawn(move || {
                loop {
                    while !listen.load(Ordering::Relaxed) {
                        std::thread::park();
                    }
                    let mut finder = Finder::default();
                    sound::capture(&listen, |samples, rate| finder.hear(samples, rate, &heard));
                    if let Ok(mut heard) = heard.lock() {
                        *heard = Heard::default();
                    }
                    // The device changed or is missing: try again a little later.
                    std::thread::park_timeout(Duration::from_secs(2));
                }
            })
            .ok()
            .map(|handle| handle.thread().clone());
        music
    }

    /// A song that nothing plays, for snapshots.
    pub fn sample(song: Song) -> Music {
        Music {
            song: Arc::new(Mutex::new(Some(song))),
            commands: Some(channel().0),
            ..Music::default()
        }
    }

    /// Whether this window follows music at all. Tests and snapshots do not.
    pub fn on(&self) -> bool {
        self.commands.is_some()
    }

    pub fn song(&self) -> Option<Song> {
        self.song.lock().ok()?.clone()
    }

    pub fn send(&self, command: Command) {
        if let Some(tx) = &self.commands {
            let _ = tx.send(command);
        }
    }

    /// Captures the sound from now on, or no longer.
    pub fn listen(&self, on: bool) {
        if self.listen.swap(on, Ordering::Relaxed) != on
            && on
            && let Some(thread) = &self.listener
        {
            thread.unpark();
        }
    }

    /// The beats since the last call, oldest first, and how loud the music is, 0 to 1.
    pub fn heard(&self) -> (Vec<Instant>, f32) {
        match self.heard.lock() {
            Ok(mut heard) => (std::mem::take(&mut heard.beats), heard.level),
            Err(_) => (Vec::new(), 0.0),
        }
    }
}

/// `music.h` `capture`: keeps a low band, the kick drum and the bass, and finds a beat when its
/// energy jumps above the recent average.
struct Finder {
    low: f32,
    filled: usize,
    all: f64,
    bass: f64,
    /// Bass energy of the last 1.5 s.
    history: std::collections::VecDeque<f32>,
    peak_all: f32,
    peak_bass: f32,
    since: f32,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder {
            low: 0.0,
            filled: 0,
            all: 0.0,
            bass: 0.0,
            history: Default::default(),
            peak_all: 1e-4,
            peak_bass: 1e-4,
            since: 1.0,
        }
    }
}

impl Finder {
    /// Takes mono samples.
    fn hear(&mut self, samples: impl Iterator<Item = f32>, rate: f32, heard: &Mutex<Heard>) {
        let keep = 1.0 - (-std::f32::consts::TAU * 150.0 / rate).exp();
        // About 11.6 ms a block.
        let block = (rate / 86.0) as usize;
        for x in samples {
            self.low += (x - self.low) * keep;
            self.all += (x * x) as f64;
            self.bass += (self.low * self.low) as f64;
            self.filled += 1;
            if self.filled < block {
                continue;
            }
            let [all, bass] = [self.all, self.bass].map(|sum| (sum / block as f64).sqrt() as f32);
            (self.filled, self.all, self.bass) = (0, 0.0, 0.0);
            // Peaks that fall slowly make the levels independent of the volume.
            self.peak_all = all.max(self.peak_all * 0.9995);
            self.peak_bass = bass.max(self.peak_bass * 0.9995);
            let average = self.history.iter().sum::<f32>() / self.history.len().max(1) as f32;
            self.since += block as f32 / rate;
            let beat = self.history.len() > 40
                && bass > average * 1.45
                && bass > self.peak_bass * 0.3
                && bass > 0.004
                && self.since > 0.28;
            self.history.push_back(bass);
            if self.history.len() > 130 {
                self.history.pop_front();
            }
            if beat {
                self.since = 0.0;
            }
            if let Ok(mut heard) = heard.lock() {
                heard.level = if all > 0.0005 {
                    (all / self.peak_all).min(1.0)
                } else {
                    0.0
                };
                if beat && heard.beats.len() < 16 {
                    heard.beats.push(Instant::now());
                }
            }
        }
    }
}

/// Reads the song from the media controls that Spotify and other players report to.
#[cfg(windows)]
mod player {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::core::Result;

    use super::*;

    /// 100-nanosecond steps, as Windows counts time.
    const TICKS: f64 = 1e7;
    /// Seconds from 1601, where Windows starts to count, to 1970.
    const EPOCH: f64 = 11_644_473_600.0;

    pub fn run(rx: &Receiver<Command>, report: impl Fn(Option<Song>)) {
        let mut manager: Option<Manager> = None;
        loop {
            let command = match rx.recv_timeout(Duration::from_millis(1000)) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if manager.is_none() {
                manager = Manager::RequestAsync().and_then(|wait| wait.join()).ok();
            }
            let Some(m) = &manager else { continue };
            let session = pick(m);
            if let (Some(session), Some(command)) = (&session, command) {
                let _ = send(session, command);
                // The player needs a moment to report the change.
                std::thread::sleep(Duration::from_millis(250));
            }
            match session.map(|s| read(&s)).transpose() {
                Ok(song) => report(song),
                Err(_) => {
                    manager = None;
                    report(None);
                }
            }
        }
    }

    /// Spotify first, then whatever Windows calls current.
    fn pick(manager: &Manager) -> Option<Session> {
        let spotify = manager.GetSessions().ok().and_then(|all| {
            all.into_iter().find(|s| {
                s.SourceAppUserModelId()
                    .is_ok_and(|id| id.to_string_lossy().to_lowercase().contains("spotify"))
            })
        });
        spotify.or_else(|| manager.GetCurrentSession().ok())
    }

    fn send(session: &Session, command: Command) -> Result<bool> {
        match command {
            Command::Toggle => session.TryTogglePlayPauseAsync(),
            Command::Play => session.TryPlayAsync(),
            Command::Pause => session.TryPauseAsync(),
            Command::Next => session.TrySkipNextAsync(),
            Command::Previous => session.TrySkipPreviousAsync(),
        }?
        .join()
    }

    fn read(session: &Session) -> Result<Song> {
        let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
        let (title, artist) = session
            .TryGetMediaPropertiesAsync()?
            .join()
            .and_then(|p| Ok((p.Title()?.to_string_lossy(), p.Artist()?.to_string_lossy())))
            .unwrap_or_default();
        let line = session.GetTimelineProperties()?;
        let start = line.StartTime()?.Duration;
        let duration = (line.EndTime()?.Duration - start) as f64 / TICKS;
        let mut position = (line.Position()?.Duration - start) as f64 / TICKS;
        // The position is from when the player last reported it.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        let age = now + EPOCH - line.LastUpdatedTime()?.UniversalTime as f64 / TICKS;
        if playing && (0.0..3600.0).contains(&age) {
            position += age;
        }
        Ok(Song {
            playing,
            title,
            artist,
            position: position.clamp(0.0, duration.max(0.0)),
            duration,
            read: Instant::now(),
        })
    }
}

/// Follows a helper program that prints a line for every change, so nothing is polled.
#[cfg(not(windows))]
mod player {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};

    use super::*;

    /// Between the fields of a line; no title contains it.
    const FIELD: char = '\u{1f}';

    struct Follower(Child);

    impl Drop for Follower {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    pub fn run(rx: &Receiver<Command>, report: impl Fn(Option<Song>) + Send + Clone + 'static) {
        let mut follower: Option<Follower> = None;
        loop {
            let ended = follower
                .as_mut()
                .is_none_or(|f| !matches!(f.0.try_wait(), Ok(None)));
            if ended {
                follower = follow(report.clone());
            }
            // A missing or ended helper is tried again after a while.
            match rx.recv_timeout(Duration::from_secs(30)) {
                Ok(command) => {
                    if let Ok(mut child) = os::command(command)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        let _ = child.wait();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn follow(report: impl Fn(Option<Song>) + Send + 'static) -> Option<Follower> {
        let mut command = os::follow();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = if os::ON_STDERR {
            command.stderr(Stdio::piped())
        } else {
            command.stdout(Stdio::piped())
        }
        .spawn()
        .ok()?;
        let lines: Box<dyn BufRead + Send> = if os::ON_STDERR {
            Box::new(BufReader::new(child.stderr.take()?))
        } else {
            Box::new(BufReader::new(child.stdout.take()?))
        };
        std::thread::Builder::new()
            .name("song".into())
            .spawn(move || {
                for line in lines.lines().map_while(Result::ok) {
                    report(parse(&line));
                }
                report(None);
            })
            .ok()?;
        Some(Follower(child))
    }

    /// `Playing`, title, artist, position and length in seconds. Any other line means no song.
    pub fn parse(line: &str) -> Option<Song> {
        let mut fields = line.trim_end().split(FIELD);
        let playing = match fields.next()? {
            s if s.eq_ignore_ascii_case("playing") => true,
            s if s.eq_ignore_ascii_case("paused") => false,
            _ => return None,
        };
        let mut text = || fields.next().unwrap_or_default().to_string();
        let (title, artist) = (text(), text());
        // AppleScript writes a decimal comma where the language has one.
        let mut number = || text().replace(',', ".").parse::<f64>().unwrap_or(0.0) / os::SECOND;
        let (position, duration) = (number(), number());
        Some(Song {
            playing,
            title,
            artist,
            position,
            duration,
            read: Instant::now(),
        })
    }

    #[cfg(not(target_os = "macos"))]
    mod os {
        use super::super::Command as Action;
        use std::process::Command;

        pub const ON_STDERR: bool = false;
        /// `playerctl` counts microseconds.
        pub const SECOND: f64 = 1e6;
        const PLAYERS: &str = "--player=spotify,%any";

        pub fn follow() -> Command {
            let mut c = Command::new("playerctl");
            c.args([PLAYERS, "--follow", "metadata", "--format"]);
            c.arg(
                "{{status}}\u{1f}{{title}}\u{1f}{{artist}}\u{1f}{{position}}\u{1f}{{mpris:length}}",
            );
            c
        }

        pub fn command(action: Action) -> Command {
            let mut c = Command::new("playerctl");
            c.arg(PLAYERS).arg(match action {
                Action::Toggle => "play-pause",
                Action::Play => "play",
                Action::Pause => "pause",
                Action::Next => "next",
                Action::Previous => "previous",
            });
            c
        }
    }

    #[cfg(target_os = "macos")]
    mod os {
        use super::super::Command as Action;
        use std::process::Command;

        /// AppleScript can print while it runs only with `log`, which writes to stderr.
        pub const ON_STDERR: bool = true;
        pub const SECOND: f64 = 1.0;

        /// Asks a player only if it runs, since `tell` would start it. Spotify counts a song's
        /// length in milliseconds.
        const FOLLOW: &str = r#"
set us to character id 31
set was to ""
repeat
    set line_ to "none"
    try
        if application "Spotify" is running then
            tell application "Spotify"
                if player state is not stopped then set line_ to (player state as text) & us & (name of current track) & us & (artist of current track) & us & (player position as text) & us & ((duration of current track) / 1000 as text)
            end tell
        end if
        if line_ is "none" and application "Music" is running then
            tell application "Music"
                if player state is not stopped then set line_ to (player state as text) & us & (name of current track) & us & (artist of current track) & us & (player position as text) & us & (duration of current track as text)
            end tell
        end if
    end try
    if line_ is not was then log line_
    set was to line_
    delay 1
end repeat
"#;

        pub fn follow() -> Command {
            let mut c = Command::new("osascript");
            c.args(["-e", FOLLOW]);
            c
        }

        pub fn command(action: Action) -> Command {
            let verb = match action {
                Action::Toggle => "playpause",
                Action::Play => "play",
                Action::Pause => "pause",
                Action::Next => "next track",
                Action::Previous => "previous track",
            };
            let mut c = Command::new("osascript");
            c.arg("-e").arg(format!(
                "if application \"Spotify\" is running then\ntell application \"Spotify\" to {verb}\n\
                 else if application \"Music\" is running then\ntell application \"Music\" to {verb}\nend if"
            ));
            c
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn lines_become_songs() {
            let line = format!(
                "Playing\u{1f}Song\u{1f}\u{1f}{}\u{1f}{}",
                2.0 * os::SECOND,
                9.0 * os::SECOND
            );
            let song = parse(&line).unwrap();
            assert_eq!(
                (song.playing, song.line().as_str(), song.duration),
                (true, "Song", 9.0)
            );
            assert!((2.0..3.0).contains(&song.now()));
            assert!(parse("none").is_none());
        }
    }
}

/// Hears what the computer plays, until `on` is false or the device is gone.
#[cfg(all(feature = "sound", not(target_os = "linux")))]
mod sound {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    /// WASAPI captures an output device in loopback.
    #[cfg(windows)]
    fn device() -> Option<(cpal::Device, cpal::SupportedStreamConfig)> {
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        Some((device, config))
    }

    /// CoreAudio has no loopback. Drivers that add one appear as an input device; the microphone
    /// is never used.
    #[cfg(not(windows))]
    fn device() -> Option<(cpal::Device, cpal::SupportedStreamConfig)> {
        let device = cpal::default_host().input_devices().ok()?.find(|d| {
            d.name().is_ok_and(|n| {
                ["BlackHole", "Loopback", "Soundflower"]
                    .iter()
                    .any(|known| n.contains(known))
            })
        })?;
        let config = device.default_input_config().ok()?;
        Some((device, config))
    }

    pub fn capture(on: &AtomicBool, mut hear: impl FnMut(std::vec::IntoIter<f32>, f32)) {
        let Some((device, config)) = device() else {
            return;
        };
        let (channels, rate) = (config.channels() as usize, config.sample_rate().0 as f32);
        let (tx, rx) = channel::<Option<Vec<f32>>>();
        let failed = tx.clone();
        // The audio thread only mixes to mono and passes the samples on.
        let mono = move |frame: &[f32]| frame.iter().sum::<f32>() / channels as f32;
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.into(),
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    let _ = tx.send(Some(data.chunks(channels).map(mono).collect()));
                },
                move |_| drop(failed.send(None)),
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.into(),
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    let frame = |f: &[i16]| {
                        f.iter().map(|s| *s as f32 / 32768.0).sum::<f32>() / channels as f32
                    };
                    let _ = tx.send(Some(data.chunks(channels).map(frame).collect()));
                },
                move |_| drop(failed.send(None)),
                None,
            ),
            _ => return,
        };
        let Ok(stream) = stream else { return };
        if stream.play().is_err() {
            return;
        }
        while on.load(Ordering::Relaxed) {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(Some(samples)) => hear(samples.into_iter(), rate),
                // Loopback is silent while nothing plays.
                Err(RecvTimeoutError::Timeout) => hear(Vec::new().into_iter(), rate),
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// PulseAudio and PipeWire offer each output as a source to record from; `parec` comes with both.
#[cfg(target_os = "linux")]
mod sound {
    use std::io::Read;
    use std::process::{Command, Stdio};

    use super::*;

    const RATE: f32 = 22050.0;

    pub fn capture(on: &AtomicBool, mut hear: impl FnMut(std::vec::IntoIter<f32>, f32)) {
        let child = Command::new("parec")
            .args([
                "--device=@DEFAULT_MONITOR@",
                "--format=s16le",
                "--channels=1",
                "--rate=22050",
            ])
            .args([
                "--latency-msec=20",
                "--client-name=ADHD",
                "--stream-name=Beat sync",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return };
        if let Some(mut out) = child.stdout.take() {
            let mut bytes = [0u8; 882];
            while on.load(Ordering::Relaxed) && out.read_exact(&mut bytes).is_ok() {
                let samples: Vec<f32> = bytes
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
                    .collect();
                hear(samples.into_iter(), RATE);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(all(not(feature = "sound"), not(target_os = "linux")))]
mod sound {
    pub fn capture(_: &std::sync::atomic::AtomicBool, _: impl FnMut(std::vec::IntoIter<f32>, f32)) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kick drum twice a second over a quiet tone.
    #[test]
    fn a_kick_drum_is_a_beat() {
        let rate = 48000.0;
        let heard = Mutex::new(Heard::default());
        let mut finder = Finder::default();
        let samples = (0..(rate * 6.0) as usize).map(|i| {
            let t = i as f32 / rate;
            let kick = (std::f32::consts::TAU * 60.0 * t).sin() * (-(t % 0.5) * 18.0).exp();
            kick * 0.6 + (std::f32::consts::TAU * 900.0 * t).sin() * 0.05
        });
        finder.hear(samples, rate, &heard);
        let heard = heard.lock().unwrap();
        assert!(
            (9..=12).contains(&heard.beats.len()),
            "{} beats",
            heard.beats.len()
        );
        assert!(heard.level > 0.0);
    }
}
