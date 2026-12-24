//! The typing sounds, `sound.h`: five short cues, computed once and mixed by the audio callback.
//!
//! A thread owns the audio device, so opening it never holds up the window, and pauses it when
//! nothing has played for a while.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Key,
    Back,
    Enter,
    Clear,
    Paste,
}

const CUES: usize = 5;
const RATE: f32 = 48000.0;

pub struct Sound {
    device: Option<device::Device>,
    enabled: bool,
    volume: u16,
    last: [f64; CUES],
    notes: u32,
}

impl Sound {
    /// No device, for tests and snapshots.
    pub fn silent() -> Sound {
        Sound {
            device: None,
            enabled: false,
            volume: 0,
            last: [-1.0; CUES],
            notes: 0,
        }
    }

    pub fn start(volume: u16, enabled: bool) -> Sound {
        Sound {
            device: device::Device::open(),
            enabled,
            volume,
            ..Sound::silent()
        }
    }

    pub fn available(&self) -> bool {
        self.device.as_ref().is_some_and(device::Device::works)
    }

    pub fn enabled(&self) -> bool {
        self.enabled && self.available()
    }

    pub fn enable(&mut self, on: bool) {
        self.enabled = on;
    }

    pub fn set_volume(&mut self, percent: u16) {
        self.volume = percent;
    }

    /// When a cue last played, so the beat detector can ignore ADHD's own sounds.
    #[allow(dead_code)]
    pub fn last(&self) -> f64 {
        self.last.iter().copied().fold(-1.0, f64::max)
    }

    pub fn play(&mut self, cue: Cue, t: f64) {
        let gap = match cue {
            Cue::Clear => 0.38,
            Cue::Enter => 0.085,
            _ => 0.046,
        };
        if !self.enabled || self.volume == 0 || t - self.last[cue as usize] < gap {
            return;
        }
        let Some(device) = &self.device else { return };
        self.last[cue as usize] = t;
        let mut pitch = 1.0;
        if cue == Cue::Key {
            // Five close pitches in turn keep fast typing from sounding like a machine.
            pitch = 0.95 + 0.025 * (self.notes * 3 % 5) as f32;
            self.notes = self.notes.wrapping_add(1);
        }
        device.play(Voice {
            cue,
            at: 0.0,
            pitch,
            gain: self.volume as f32 / 50.0,
        });
    }
}

/// A cue that is playing.
struct Voice {
    cue: Cue,
    at: f32,
    pitch: f32,
    gain: f32,
}

#[cfg_attr(not(feature = "sound"), allow(dead_code))]
fn clips() -> [Vec<f32>; CUES] {
    let mut seed = 4321u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let lengths = [0.038, 0.058, 0.145, 0.19, 0.085];
    std::array::from_fn(|cue| {
        let n = (lengths[cue] * RATE) as usize;
        let mut noise = 0.0;
        (0..n)
            .map(|i| {
                let (t, u) = (i as f32 / RATE, i as f32 / (n - 1) as f32);
                noise = 0.79 * noise + 0.21 * random();
                let tone = |hz: f32, sweep: f32| {
                    (std::f32::consts::TAU * t * (hz + sweep * u * 0.5)).sin()
                };
                let s = match cue {
                    0 => 0.014 * tone(620.0, -210.0) + 0.007 * tone(1530.0, -350.0) + 0.034 * noise,
                    1 => 0.019 * tone(490.0, -265.0) + 0.024 * noise,
                    2 => {
                        0.032 * tone(245.0, -145.0)
                            + 0.014 * tone(659.0, 0.0)
                            + 0.009 * tone(988.0, 0.0) * u * 3.0
                    }
                    3 => 0.025 * tone(350.0, -230.0) + 0.04 * noise + 0.009 * tone(523.0, -270.0),
                    _ => 0.015 * tone(440.0, 210.0) + 0.009 * tone(660.0, 315.0),
                };
                let attack = (t / 0.002).min(1.0);
                s * attack * attack * (1.0 - u) * (1.0 - u) * (-1.7 * u).exp()
            })
            .collect()
    })
}

/// Adds every voice to `out`, frames of `channels` samples, and drops the finished ones.
#[cfg_attr(not(feature = "sound"), allow(dead_code))]
fn mix(
    out: &mut [f32],
    channels: usize,
    rate: f32,
    clips: &[Vec<f32>; CUES],
    voices: &mut Vec<Voice>,
) {
    out.fill(0.0);
    for voice in voices.iter_mut() {
        let clip = &clips[voice.cue as usize];
        let step = voice.pitch * RATE / rate;
        for frame in out.chunks_mut(channels) {
            let i = voice.at as usize;
            let Some(a) = clip.get(i) else { break };
            let b = clip.get(i + 1).unwrap_or(&0.0);
            let s = (a + (b - a) * voice.at.fract()) * voice.gain;
            frame.iter_mut().for_each(|out| *out += s);
            voice.at += step;
        }
    }
    voices.retain(|v| (v.at as usize) < clips[v.cue as usize].len());
}

#[cfg(feature = "sound")]
mod device {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::time::Duration;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

    use super::{Voice, clips, mix};

    /// Voices at once, as many as the C++ ADHD has.
    const VOICES: usize = 6;

    pub struct Device {
        tx: Sender<Voice>,
        works: Arc<AtomicBool>,
    }

    impl Device {
        pub fn open() -> Option<Device> {
            let (tx, rx) = channel();
            // Until the device says otherwise it works, so the footer does not flicker.
            let works = Arc::new(AtomicBool::new(true));
            let flag = works.clone();
            std::thread::Builder::new()
                .name("sound".into())
                .spawn(move || run(&rx, &flag))
                .ok()?;
            Some(Device { tx, works })
        }

        pub fn works(&self) -> bool {
            self.works.load(Ordering::Relaxed)
        }

        pub fn play(&self, voice: Voice) {
            let _ = self.tx.send(voice);
        }
    }

    /// Passes voices on to the callback until the window closes. Opens the device again after it
    /// failed, as when headphones are unplugged.
    fn run(rx: &Receiver<Voice>, works: &AtomicBool) {
        let failed = Arc::new(AtomicBool::new(false));
        let mut output = open(&failed);
        works.store(output.is_some(), Ordering::Relaxed);
        let mut playing = false;
        loop {
            let voice = if playing {
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(voice) => voice,
                    Err(RecvTimeoutError::Timeout) => {
                        // An idle device costs a wakeup every few milliseconds.
                        playing = output.as_ref().is_some_and(|(s, _)| s.pause().is_err());
                        if playing {
                            output = None;
                            playing = false;
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(voice) => voice,
                    Err(_) => return,
                }
            };
            if output.is_none() || failed.swap(false, Ordering::Relaxed) {
                output = open(&failed);
                works.store(output.is_some(), Ordering::Relaxed);
                playing = false;
            }
            let Some((stream, voices)) = &output else {
                continue;
            };
            let _ = voices.send(voice);
            if !playing {
                playing = stream.play().is_ok();
            }
        }
    }

    fn open(failed: &Arc<AtomicBool>) -> Option<(Stream, Sender<Voice>)> {
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        let format = config.sample_format();
        let config: StreamConfig = config.into();
        let (tx, rx) = channel();
        let failed = failed.clone();
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, &config, rx, failed),
            SampleFormat::I16 => build::<i16>(&device, &config, rx, failed),
            SampleFormat::I32 => build::<i32>(&device, &config, rx, failed),
            SampleFormat::U16 => build::<u16>(&device, &config, rx, failed),
            _ => None,
        }?;
        Some((stream, tx))
    }

    fn build<T: SizedSample + FromSample<f32>>(
        device: &cpal::Device,
        config: &StreamConfig,
        rx: Receiver<Voice>,
        failed: Arc<AtomicBool>,
    ) -> Option<Stream> {
        let clips = clips();
        let mut voices: Vec<Voice> = Vec::with_capacity(VOICES);
        let mut buffer: Vec<f32> = Vec::new();
        let (channels, rate) = (config.channels as usize, config.sample_rate.0 as f32);
        device
            .build_output_stream(
                config,
                move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                    while let Ok(voice) = rx.try_recv() {
                        if voices.len() < VOICES {
                            voices.push(voice);
                        }
                    }
                    buffer.resize(out.len(), 0.0);
                    mix(&mut buffer, channels, rate, &clips, &mut voices);
                    for (out, s) in out.iter_mut().zip(&buffer) {
                        *out = T::from_sample(*s);
                    }
                },
                move |_| failed.store(true, Ordering::Relaxed),
                None,
            )
            .ok()
    }
}

/// Without the `sound` feature there is no device.
#[cfg(not(feature = "sound"))]
mod device {
    pub struct Device;

    impl Device {
        pub fn open() -> Option<Device> {
            None
        }

        pub fn works(&self) -> bool {
            false
        }

        pub fn play(&self, _: super::Voice) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_plays_once_on_every_channel() {
        let clips = clips();
        let mut voices = vec![Voice {
            cue: Cue::Enter,
            at: 0.0,
            pitch: 1.0,
            gain: 1.0,
        }];
        let mut out = vec![9.0; 44100 / 5 * 2];
        mix(&mut out, 2, 44100.0, &clips, &mut voices);
        assert!(voices.is_empty());
        assert!(out.chunks(2).all(|f| f[0] == f[1]));
        let peak = out.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((0.005..0.2).contains(&peak), "peak {peak}");
        assert_eq!(*out.last().unwrap(), 0.0);
    }
}
