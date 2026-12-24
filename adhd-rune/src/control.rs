//! The local control channel, `control.h`: other programs of the same user drive this window with
//! one JSON request and one JSON reply per connection. `mcp.rs` is the client.
//!
//! Windows has a named pipe, `\\.\pipe\ADHD-<pid>`, with the protocol of the C++ ADHD, so either
//! program's `--mcp` works with either window. macOS and Linux have a socket in a folder that
//! only the user can open.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// The largest request that is read.
const LIMIT: usize = 8 << 20;

/// A request, answered on the UI thread.
pub struct Job {
    pub request: String,
    reply: Sender<String>,
}

impl Job {
    pub fn answer(&self, text: String) {
        let _ = self.reply.send(text);
    }
}

pub struct Control {
    /// Where clients connect.
    pub name: String,
    pub jobs: Receiver<Job>,
}

impl Control {
    /// Starts to listen, on a thread of its own. `None` when that is not possible.
    pub fn start(wake: rune::Waker) -> Option<Control> {
        let (listener, name) = os::Listener::open()?;
        let (tx, jobs) = channel();
        std::thread::Builder::new()
            .name("control".into())
            .spawn(move || {
                listener.serve(|request| {
                    let (reply, answer) = channel();
                    if tx.send(Job { request, reply }).is_err() {
                        return refuse("ADHD is closing.");
                    }
                    wake();
                    answer
                        .recv_timeout(Duration::from_secs(60))
                        .unwrap_or_else(|_| refuse("ADHD did not answer in time."))
                });
            })
            .ok()?;
        Some(Control { name, jobs })
    }
}

fn refuse(why: &str) -> String {
    serde_json::json!({"ok": false, "text": why}).to_string()
}

/// Sends a request to the window whose shell this runs in, or else to any window of the user.
pub fn call(request: &str) -> Option<String> {
    let name = std::env::var("ADHD_PIPE").ok().or_else(os::find)?;
    os::call(&name, request)
}

#[cfg(windows)]
mod os {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{
        ERROR_MORE_DATA, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        CallNamedPipeW, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
        PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
    };

    use super::LIMIT;

    const PREFIX: &str = r"\\.\pipe\";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub struct Listener(HANDLE);

    // A pipe handle may be used from any thread.
    unsafe impl Send for Listener {}

    impl Listener {
        pub fn open() -> Option<(Listener, String)> {
            let name = format!("{PREFIX}ADHD-{}", std::process::id());
            let mut descriptor = null_mut();
            // SYSTEM and the pipe's owner only.
            let rights = wide("D:P(A;;GA;;;SY)(A;;GA;;;OW)");
            // SAFETY: the strings end in 0 and outlive the calls; the descriptor is freed once.
            let pipe = unsafe {
                if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    rights.as_ptr(),
                    1,
                    &mut descriptor,
                    null_mut(),
                ) == 0
                {
                    return None;
                }
                let security = SECURITY_ATTRIBUTES {
                    nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: descriptor,
                    bInheritHandle: 0,
                };
                let pipe = CreateNamedPipeW(
                    wide(&name).as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_MESSAGE
                        | PIPE_READMODE_MESSAGE
                        | PIPE_WAIT
                        | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    1 << 16,
                    1 << 16,
                    0,
                    &security,
                );
                LocalFree(descriptor);
                pipe
            };
            (pipe != INVALID_HANDLE_VALUE).then_some((Listener(pipe), name))
        }

        pub fn serve(self, handle: impl Fn(String) -> String) {
            loop {
                // SAFETY: the handle stays open for as long as the process runs.
                let connected = unsafe {
                    ConnectNamedPipe(self.0, null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                };
                if connected {
                    if let Some(request) = self.read() {
                        self.write(&handle(request));
                    }
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                // SAFETY: as above.
                unsafe { DisconnectNamedPipe(self.0) };
            }
        }

        /// One message.
        fn read(&self) -> Option<String> {
            let (mut request, mut part) = (Vec::new(), vec![0u8; 1 << 16]);
            loop {
                let mut n = 0;
                // SAFETY: the buffer is as long as it is said to be.
                let (ok, error) = unsafe {
                    let ok = ReadFile(
                        self.0,
                        part.as_mut_ptr(),
                        part.len() as u32,
                        &mut n,
                        null_mut(),
                    );
                    (ok != 0, GetLastError())
                };
                request.extend_from_slice(&part[..n as usize]);
                if ok {
                    return String::from_utf8(request).ok();
                }
                if error != ERROR_MORE_DATA || request.len() > LIMIT {
                    return None;
                }
            }
        }

        fn write(&self, reply: &str) {
            let mut n = 0;
            // SAFETY: the buffer is as long as it is said to be.
            unsafe {
                WriteFile(
                    self.0,
                    reply.as_ptr(),
                    reply.len() as u32,
                    &mut n,
                    null_mut(),
                );
                FlushFileBuffers(self.0);
            }
        }
    }

    pub fn find() -> Option<String> {
        std::fs::read_dir(PREFIX).ok()?.flatten().find_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.starts_with("ADHD-").then(|| format!("{PREFIX}{name}"))
        })
    }

    pub fn call(name: &str, request: &str) -> Option<String> {
        let mut reply = vec![0u8; 16 << 20];
        let mut n = 0;
        // SAFETY: the buffers are as long as they are said to be.
        let ok = unsafe {
            CallNamedPipeW(
                wide(name).as_ptr(),
                if request.is_empty() {
                    null()
                } else {
                    request.as_ptr().cast()
                },
                request.len() as u32,
                reply.as_mut_ptr().cast(),
                reply.len() as u32,
                &mut n,
                8000,
            )
        };
        reply.truncate(n as usize);
        (ok != 0).then(|| String::from_utf8(reply).ok()).flatten()
    }
}

#[cfg(unix)]
mod os {
    use std::io::{Read, Write};
    use std::net::Shutdown;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    use super::LIMIT;

    /// A folder that only the user can open. One made by someone else is not used.
    fn folder() -> Option<PathBuf> {
        // SAFETY: getuid only returns a number.
        let uid = unsafe { libc::getuid() };
        let dir = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("adhd"),
            _ => std::env::temp_dir().join(format!("adhd-{uid}")),
        };
        let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
        let meta = std::fs::symlink_metadata(&dir).ok()?;
        (meta.is_dir() && meta.uid() == uid && meta.mode() & 0o077 == 0).then_some(dir)
    }

    pub struct Listener(UnixListener);

    impl Listener {
        pub fn open() -> Option<(Listener, String)> {
            let path = folder()?.join(format!("{}.sock", std::process::id()));
            // Left over from an old process with the same id.
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).ok()?;
            Some((Listener(listener), path.to_str()?.into()))
        }

        pub fn serve(self, handle: impl Fn(String) -> String) {
            for stream in self.0.incoming() {
                let Ok(mut stream) = stream else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));
                let mut request = String::new();
                if (&stream)
                    .take(LIMIT as u64)
                    .read_to_string(&mut request)
                    .is_ok()
                    && !request.is_empty()
                {
                    let _ = stream.write_all(handle(request).as_bytes());
                }
            }
        }
    }

    pub fn find() -> Option<String> {
        std::fs::read_dir(folder()?)
            .ok()?
            .flatten()
            .find_map(|entry| {
                let path = entry.path();
                if UnixStream::connect(&path).is_err() {
                    // Its window is gone.
                    let _ = std::fs::remove_file(&path);
                    return None;
                }
                path.to_str().map(Into::into)
            })
    }

    pub fn call(name: &str, request: &str) -> Option<String> {
        let mut stream = UnixStream::connect(name).ok()?;
        stream.write_all(request.as_bytes()).ok()?;
        stream.shutdown(Shutdown::Write).ok()?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).ok()?;
        (!reply.is_empty()).then_some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_answered() {
        let control = Control::start(std::sync::Arc::new(|| {})).unwrap();
        let name = control.name.clone();
        let client = std::thread::spawn(move || {
            // More than one read, and two connections in a row.
            [70_000, 3].map(|n| os::call(&name, &"x".repeat(n)).unwrap())
        });
        for _ in 0..2 {
            let job = control.jobs.recv_timeout(Duration::from_secs(10)).unwrap();
            job.answer(job.request.len().to_string());
        }
        assert_eq!(client.join().unwrap(), ["70000", "3"]);
    }
}
