//! One shell: a PTY running the user's shell and the terminal state it writes into.
//!
//! The C++ ADHD pairs ConPTY with libghostty-vt. Here `alacritty_terminal` does both jobs on
//! every platform: ConPTY on Windows, a Unix PTY on macOS and Linux, and the VT parser and grid.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;

use crate::shells::Launch;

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
    /// The shell's process, to find the folder it is in.
    #[cfg(unix)]
    pid: u32,
}

/// Scrollback lines. The C++ ADHD keeps 32 MiB of history; alacritty counts lines instead.
pub const HISTORY: usize = 10_000;

impl Session {
    /// Starts a shell in `cwd`, or in ADHD's own folder. `tab` is its tab's id, for agents.
    pub fn start(
        size: Size,
        cell: (u16, u16),
        cwd: Option<PathBuf>,
        launch: &Launch,
        tab: u32,
        wake: rune::Waker,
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

        let mut env = launch.env.clone();
        env.insert("ADHD_TAB".into(), tab.to_string());
        let options = tty::Options {
            shell: launch.shell.clone(),
            working_directory: cwd,
            drain_on_exit: false,
            env,
            #[cfg(windows)]
            escape_args: false,
        };
        let pty = tty::new(&options, window_size(size, cell), 0)?;
        #[cfg(unix)]
        let pid = pty.child().id();
        let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();
        Ok(Session {
            term,
            events,
            notifier,
            size,
            exited: false,
            #[cfg(unix)]
            pid,
        })
    }

    /// The folder the shell is in, where the platform can tell. PowerShell does not move its
    /// process when it changes folder, so on Windows there is nothing to read.
    pub fn cwd(&self) -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            std::fs::read_link(format!("/proc/{}/cwd", self.pid)).ok()
        }
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::ffi::OsStrExt;
            let size = size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
            // SAFETY: zeros are a valid value, and the call writes at most `size` bytes into it.
            // The path is `MAXPATHLEN` bytes in a row, which libc declares in pieces.
            let path = unsafe {
                let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
                let pid = self.pid as libc::c_int;
                let got = libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDVNODEPATHINFO,
                    0,
                    (&raw mut info).cast(),
                    size,
                );
                if got != size {
                    return None;
                }
                std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()).to_owned()
            };
            Some(std::ffi::OsStr::from_bytes(path.to_bytes()).into())
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            None
        }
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
        fit(&mut self.term.lock(), size);
        self.notifier.on_resize(window_size(size, cell));
    }
}

/// Resizes `term`. Narrowing wraps long lines, and alacritty moves as many rows into the
/// scrollback even when the bottom of the screen is empty; this brings those rows back.
pub fn fit<T: EventListener>(term: &mut Term<T>, size: Size) {
    let (narrower, history) = (size.columns() < term.columns(), term.history_size());
    term.resize(size);
    if !narrower || term.mode().contains(TermMode::ALT_SCREEN) {
        return;
    }
    let empty = size.rows as i32 - 1 - term.grid().cursor.point.line.0;
    let pushed = term.history_size().saturating_sub(history);
    let back = pushed.min(empty.max(0) as usize) as u16;
    if back > 0 {
        // Fewer rows drop the empty ones, and more rows are filled from the scrollback.
        term.resize(Size {
            rows: size.rows - back,
            ..size
        });
        term.resize(size);
    }
}

impl Drop for Session {
    /// Stops the PTY thread, which closes the PTY and ends the shell.
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

pub fn window_size(size: Size, (cell_width, cell_height): (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.rows,
        num_cols: size.cols,
        cell_width,
        cell_height,
    }
}
