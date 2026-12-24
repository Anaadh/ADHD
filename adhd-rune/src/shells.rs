//! Which shell a pane runs, and ADHD's prompt for it, `prompt.h`.
//!
//! The prompt is added for ADHD's own shells only; the user's startup files run first and stay
//! as they are. `--plain` leaves the prompt out and `--wsl` starts WSL.

use std::collections::HashMap;
use std::path::Path;

use alacritty_terminal::tty::Shell;

#[cfg(unix)]
use crate::settings::data_dir;

/// How to start a shell: the program, or the user's default one, and its environment.
#[derive(Clone, Default)]
pub struct Launch {
    pub shell: Option<Shell>,
    pub env: HashMap<String, String>,
}

impl Launch {
    /// The shell for this window. `pipe` is where agents reach the window.
    pub fn new(pipe: Option<&str>) -> Launch {
        let has = |flag: &str| std::env::args().any(|a| a == flag);
        let mut launch = Launch::default();
        launch.set("TERM", "xterm-256color");
        launch.set("COLORTERM", "truecolor");
        if let Some(pipe) = pipe {
            launch.set("ADHD_PIPE", pipe);
        }
        if let Ok(exe) = std::env::current_exe() {
            launch.set("ADHD_EXE", exe.display().to_string());
        }
        launch.choose(has("--plain"), has("--wsl"));
        launch
    }

    fn set(&mut self, name: &str, value: impl Into<String>) {
        self.env.insert(name.into(), value.into());
    }

    #[cfg(windows)]
    fn choose(&mut self, plain: bool, wsl: bool) {
        if wsl {
            self.shell = Some(Shell::new("wsl.exe".into(), vec![]));
            return;
        }
        let mut args = vec!["-NoLogo".to_string()];
        if !plain {
            // The script has no double quotes, so these keep it one argument.
            args.push(format!(
                "-NoExit -Command \"{}\"",
                include_str!("shell/prompt.ps1").trim_end()
            ));
        }
        self.shell = Some(Shell::new("powershell.exe".into(), args));
    }

    #[cfg(not(windows))]
    fn choose(&mut self, plain: bool, _wsl: bool) {
        if plain {
            return;
        }
        let (Ok(shell), Some(dir)) = (std::env::var("SHELL"), data_dir()) else {
            return;
        };
        let dir = dir.join("shell");
        // Without the files the shell still starts, with its own prompt.
        if write_files(&dir).is_ok() {
            self.style(&shell, &dir);
        }
    }

    /// Adds the prompt in the way each shell allows.
    #[cfg_attr(windows, allow(dead_code))]
    fn style(&mut self, shell: &str, dir: &Path) {
        let file = |name: &str| dir.join(name).display().to_string();
        let login = cfg!(target_os = "macos");
        let args = match shell.rsplit('/').next().unwrap_or_default() {
            "bash" => {
                if login {
                    self.set("ADHD_LOGIN", "1");
                }
                vec!["--rcfile".into(), file("bashrc"), "-i".into()]
            }
            "zsh" => {
                if let Ok(own) = std::env::var("ZDOTDIR") {
                    self.set("ADHD_ZDOTDIR", own);
                }
                self.set("ZDOTDIR", dir.display().to_string());
                vec![if login { "-il" } else { "-i" }.into()]
            }
            "fish" => {
                let mut args = vec!["-C".into(), "source $ADHD_SHELL_DIR/prompt.fish".into()];
                if login {
                    args.push("-l".into());
                }
                args
            }
            // Another shell keeps its prompt.
            _ => return,
        };
        self.set("ADHD_SHELL_DIR", dir.display().to_string());
        self.shell = Some(Shell::new(shell.into(), args));
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn write_files(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in [
        ("prompt.sh", include_str!("shell/prompt.sh")),
        ("bashrc", include_str!("shell/bashrc")),
        (".zshenv", include_str!("shell/zshenv")),
        (".zprofile", include_str!("shell/zprofile")),
        (".zshrc", include_str!("shell/zshrc")),
        ("prompt.fish", include_str!("shell/prompt.fish")),
    ] {
        let path = dir.join(name);
        // Another window's shells may be reading them, so they are only replaced when they differ.
        if std::fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
            continue;
        }
        let part = dir.join(format!("{name}.{}", std::process::id()));
        std::fs::write(&part, text)?;
        std::fs::rename(&part, &path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shell_gets_its_own_prompt() {
        let args = |shell: &str| {
            let mut launch = Launch::default();
            launch.style(shell, Path::new("/data/shell"));
            (launch.shell.is_some(), launch.env.contains_key("ZDOTDIR"))
        };
        assert_eq!(args("/bin/bash"), (true, false));
        assert_eq!(args("/opt/homebrew/bin/zsh"), (true, true));
        assert_eq!(args("/usr/bin/fish"), (true, false));
        assert_eq!(args("/usr/bin/nu"), (false, false));
    }

    #[test]
    fn the_powershell_prompt_fits_in_quotes() {
        assert!(!include_str!("shell/prompt.ps1").contains('"'));
    }
}
