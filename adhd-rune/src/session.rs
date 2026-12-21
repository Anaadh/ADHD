//! One shell: a PTY running the user's shell and the terminal state it writes into.
//!
//! The C++ ADHD pairs ConPTY with libghostty-vt. Here `alacritty_terminal` does both jobs on
//! every platform: ConPTY on Windows, a Unix PTY on macOS and Linux, and the VT parser and grid.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty;

/// The grid size the terminal is laid out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// Forwards terminal events to the UI thread and wakes it.
#[derive(Clone)]
pub struct Proxy {
    tx: Sender<Event>,
    wake: Arc<Mutex<Option<rune::Waker>>>,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let _ = self.tx.send(event);
        if let Some(wake) = self.wake.lock().ok().and_then(|w| w.clone()) {
            wake();
        }
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Proxy>>>,
    pub events: Receiver<Event>,
    notifier: Notifier,
    pub size: Size,
    pub exited: bool,
}

/// Scrollback lines. The C++ ADHD keeps 32 MiB of history; alacritty counts lines instead.
const HISTORY: usize = 10_000;

impl Session {
    pub fn start(
        size: Size,
        cell: (u16, u16),
        wake: rune::Waker,
        working_directory: Option<std::path::PathBuf>,
        mut env: HashMap<String, String>,
    ) -> std::io::Result<Session> {
        let (tx, events) = channel();
        let proxy = Proxy {
            tx,
            wake: Arc::new(Mutex::new(Some(wake))),
        };
        let config = Config {
            scrolling_history: HISTORY,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));

        // ADHD advertises a 256-colour, true-colour terminal to its shells.

        env.insert("TERM".into(), "xterm-256color".into());
        env.insert("COLORTERM".into(), "truecolor".into());
        let options = tty::Options {
            shell: shell(&mut env)?,
            working_directory,
            drain_on_exit: false,
            env,
            #[cfg(windows)]
            escape_args: false,
        };
        let pty = tty::new(&options, window_size(size, cell), 0)?;
        let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();
        Ok(Session {
            term,
            events,
            notifier,
            size,
            exited: false,
        })
    }

    /// Sends what the user typed to the shell.
    pub fn write(&self, bytes: impl Into<std::borrow::Cow<'static, [u8]>>) {
        self.notifier.notify(bytes);
    }

    pub fn resize(&mut self, size: Size, cell: (u16, u16)) {
        if size == self.size || size.cols == 0 || size.rows == 0 {
            return;
        }
        self.size = size;
        self.term.lock().resize(size);
        self.notifier.on_resize(window_size(size, cell));
    }
}

fn window_size(size: Size, (cell_width, cell_height): (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.rows,
        num_cols: size.cols,
        cell_width,
        cell_height,
    }
}

/// The C++ ADHD starts Windows PowerShell; macOS and Linux get the user's login shell.
fn shell(env: &mut HashMap<String, String>) -> std::io::Result<Option<tty::Shell>> {
    #[cfg(target_os = "linux")]
    {
        let exe = std::env::var("SHELL").unwrap_or_default();
        let dir = crate::data_dir().join("shell");
        env.insert(
            "ADHD_PLAIN".into(),
            u8::from(std::env::args().any(|a| a == "--plain")).to_string(),
        );
        match exe.rsplit('/').next() {
            Some("bash") => {
                let rc = dir.join("bashrc");
                crate::notes::save(&rc, include_bytes!("prompt.bash"))?;
                return Ok(Some(tty::Shell::new(
                    exe,
                    vec!["--rcfile".into(), rc.display().to_string()],
                )));
            }
            Some("zsh") => {
                crate::notes::save(&dir.join(".zshrc"), include_bytes!("prompt.zsh"))?;
                crate::notes::save(&dir.join(".zshenv"),br#"[[ -r ${ADHD_ZDOTDIR:-$HOME}/.zshenv ]] && source "${ADHD_ZDOTDIR:-$HOME}/.zshenv"
"#)?;
                env.insert(
                    "ADHD_ZDOTDIR".into(),
                    std::env::var("ZDOTDIR").unwrap_or_default(),
                );
                env.insert("ZDOTDIR".into(), dir.display().to_string());
            }
            _ => {}
        }
    }
    Ok(shell_default())
}
fn shell_default() -> Option<tty::Shell> {
    #[cfg(windows)]
    {
        Some(tty::Shell::new(
            "powershell.exe".into(),
            vec!["-NoLogo".into()],
        ))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self
            .notifier
            .0
            .send(alacritty_terminal::event_loop::Msg::Shutdown);
    }
}
