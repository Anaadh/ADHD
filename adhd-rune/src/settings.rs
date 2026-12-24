//! The effect settings and their file, `settings.h`: the same keys, limits and INI format as the
//! C++ ADHD, so both read each other's file on Windows.

use std::path::PathBuf;

/// The settings, in the order of the C++ `Settings::Id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Id {
    Shake,
    Particles,
    Blur,
    Volume,
    Glow,
    Level,
    Scene,
    Visual,
    Audio,
    ShakeOn,
    BeatSync,
}

pub const COUNT: usize = 11;
/// The settings the panel's sliders change: ids 0 to 4.
pub const SLIDERS: [Id; 5] = [Id::Shake, Id::Particles, Id::Blur, Id::Volume, Id::Glow];
pub const DEFAULTS: [u16; COUNT] = [100, 100, 100, 50, 100, 1, 0, 1, 1, 1, 1];
pub const LIMITS: [u16; COUNT] = [200, 200, 200, 100, 200, 2, 2, 1, 1, 1, 1];
const NAMES: [&str; COUNT] = [
    "Shake",
    "Particles",
    "MotionBlur",
    "Volume",
    "Glow",
    "Intensity",
    "Scene",
    "VisualFX",
    "Audio",
    "ShakeEnabled",
    "BeatSync",
];

#[derive(Clone, Debug)]
pub struct Settings {
    values: [u16; COUNT],
    /// Where changes are saved. `None` in tests and snapshots, which never touch the user's file.
    path: Option<PathBuf>,
    pub failed: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            values: DEFAULTS,
            path: None,
            failed: false,
        }
    }
}

impl Settings {
    /// Reads the user's file. Missing or invalid values keep their defaults.
    pub fn load() -> Settings {
        let mut settings = Settings {
            path: data_dir().map(|dir| dir.join("settings.ini")),
            ..Settings::default()
        };
        if let Some(text) = settings.path.as_ref().and_then(|p| std::fs::read(p).ok()) {
            settings.read(&decode(&text));
        }
        settings.failed = settings.path.is_none();
        settings
    }

    fn read(&mut self, text: &str) {
        for line in section(text) {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let Some(i) = NAMES
                .iter()
                .position(|n| n.eq_ignore_ascii_case(key.trim()))
            else {
                continue;
            };
            if let Ok(v) = value.trim().parse::<u16>()
                && v <= LIMITS[i]
            {
                self.values[i] = v;
            }
        }
    }

    pub fn get(&self, id: Id) -> u16 {
        self.values[id as usize]
    }

    pub fn on(&self, id: Id) -> bool {
        self.get(id) != 0
    }

    pub fn factor(&self, id: Id) -> f32 {
        self.get(id) as f32 * 0.01
    }

    /// `settings.h` `particles`: `base` scaled by the particle amount.
    pub fn particles(&self, base: u32) -> u32 {
        (base * self.get(Id::Particles) as u32 + 50) / 100
    }

    /// Changes a value without saving it, while a slider moves.
    pub fn set(&mut self, id: Id, value: i32) {
        self.values[id as usize] = value.clamp(0, LIMITS[id as usize] as i32) as u16;
    }

    /// Writes the file, keeping every line this version does not know (the C++ ADHD keeps its
    /// video settings in the same section).
    pub fn save(&mut self) {
        let Some(path) = &self.path else { return };
        let old = std::fs::read(path).map(|b| decode(&b)).unwrap_or_default();
        let text = self.merge(&old);
        // A rename replaces the file in one step, so a crash cannot leave half of it.
        let part = path.with_extension("ini.part");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, path));
        self.failed = written.is_err();
    }

    fn merge(&self, old: &str) -> String {
        let end = if cfg!(windows) { "\r\n" } else { "\n" };
        let known = |line: &str| {
            line.split_once('=')
                .is_some_and(|(k, _)| NAMES.iter().any(|n| n.eq_ignore_ascii_case(k.trim())))
        };
        let mut out = format!("[Terminal]{end}");
        for (name, value) in NAMES.iter().zip(self.values) {
            out += &format!("{name}={value}{end}");
        }
        for line in section(old).filter(|l| !l.trim().is_empty() && !known(l)) {
            out += line;
            out += end;
        }
        let mut other = false;
        for line in old.lines() {
            if let Some(name) = header(line) {
                other = !name.eq_ignore_ascii_case("Terminal");
            }
            if other {
                out += line;
                out += end;
            }
        }
        out
    }
}

fn header(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

/// The lines of the `[Terminal]` section.
fn section(text: &str) -> impl Iterator<Item = &str> {
    let mut inside = false;
    text.lines().filter(move |line| match header(line) {
        Some(name) => {
            inside = name.eq_ignore_ascii_case("Terminal");
            false
        }
        None => inside,
    })
}

/// Windows writes INI files in the ANSI code page or, after a byte order mark, in UTF-16.
fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// ADHD's folder for the user's data.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(test) {
        // Tests never touch the user's own files.
        return Some(std::env::temp_dir().join(format!("adhd-test-{}", std::process::id())));
    }
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|dir| dir.join("ADHD"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|dir| dir.join("Library/Application Support/ADHD"))
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| var("HOME").map(|dir| dir.join(".config")))
            .map(|dir| dir.join("adhd"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_and_checked() {
        let mut s = Settings::default();
        s.read("[Other]\nShake=1\n[Terminal]\r\nShake=150\r\nScene=7\nglow = 20\nVolume=x\n");
        assert_eq!(s.get(Id::Shake), 150);
        assert_eq!(s.get(Id::Scene), 0);
        assert_eq!(s.get(Id::Glow), 20);
        assert_eq!(s.get(Id::Volume), 50);
    }

    #[test]
    fn saving_keeps_what_it_does_not_know() {
        let mut s = Settings::default();
        s.set(Id::Shake, 999);
        let text = s.merge("[Terminal]\nVideoSize=40\nShake=3\n[Extra]\na=b\n");
        assert!(text.contains("Shake=200") && !text.contains("Shake=3"));
        assert!(text.contains("VideoSize=40"));
        assert!(text.contains("[Extra]"));
        let mut back = Settings::default();
        back.read(&text);
        assert_eq!(back.values, s.values);
        assert_eq!(text, s.merge(&text));
    }

    #[test]
    fn utf16_files_are_read() {
        let text: Vec<u8> = "\u{feff}[Terminal]\nGlow=7"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut s = Settings::default();
        s.read(&decode(&text));
        assert_eq!(s.get(Id::Glow), 7);
    }
}
