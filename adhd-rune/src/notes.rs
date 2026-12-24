//! The scratch pads, `notes.h`: markdown files in ADHD's data folder, the same ones the C++ ADHD
//! has. `current.txt` names the open one, and deleted pads move to `trash`.

use std::io;
use std::path::PathBuf;

use crate::settings::data_dir;

pub struct Pads {
    dir: PathBuf,
}

type Outcome = Result<(), String>;

impl Pads {
    pub fn open() -> Option<Pads> {
        Pads::at(data_dir()?.join("notes"))
    }

    fn at(dir: PathBuf) -> Option<Pads> {
        std::fs::create_dir_all(&dir).ok()?;
        Some(Pads { dir })
    }

    /// The pads' names, sorted without regard to case.
    pub fn list(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == "md"))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
            .collect();
        out.sort_by_key(|name| name.to_lowercase());
        out
    }

    /// The pad with this name, ignoring case.
    pub fn find(&self, name: &str) -> Option<String> {
        let want = clean(name).to_lowercase();
        self.list()
            .into_iter()
            .find(|pad| pad.to_lowercase() == want)
    }

    /// The open pad.
    pub fn current(&self) -> String {
        std::fs::read_to_string(self.dir.join("current.txt"))
            .ok()
            .and_then(|name| self.find(name.lines().next()?))
            .or_else(|| self.list().into_iter().next())
            .unwrap_or_else(|| "notes".into())
    }

    pub fn select(&self, name: &str) {
        let _ = std::fs::write(self.dir.join("current.txt"), name);
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.md"))
    }

    /// The pad's text, empty when there is no such file.
    pub fn load(&self, name: &str) -> io::Result<String> {
        match std::fs::read(self.file(name)) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).replace("\r\n", "\n")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e),
        }
    }

    /// Writes a new file and then replaces the old one, so a crash never leaves half a note.
    pub fn save(&self, name: &str, text: &str) -> io::Result<()> {
        let part = self.dir.join(format!("{name}.md.tmp"));
        std::fs::write(&part, text)?;
        std::fs::rename(part, self.file(name))
    }

    pub fn create(&self, raw: &str) -> Outcome {
        let name = named(raw)?;
        if self.find(&name).is_some() {
            return Err(format!("A pad named {name} already exists."));
        }
        self.save(&name, "")
            .map_err(|_| "The pad could not be created.")?;
        self.select(&name);
        Ok(())
    }

    pub fn rename(&self, from: &str, raw: &str) -> Outcome {
        let old = self.known(from)?;
        let name = named(raw)?;
        if self.find(&name).is_some_and(|other| other != old) {
            return Err(format!("A pad named {name} already exists."));
        }
        let open = old == self.current();
        std::fs::rename(self.file(&old), self.file(&name))
            .map_err(|_| "The pad could not be renamed.")?;
        if open {
            self.select(&name);
        }
        Ok(())
    }

    /// Moves the pad to the trash folder.
    pub fn remove(&self, raw: &str) -> Outcome {
        let name = self.known(raw)?;
        let trash = self.dir.join("trash");
        let when = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        std::fs::create_dir_all(&trash)
            .and_then(|()| {
                std::fs::rename(self.file(&name), trash.join(format!("{name}-{when}.md")))
            })
            .map_err(|_| "The pad could not be deleted.")?;
        if self.list().is_empty() {
            let _ = self.save("notes", "");
        }
        self.select(&self.current());
        Ok(())
    }

    pub fn known(&self, name: &str) -> Result<String, String> {
        self.find(name)
            .ok_or_else(|| format!("There is no pad named {name}. notes_pads lists them."))
    }
}

/// A pad name becomes a file name: letters, digits, spaces and - _ . stay.
pub fn clean(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_.".contains(*c))
        .take(48)
        .collect();
    kept.trim_matches([' ', '.']).to_string()
}

pub fn named(raw: &str) -> Result<String, String> {
    let name = clean(raw);
    if name.is_empty() {
        return Err("Give the pad a name made of letters or digits.".into());
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_are_made_renamed_and_trashed() {
        let dir = std::env::temp_dir().join(format!("adhd-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pads = Pads::at(dir.clone()).unwrap();
        assert_eq!(pads.current(), "notes");
        pads.create("../Plans").unwrap();
        assert_eq!(pads.list(), ["Plans"]);
        assert!(pads.create("plans").is_err());
        pads.save("Plans", "- [ ] ship").unwrap();
        pads.rename("PLANS", "plans").unwrap();
        assert_eq!(
            (pads.current(), pads.load("plans").unwrap()),
            ("plans".into(), "- [ ] ship".into())
        );
        pads.remove("plans").unwrap();
        assert_eq!(pads.list(), ["notes"]);
        assert_eq!(std::fs::read_dir(dir.join("trash")).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
