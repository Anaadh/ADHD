//! The agent's browser and the YouTube player, `browser.h` and `youtube.h`.
//!
//! The C++ ADHD embeds WebView2, which exists only on Windows. Here both are windows of the
//! Chromium browser the user has (Chrome, Edge, Brave or Chromium), run with a profile of ADHD's
//! own and driven over its DevTools socket, so they work alike on Windows, macOS and Linux. The
//! player floats above other windows as the system's picture-in-picture.
//!
//! One thread does all of it. An agent's request is answered from there, so a slow page never
//! holds up the terminal.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::control::Job;
use crate::settings::data_dir;

/// Something for the thread to do. Without a job nobody waits, and failures become a message.
pub struct Task {
    pub tool: String,
    pub args: Value,
    pub job: Option<Job>,
}

pub struct Web {
    tx: Sender<Task>,
    /// Failures to show.
    pub messages: Receiver<String>,
}

impl Web {
    pub fn start(wake: rune::Waker) -> Option<Web> {
        let (tx, tasks) = channel::<Task>();
        let (say, messages) = channel();
        std::thread::Builder::new()
            .name("web".into())
            .spawn(move || {
                let mut driver = Driver::default();
                while let Ok(task) = tasks.recv() {
                    let done = driver.run(&task.tool, &task.args);
                    match (task.job, done) {
                        (Some(job), done) => job.answer(reply(done).to_string()),
                        (None, Err(why)) => {
                            let _ = say.send(why);
                            wake();
                        }
                        (None, Ok(_)) => {}
                    }
                }
            })
            .ok()?;
        Some(Web { tx, messages })
    }

    pub fn send(&self, task: Task) {
        let _ = self.tx.send(task);
    }
}

/// What a tool returns: a text, and for a screenshot its JPEG in base64.
struct Done {
    text: String,
    image: Option<String>,
}

type Outcome<T> = Result<T, String>;

fn text(text: impl Into<String>) -> Outcome<Done> {
    Ok(Done {
        text: text.into(),
        image: None,
    })
}

fn reply(done: Outcome<Done>) -> Value {
    match done {
        Err(why) => json!({"ok": false, "text": why}),
        Ok(Done { text, image: None }) => json!({"ok": true, "text": text}),
        Ok(Done { text, image }) => {
            json!({"ok": true, "text": text, "image": image, "mime": "image/jpeg"})
        }
    }
}

/// A page: its target and the session its commands go to.
#[derive(Clone)]
struct Page {
    target: String,
    session: String,
}

#[derive(Default)]
struct Driver {
    socket: Option<Socket>,
    browser: Option<Page>,
    player: Option<Page>,
    /// Extra flags and another profile, for tests.
    #[cfg(test)]
    test: Option<PathBuf>,
}

const GONE: &str = "The browser window is closed. Call browser_open first.";

impl Driver {
    fn run(&mut self, tool: &str, args: &Value) -> Outcome<Done> {
        let arg = |name: &str| args[name].as_str().unwrap_or_default();
        match tool {
            "browser_open" | "browser_navigate" => {
                let url = arg("url");
                if tool == "browser_navigate" && url.is_empty() {
                    return Err("url is empty.".into());
                }
                let page = self.browser()?;
                if !url.is_empty() {
                    self.call(&page, "Page.navigate", json!({"url": address(url)}))?;
                }
                self.settle(&page, 30.0);
                self.info(&page, "")
            }
            "browser_close" => {
                if let Some(page) = self.browser.take() {
                    self.close(&page);
                }
                text("Closed.")
            }
            "youtube_signin" => {
                let page = self.browser()?;
                let url = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https://www.youtube.com/";
                self.call(&page, "Page.navigate", json!({"url": url}))?;
                text(
                    "The browser window shows the Google sign-in for YouTube. The user signs in there; the player \
                     and Shorts then use that account.",
                )
            }
            "youtube" => self.youtube(args),
            "browser_back" => {
                let page = self.shown()?;
                self.evaluate(&page, "history.back()")?;
                self.settle(&page, 15.0);
                self.info(&page, "")
            }
            "browser_read" => {
                let page = self.shown()?;
                let limit = args["max_chars"]
                    .as_f64()
                    .unwrap_or(20000.0)
                    .clamp(500.0, 200000.0) as u32;
                text(self.evaluate(
                    &page,
                    &script(READ, &[json!(arg("selector")), json!(limit)]),
                )?)
            }
            "browser_click" => {
                if arg("selector").is_empty() && arg("text").is_empty() {
                    return Err("Give selector or text.".into());
                }
                let page = self.shown()?;
                let clicked = self.evaluate(
                    &page,
                    &script(CLICK, &[json!(arg("selector")), json!(arg("text"))]),
                )?;
                self.settle(&page, 15.0);
                self.info(&page, &clicked)
            }
            "browser_type" => {
                let page = self.shown()?;
                let clear = args["clear"].as_bool().unwrap_or(true);
                let field = self.evaluate(
                    &page,
                    &script(FOCUS, &[json!(arg("selector")), json!(clear)]),
                )?;
                self.call(&page, "Input.insertText", json!({"text": arg("text")}))?;
                if args["submit"] == true {
                    self.press(&page, "Enter")?;
                    self.settle(&page, 15.0);
                }
                self.info(&page, &format!("Typed into {field}."))
            }
            "browser_press" => {
                let page = self.shown()?;
                self.press(&page, arg("key"))?;
                self.settle(&page, 5.0);
                self.info(&page, &format!("Pressed {}.", arg("key")))
            }
            "browser_eval" => {
                let page = self.shown()?;
                text(self.evaluate(&page, arg("script"))?)
            }
            "browser_screenshot" => {
                let page = self.shown()?;
                let shot = self.call(
                    &page,
                    "Page.captureScreenshot",
                    json!({"format": "jpeg", "quality": 70}),
                )?;
                let image = shot["data"]
                    .as_str()
                    .ok_or("The screenshot failed.")?
                    .to_string();
                Ok(Done {
                    image: Some(image),
                    ..self.info(&page, "")?
                })
            }
            _ => Err(format!("Unknown tool {tool}.")),
        }
    }

    /// Plays a link, a Shorts feed or YouTube's own page, floating above the other windows.
    fn youtube(&mut self, args: &Value) -> Outcome<Done> {
        if let Some(page) = self.player.take() {
            self.close(&page);
        }
        if args["close"] == true {
            return text("Closed.");
        }
        let link = args["url"].as_str().unwrap_or_default().trim();
        let feed = args["shorts"] == true || link.contains("/shorts/");
        let url = match (link, feed) {
            ("", true) => "https://www.youtube.com/shorts/".into(),
            ("", false) => "https://www.youtube.com/".into(),
            (link, _) => youtube_address(link).ok_or("url is not a YouTube link.")?,
        };
        let page = self.open(&url)?;
        self.player = Some(page.clone());
        self.settle(&page, 30.0);
        if link.is_empty() && !feed {
            return text("YouTube is open. Pick a video there.");
        }
        let floating = self.evaluate(&page, &script(FLOAT, &[json!(feed)]));
        if floating.is_ok() {
            // The picture-in-picture stays; its page is out of the way.
            let _ = self.window(&page, json!({"windowState": "minimized"}));
        }
        text(match (floating.is_ok(), feed) {
            (true, true) => "Playing Shorts. The feed moves to the next Short by itself.",
            (true, false) => "Playing.",
            // YouTube may first ask about cookies, which only the user can answer.
            (false, _) => {
                "YouTube is open in its own window. It could not float the video by itself."
            }
        })
    }

    /// The agent's page, opened when there is none.
    fn browser(&mut self) -> Outcome<Page> {
        if let Ok(page) = self.shown() {
            return Ok(page);
        }
        let page = self.open("about:blank")?;
        self.browser = Some(page.clone());
        Ok(page)
    }

    /// The agent's page, if the user has not closed it.
    fn shown(&mut self) -> Outcome<Page> {
        let page = self.browser.clone().ok_or(GONE)?;
        if self
            .call(&page, "Runtime.evaluate", json!({"expression": "1"}))
            .is_err()
        {
            self.browser = None;
            return Err(GONE.into());
        }
        Ok(page)
    }

    fn open(&mut self, url: &str) -> Outcome<Page> {
        // The browser may have been closed since the last page.
        if self.command(None, "Browser.getVersion", json!({})).is_err() {
            self.socket = Some(self.connect()?);
        }
        let target = self.command(
            None,
            "Target.createTarget",
            json!({"url": url, "newWindow": true}),
        )?;
        let target = target["targetId"].as_str().unwrap_or_default().to_string();
        let attached = self.command(
            None,
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
        )?;
        let session = attached["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        Ok(Page { target, session })
    }

    fn close(&mut self, page: &Page) {
        let _ = self.command(None, "Target.closeTarget", json!({"targetId": page.target}));
    }

    fn window(&mut self, page: &Page, bounds: Value) -> Outcome<Value> {
        let window = self.command(
            None,
            "Browser.getWindowForTarget",
            json!({"targetId": page.target}),
        )?;
        self.command(
            None,
            "Browser.setWindowBounds",
            json!({"windowId": window["windowId"], "bounds": bounds}),
        )
    }

    /// Connects to ADHD's browser, and starts it if it does not run.
    fn connect(&self) -> Outcome<Socket> {
        #[allow(unused_mut)]
        let mut flags = vec!["--no-startup-window"];
        #[allow(unused_mut)]
        let mut profile = data_dir()
            .ok_or("ADHD has no folder for the browser profile.")?
            .join("Web");
        #[cfg(test)]
        if let Some(dir) = &self.test {
            profile.clone_from(dir);
            flags = vec!["--headless=new", "--disable-gpu"];
        }
        if let Some(socket) = reach(&profile) {
            return Ok(socket);
        }
        std::fs::create_dir_all(&profile)
            .map_err(|e| format!("The browser profile could not be made: {e}"))?;
        let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        let program = find_browser()
            .ok_or("ADHD needs Chrome, Edge, Brave or Chromium for this. ADHD_BROWSER can name its program.")?;
        Command::new(&program)
            .arg(format!("--user-data-dir={}", profile.display()))
            // Port 0 lets the system pick a free one; the socket listens on this computer only.
            .args([
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
            ])
            .arg("--autoplay-policy=no-user-gesture-required")
            .args(flags)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("The browser could not start: {e}"))?;
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(socket) = reach(&profile) {
                return Ok(socket);
            }
        }
        Err("The browser did not answer in time.".into())
    }

    fn command(&mut self, session: Option<&str>, method: &str, params: Value) -> Outcome<Value> {
        let socket = self.socket.as_mut().ok_or(GONE)?;
        let result = socket.command(session, method, params);
        if let Err(Failure::Lost) = result {
            self.socket = None;
        }
        result.map_err(|e| match e {
            Failure::Lost => GONE.into(),
            Failure::Late => "The page did not answer in time.".into(),
            Failure::Said(why) => why,
        })
    }

    fn call(&mut self, page: &Page, method: &str, params: Value) -> Outcome<Value> {
        self.command(Some(&page.session), method, params)
    }

    /// Runs JavaScript in the page. Promises are awaited.
    fn evaluate(&mut self, page: &Page, script: &str) -> Outcome<String> {
        let result = self.call(
            page,
            "Runtime.evaluate",
            json!({"expression": script, "awaitPromise": true, "returnByValue": true, "userGesture": true, "replMode": true}),
        )?;
        if let Some(e) = result.get("exceptionDetails") {
            let why = e["exception"]["description"]
                .as_str()
                .or(e["text"].as_str());
            return Err(why.unwrap_or("The script threw an error.").into());
        }
        Ok(match &result["result"] {
            r if r["type"] == "undefined" => "undefined".into(),
            r => r["value"]
                .as_str()
                .map_or_else(|| r["value"].to_string(), Into::into),
        })
    }

    /// Waits for a page load that an action may have started.
    fn settle(&mut self, page: &Page, seconds: f64) {
        std::thread::sleep(Duration::from_millis(300));
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        while Instant::now() < until {
            match self.evaluate(page, "document.readyState") {
                Ok(state) if state == "complete" => return,
                // The old page goes away while the new one loads.
                _ if self.socket.is_some() => std::thread::sleep(Duration::from_millis(100)),
                _ => return,
            }
        }
    }

    /// The page's title and address, after what was done.
    fn info(&mut self, page: &Page, done: &str) -> Outcome<Done> {
        let info = self.evaluate(page, "document.title + '\\n' + location.href")?;
        text(if done.is_empty() {
            info
        } else {
            format!("{done}\n{info}")
        })
    }

    fn press(&mut self, page: &Page, key: &str) -> Outcome<()> {
        let (name, code, text) = KEYS
            .iter()
            .find(|(name, ..)| name.eq_ignore_ascii_case(key))
            .ok_or_else(|| format!("Unknown key {key}. Use {}.", KEYS.map(|k| k.0).join(", ")))?;
        let value = if *name == "Space" { " " } else { name };
        for kind in ["keyDown", "keyUp"] {
            let mut event =
                json!({"type": kind, "key": value, "code": name, "windowsVirtualKeyCode": code});
            if kind == "keyDown" && !text.is_empty() {
                event["text"] = json!(text);
            }
            self.call(page, "Input.dispatchKeyEvent", event)?;
        }
        Ok(())
    }
}

/// Name, key code and typed text.
const KEYS: [(&str, u32, &str); 14] = [
    ("Enter", 13, "\r"),
    ("Tab", 9, ""),
    ("Escape", 27, ""),
    ("Backspace", 8, ""),
    ("Delete", 46, ""),
    ("Space", 32, " "),
    ("ArrowUp", 38, ""),
    ("ArrowDown", 40, ""),
    ("ArrowLeft", 37, ""),
    ("ArrowRight", 39, ""),
    ("PageUp", 33, ""),
    ("PageDown", 34, ""),
    ("Home", 36, ""),
    ("End", 35, ""),
];

/// `browser.h` `address`: bare words become a search, and a host name gets `https://`.
fn address(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        "about:blank".into()
    } else if s.contains("://") || s.starts_with("about:") || s.starts_with("data:") {
        s.into()
    } else if s.starts_with("localhost") || s.starts_with("127.0.0.1") {
        format!("http://{s}")
    } else if !s.contains(' ') && s.contains('.') {
        format!("https://{s}")
    } else {
        let mut query = String::new();
        for b in s.bytes() {
            match b {
                b' ' => query.push('+'),
                b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => query.push(b as char),
                b => query += &format!("%{b:02X}"),
            }
        }
        format!("https://www.bing.com/search?q={query}")
    }
}

/// A YouTube link, or the address of an 11-character video id.
pub fn youtube_address(link: &str) -> Option<String> {
    let id = |s: &str| {
        s.len() == 11
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    };
    if id(link) {
        return Some(format!("https://www.youtube.com/watch?v={link}"));
    }
    let rest = link
        .strip_prefix("https://")
        .or(link.strip_prefix("http://"))
        .unwrap_or(link);
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    let known = ["youtube.com", "youtu.be", "youtube-nocookie.com"];
    let ours = known
        .iter()
        .any(|k| host == *k || host.strip_suffix(k).is_some_and(|sub| sub.ends_with('.')));
    ours.then(|| format!("https://{rest}"))
}

/// A Chromium browser: the one `ADHD_BROWSER` names, or the first that is installed.
fn find_browser() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("ADHD_BROWSER") {
        return Some(path.into());
    }
    #[cfg(windows)]
    {
        let folders = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].map(std::env::var_os);
        [
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
            r"Chromium\Application\chrome.exe",
        ]
        .iter()
        .flat_map(|program| {
            folders
                .iter()
                .flatten()
                .map(move |dir| Path::new(dir).join(program))
        })
        .find(|path| path.is_file())
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        [
            "Google Chrome",
            "Microsoft Edge",
            "Brave Browser",
            "Chromium",
        ]
        .iter()
        .flat_map(|name| [PathBuf::from("/"), home.clone()].map(|root| (name, root)))
        .map(|(name, root)| root.join(format!("Applications/{name}.app/Contents/MacOS/{name}")))
        .find(|path| path.is_file())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let path = std::env::var_os("PATH")?;
        [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "microsoft-edge-stable",
            "brave-browser",
        ]
        .iter()
        .flat_map(|name| std::env::split_paths(&path).map(move |dir| dir.join(name)))
        .find(|path| path.is_file())
    }
}

/// Connects to the browser that has this profile open. It writes its port and path to a file.
fn reach(profile: &Path) -> Option<Socket> {
    let file = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let (port, path) = file.split_once('\n')?;
    Socket::open(port.trim().parse().ok()?, path.trim())
}

enum Failure {
    /// The browser is gone.
    Lost,
    Late,
    /// The browser refused, and says why.
    Said(String),
}

/// The DevTools connection: a WebSocket to this computer, which carries JSON messages.
struct Socket {
    stream: TcpStream,
    buffer: Vec<u8>,
    /// The parts of a message that came in several frames.
    message: Vec<u8>,
    next: u64,
}

/// The largest frame that is read; screenshots are the largest messages.
const LIMIT: usize = 64 << 20;

impl Socket {
    fn open(port: u16, path: &str) -> Option<Socket> {
        let to = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let mut stream = TcpStream::connect_timeout(&to, Duration::from_secs(2)).ok()?;
        stream.set_nodelay(true).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        // The key only shows that the other side speaks WebSocket, which is known here.
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: QURIRC1kZXZ0b29scyE=\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .ok()?;
        let (mut head, mut byte) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).ok()?;
            head.push(byte[0]);
            if head.len() > 8192 {
                return None;
            }
        }
        head.starts_with(b"HTTP/1.1 101").then_some(Socket {
            stream,
            buffer: Vec::new(),
            message: Vec::new(),
            next: 0,
        })
    }

    fn command(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        self.next += 1;
        let id = self.next;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.send(1, message.to_string().as_bytes())?;
        let until = Instant::now() + Duration::from_secs(20);
        // Events and late answers to earlier commands come in between.
        loop {
            let mut message = self.receive(until)?;
            if message["id"] == id {
                if let Some(error) = message.get("error") {
                    return Err(Failure::Said(
                        error["message"]
                            .as_str()
                            .unwrap_or("The DevTools call failed.")
                            .into(),
                    ));
                }
                return Ok(message["result"].take());
            }
        }
    }

    fn send(&mut self, opcode: u8, data: &[u8]) -> Result<(), Failure> {
        // A client masks what it sends. A mask of zeros leaves it as it is.
        let mut frame = vec![0x80 | opcode];
        match data.len() {
            n @ 0..126 => frame.push(0x80 | n as u8),
            n @ 126..65536 => {
                frame.push(0x80 | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        frame.extend([0; 4]);
        frame.extend(data);
        self.stream.write_all(&frame).map_err(|_| Failure::Lost)
    }

    fn receive(&mut self, until: Instant) -> Result<Value, Failure> {
        loop {
            while let Some((last, opcode, data)) = self.frame()? {
                match opcode {
                    0..=2 => {
                        self.message.extend(data);
                        if last {
                            let message = std::mem::take(&mut self.message);
                            return serde_json::from_slice(&message).map_err(|_| Failure::Lost);
                        }
                    }
                    8 => return Err(Failure::Lost),
                    9 => self.send(10, &data)?,
                    _ => {}
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::Late);
            }
            let _ = self.stream.set_read_timeout(Some(left));
            let mut part = [0; 1 << 16];
            match self.stream.read(&mut part) {
                Ok(0) => return Err(Failure::Lost),
                Ok(n) => self.buffer.extend(&part[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Failure::Lost),
            }
        }
    }

    /// Takes one whole frame off the buffer: whether it ends its message, its kind and its data.
    fn frame(&mut self) -> Result<Option<(bool, u8, Vec<u8>)>, Failure> {
        let b = &self.buffer;
        let Some(&[first, second]) = b.first_chunk::<2>() else {
            return Ok(None);
        };
        let (start, len) = match second & 0x7f {
            126 => match b.get(2..4) {
                Some(n) => (4, u16::from_be_bytes([n[0], n[1]]) as usize),
                None => return Ok(None),
            },
            127 => match b.get(2..10).and_then(|n| n.try_into().ok()) {
                Some(n) => (10, u64::from_be_bytes(n) as usize),
                None => return Ok(None),
            },
            n => (2, n as usize),
        };
        if len > LIMIT || self.message.len() > LIMIT {
            return Err(Failure::Lost);
        }
        if b.len() < start + len {
            return Ok(None);
        }
        let data = b[start..start + len].to_vec();
        self.buffer.drain(..start + len);
        Ok(Some((first & 0x80 != 0, first & 0x0f, data)))
    }
}

/// Puts arguments into a script as JSON, for `$0`, `$1`. All at once, so an argument that
/// contains `$1` stays as it is.
fn script(code: &str, args: &[Value]) -> String {
    let mut parts = code.split('$');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let arg = part
            .chars()
            .next()
            .and_then(|c| c.to_digit(10))
            .and_then(|i| args.get(i as usize));
        match arg {
            Some(arg) => {
                out += &arg.to_string();
                out += &part[1..];
            }
            None => {
                out.push('$');
                out += part;
            }
        }
    }
    out
}

const READ: &str = r#"(()=>{
const sel=$0,max=$1;
const root=sel?document.querySelector(sel):document.body;
if(!root)return 'No element matches '+sel+'.';
const seen=new Set(),items=[];
for(const e of root.querySelectorAll('a[href],button,input,textarea,select,[role=button],[role=link],[role=tab],[contenteditable=true]')){
  if(items.length>=80)break;
  const r=e.getBoundingClientRect();if(!r.width||!r.height)continue;
  const secret=e.type==='password';
  const label=(e.innerText||(secret?'':e.value)||e.getAttribute('aria-label')||e.placeholder||e.name||'').trim().replace(/\s+/g,' ').slice(0,80);
  const tag=e.tagName.toLowerCase(),kind=tag==='input'?'input['+(e.type||'text')+']':tag;
  const id=e.id?'#'+CSS.escape(e.id):e.name?tag+'[name="'+e.name+'"]':'';
  const line=kind+(id?' '+id:'')+(label?' "'+label+'"':'');
  if(!seen.has(line)){seen.add(line);items.push(line);}
}
const text=(root.innerText||'').replace(/\n{3,}/g,'\n\n');
return document.title+'\n'+location.href+'\n\n'+text.slice(0,max)+(text.length>max?'\n[cut at '+max+' characters]':'')+'\n\nInteractive elements:\n'+items.join('\n');
})()"#;

const CLICK: &str = r#"(()=>{
const sel=$0,want=$1.trim().toLowerCase();
const name=e=>(e.innerText||e.value||e.getAttribute('aria-label')||e.title||'').trim().replace(/\s+/g,' ');
let el=null;
if(sel)el=document.querySelector(sel);
else{
  const all=[...document.querySelectorAll('a,button,input[type=submit],input[type=button],input[type=checkbox],input[type=radio],[role=button],[role=link],[role=tab],[role=menuitem],[role=option],summary,label')]
    .filter(e=>{const r=e.getBoundingClientRect();return r.width&&r.height;});
  el=all.find(e=>name(e).toLowerCase()===want)||all.find(e=>name(e).toLowerCase().includes(want));
}
if(!el)throw new Error('Nothing to click matches '+(sel||JSON.stringify(want))+'. Call browser_read to see the elements.');
el.scrollIntoView({block:'center'});
el.focus&&el.focus();
el.click();
return 'Clicked '+el.tagName.toLowerCase()+' "'+name(el).slice(0,100)+'"';
})()"#;

const FOCUS: &str = r#"(()=>{
const sel=$0;
const el=sel?document.querySelector(sel):document.activeElement;
if(!el||el===document.body)throw new Error(sel?'No element matches '+sel+'.':'Nothing has focus. Pass a selector.');
el.scrollIntoView({block:'center'});el.focus();
if($1&&'value' in el&&el.select)el.select();
return el.tagName.toLowerCase();
})()"#;

/// Waits for the video, floats it, and for Shorts goes on to the next one when it ends.
const FLOAT: &str = r#"(async()=>{
const feed=$0,wait=ms=>new Promise(r=>setTimeout(r,ms));
const current=()=>[...document.querySelectorAll('video')].find(v=>v.readyState>=2&&v.getBoundingClientRect().height>0);
let video;
for(let i=0;i<100&&!(video=current());i++)await wait(100);
if(!video)throw new Error('no video');
await video.play().catch(()=>{});
await video.requestPictureInPicture();
if(feed){
  let last=0;
  setInterval(()=>{
    const v=current();if(!v)return;
    // A Short repeats, so its end is the moment its time jumps back.
    if(v.currentTime+1<last&&last>v.duration-1){last=0;document.querySelector('#navigation-button-down button')?.click();return;}
    last=v.currentTime;
  },250);
}
return 'ok';
})()"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address("example.com/a"), "https://example.com/a");
        assert_eq!(address("localhost:3000"), "http://localhost:3000");
        assert_eq!(
            address("rust & c++"),
            "https://www.bing.com/search?q=rust+%26+c%2B%2B"
        );
        assert_eq!(
            youtube_address("dQw4w9WgXcQ").unwrap(),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        assert!(youtube_address("https://m.youtube.com/shorts/abc").is_some());
        assert!(youtube_address("https://evil.example/youtube.com").is_none());
        assert!(youtube_address("https://notyoutube.com/").is_none());
    }

    #[test]
    fn arguments_go_in_once() {
        assert_eq!(script("a($0,$1)", &[json!("$1"), json!(2)]), "a(\"$1\",2)");
    }

    /// Drives a real browser without a window. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs a Chromium browser"]
    fn a_page_is_driven() {
        let dir = std::env::temp_dir().join(format!("adhd-web-{}", std::process::id()));
        let mut driver = Driver {
            test: Some(dir.clone()),
            ..Driver::default()
        };
        let mut run = |tool: &str, args: Value| {
            driver
                .run(tool, &args)
                .unwrap_or_else(|e| panic!("{tool}: {e}"))
        };
        let page = "data:text/html,<title>Test</title><input id=a><button onclick=\"document.title=a.value\">Go</button>";
        assert!(
            run("browser_open", json!({"url": page}))
                .text
                .starts_with("Test\n")
        );
        run("browser_type", json!({"selector": "#a", "text": "typed"}));
        assert!(
            run("browser_click", json!({"text": "go"}))
                .text
                .contains("\ntyped\n")
        );
        assert!(
            run("browser_read", json!({}))
                .text
                .contains("button \"Go\"")
        );
        assert_eq!(
            run(
                "browser_eval",
                json!({"script": "await Promise.resolve(6*7)"})
            )
            .text,
            "42"
        );
        assert!(run("browser_screenshot", json!({})).image.unwrap().len() > 1000);
        run("browser_close", json!({}));
        assert!(driver.run("browser_read", &json!({})).is_err());
        let _ = driver.command(None, "Browser.close", json!({}));
        std::thread::sleep(Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(dir);
    }
}
