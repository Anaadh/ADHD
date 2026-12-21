// The two frontends share the tool schemas. Calls are dispatched on Rune's UI thread.
use super::*;
#[cfg(unix)]
use std::os::unix::{
    fs::{DirBuilderExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
type Reply = Sender<Value>;
#[derive(Default)]
pub struct Control {
    pub path: PathBuf,
    rx: Option<Receiver<(Value, Reply)>>,
    pending: HashMap<u64, (Reply, Instant)>,
    seq: u64,
}
fn directory() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(data_dir)
        .join("adhd-control")
}
impl Drop for Control {
    fn drop(&mut self) {
        if self.rx.is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
impl Control {
    pub fn start(wake: Waker) -> Self {
        #[cfg(unix)]
        match Self::listen(wake) {
            Ok(c) => return c,
            Err(e) => eprintln!("ADHD control: {e}"),
        }
        Self::default()
    }
    #[cfg(unix)]
    fn listen(wake: Waker) -> io::Result<Self> {
        let dir = directory();
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&dir)?;
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other("Control directory must be private"));
        }
        let path = dir.join(format!("{}.sock", std::process::id()));
        let server = UnixListener::bind(&path)?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let wake = wake.clone();
                let tx = tx.clone();
                thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut line = String::new();
                    let mut stream = BufReader::new(stream);
                    if (&mut stream).take(8 << 20).read_line(&mut line).is_err() {
                        return;
                    }
                    if let Ok(req) = serde_json::from_str(&line) {
                        let (reply, rx) = mpsc::channel();
                        if tx.send((req, reply)).is_err() {
                            return;
                        }
                        wake();
                        if let Ok(v) = rx.recv_timeout(Duration::from_secs(55)) {
                            let _ = writeln!(stream.get_mut(), "{v}");
                        }
                    }
                });
            }
        });
        Ok(Self {
            path,
            rx: Some(rx),
            pending: HashMap::new(),
            seq: 0,
        })
    }
}
#[cfg(unix)]
fn call(msg: Value) -> io::Result<Value> {
    let mut stream = if let Some(path) = std::env::var_os("ADHD_PIPE") {
        UnixStream::connect(path)?
    } else {
        std::fs::read_dir(directory())?
            .flatten()
            .find_map(|p| UnixStream::connect(p.path()).ok())
            .ok_or(io::Error::other("No ADHD window running"))?
    };
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    writeln!(stream, "{msg}")?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}
#[cfg(not(unix))]
fn call(_: Value) -> io::Result<Value> {
    Err(io::Error::other("Use ADHD.exe for Windows MCP"))
}
fn schemas() -> Value {
    let raw = include_str!("../../control.h")
        .split_once("R\"json(")
        .unwrap()
        .1
        .split_once(")json\"")
        .unwrap()
        .0;
    serde_json::from_str(&raw.replace("Windows media controls", "desktop media controls")).unwrap()
}
fn rpc(msg: Value) -> Value {
    let id = &msg["id"];
    let params = &msg["params"];
    let result = match msg["method"].as_str().unwrap_or("") {
        "initialize" => {
            json!({
                "protocolVersion":params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities":{"tools":{}},
                "serverInfo":{"name":"adhd","version":env!("CARGO_PKG_VERSION")},
                "instructions":"Call list_tabs first. Do not type into your own tab."
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":schemas()}),
        "tools/call" => {
            let v = call(json!({
                "tool":params["name"],
                "args":params["arguments"],
                "caller":std::env::var("ADHD_TAB").unwrap_or_default()
            }))
            .unwrap_or_else(|e| failure(e.to_string()));
            let mut content = vec![json!({"type":"text","text":v["text"].as_str().unwrap_or("")})];
            if let Some(image) = v["image"].as_str() {
                content.push(json!({"type":"image","mimeType":"image/png","data":image}));
            }
            json!({"content":content,"isError":v["ok"]!=true})
        }
        _ => {
            return json!({"id":id,"jsonrpc":"2.0","error":{"code":-32601,"message":"Unknown method"}});
        }
    };
    json!({"id":id,"jsonrpc":"2.0","result":result})
}
pub fn cli() -> bool {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--mcp") => {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                match serde_json::from_str::<Value>(&line) {
                    Ok(v) if v.get("id").is_some() => println!("{}", rpc(v)),
                    Ok(_) => {}
                    Err(_) => println!(
                        "{}",
                        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Invalid JSON"}})
                    ),
                }
            }
            true
        }
        Some("--music") => {
            let reply = call(
                json!({"tool":"music","args":{"action":args.next().unwrap_or("status".into())}}),
            )
            .unwrap_or_else(|e| failure(e.to_string()));
            println!("{}", reply["text"].as_str().unwrap_or(""));
            true
        }
        _ => false,
    }
}
fn failure(e: String) -> Value {
    json!({"ok":false,"text":e})
}
impl State {
    pub fn commands(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        while let Some((msg, reply)) = self.control.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            changed = true;
            match self.dispatch(&msg, tx) {
                Ok(Some(text)) => {
                    let _ = reply.send(json!({"ok":true,"text":text}));
                }
                Ok(None) => {
                    self.control
                        .pending
                        .insert(self.control.seq, (reply, Instant::now()));
                }
                Err(e) => {
                    let _ = reply.send(failure(e));
                }
            }
        }
        for v in self.web.replies.drain(..) {
            if let Some(id) = v["id"].as_u64()
                && let Some((tx, _)) = self.control.pending.remove(&id)
            {
                let _ = tx.send(v);
            }
        }
        self.control.pending.retain(|_, (tx, start)| {
            if self.web.mode.is_empty() || start.elapsed().as_secs() > 45 {
                let _ = tx.send(failure("Browser closed or timed out".into()));
                false
            } else {
                true
            }
        });
        changed
    }
    fn dispatch(&mut self, msg: &Value, tx: &mut Tx) -> Result<Option<String>, String> {
        let a = &msg["args"];
        let tool = msg["tool"].as_str().ok_or("Missing tool")?;
        let caller = msg["caller"].as_str().and_then(|v| v.parse::<u32>().ok());
        let text = match tool {
            "list_tabs" => {
                let tabs = self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        json!({
                        "id":t.id,
                        "title":t.name(),
                        "index":i+1,
                        "active":i==self.active,
                        "unread":t.unread,
                        "self":caller==Some(t.id)
                        })
                    })
                    .collect();
                Value::Array(tabs).to_string()
            }
            "new_tab" => self.open(a)?.to_string(),
            "select_tab" | "rename_tab" | "send_text" | "read_tab" | "close_tab" => {
                let i = self
                    .tabs
                    .iter()
                    .position(|t| a["id"] == t.id)
                    .ok_or("No such tab")?;
                let tab = &mut self.tabs[i];
                match tool {
                    "select_tab" => self.select(i),
                    "close_tab" => {
                        if caller == Some(tab.id) && a["force"] != true {
                            return Err("Closing your own tab requires force".into());
                        }
                        self.close(i, tx);
                    }
                    "rename_tab" => tab.label = a["title"].as_str().ok_or("Missing title")?.into(),
                    "send_text" => {
                        let mut text = a["text"]
                            .as_str()
                            .ok_or("Missing text")?
                            .replace("\r\n", "\r")
                            .replace('\n', "\r");
                        if a["enter"] == true {
                            text.push('\r');
                        }
                        tab.session.write(text.into_bytes());
                    }
                    _ => {
                        let txt = tab.visible();
                        let lines = txt.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>();
                        return Ok(Some(if let Some(n) = a["lines"].as_u64() {
                            lines[lines.len().saturating_sub(n as usize)..].join("\n")
                        } else {
                            txt
                        }));
                    }
                }
                "OK".into()
            }
            "notes_show" | "notes_read" | "notes_write" | "notes_pads" => {
                let r = self.notes.request(tool, a).map_err(|e| e.to_string())?;
                if self.notes.open {
                    self.web.close()
                }
                r
            }
            "music" => self.music(a["action"].as_str().unwrap_or("status")),
            "notify" => {
                self.banner = Some((
                    a["text"].as_str().ok_or("Missing message")?.into(),
                    Instant::now()
                        + Duration::from_secs_f64(
                            a["seconds"].as_f64().unwrap_or(5.).clamp(1., 30.),
                        ),
                ));
                "OK".into()
            }
            "browser_close" => {
                if !self.web.video() {
                    self.web.close();
                }
                "Closed".into()
            }
            "youtube" if a["close"] == true => {
                if self.web.video() {
                    self.web.close();
                }
                "Closed".into()
            }
            "youtube" | "youtube_signin" | "browser_open" | "browser_navigate" | "browser_back"
            | "browser_read" | "browser_click" | "browser_type" | "browser_press"
            | "browser_eval" | "browser_screenshot" => {
                let mode = if tool == "youtube" {
                    let short = a["shorts"] == true
                        || a["url"].as_str().is_some_and(|v| v.contains("/shorts/"))
                        || (a["shorts"].is_null()
                            && a["url"].is_null()
                            && self.web.mode == "shorts");
                    if let Some(i) = ["top-left", "top-right", "bottom-left", "bottom-right"]
                        .iter()
                        .position(|v| a["corner"] == *v)
                    {
                        self.fx.cfg.corner = i
                    }
                    if let Some(n) = a["size"].as_f64() {
                        self.fx.cfg.size[short as usize] =
                            n.clamp(10., if short { 60. } else { 80. }) as u16;
                    }
                    self.fx.save();
                    if a["shorts"].is_null()
                        && a["url"].is_null()
                        && (!a["corner"].is_null() || !a["size"].is_null())
                    {
                        return Ok(Some("Player settings saved".into()));
                    }
                    if short { "shorts" } else { "youtube" }
                } else {
                    "browser"
                };
                self.notes.open = false;
                self.web
                    .start(mode, self.wake.clone().ok_or("No window")?)?;
                self.control.seq += 1;
                self.web
                    .send(json!({"id":self.control.seq,"tool":tool,"args":a}));
                return Ok(None);
            }
            _ => return Err("Unknown tool".into()),
        };
        Ok(Some(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_list_matches_windows() {
        let result = rpc(json!({"method":"tools/list","id":1}));
        let tools = result["result"]["tools"].as_array().unwrap();
        let names: std::collections::HashSet<_> =
            tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), tools.len());
        for tool in [
            "list_tabs",
            "read_tab",
            "music",
            "browser_screenshot",
            "notes_pads",
            "youtube_signin",
            "notify",
        ] {
            assert!(names.contains(tool));
        }
    }
    #[test]
    fn mcp_handshake_and_errors() {
        let hello = rpc(
            json!({"method":"initialize","id":"hello","params":{"protocolVersion":"2025-06-18"}}),
        );
        assert_eq!(hello["id"], "hello");
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            rpc(json!({"method":"missing","id":2}))["error"]["code"],
            -32601
        );
    }
}
