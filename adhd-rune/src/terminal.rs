use super::*;
use alacritty_terminal::grid::Scroll;
impl State {
    pub fn reset(&mut self) {
        self.hashes.clear();
        self.fx.reset();
        self.selection = None;
        self.dirty = true;
    }
    pub fn notice(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), Instant::now() + Duration::from_secs(4)));
    }
    pub fn open(&mut self, a: &Value) -> Result<u32, String> {
        let id = self.next;
        let mut env = std::collections::HashMap::new();
        env.insert("ADHD_TAB".into(), id.to_string());
        env.insert(
            "ADHD_PIPE".into(),
            self.control.path.to_string_lossy().into_owned(),
        );
        env.insert(
            "ADHD_EXE".into(),
            std::env::current_exe()
                .map_err(|e| e.to_string())?
                .display()
                .to_string(),
        );
        let cwd = a["cwd"].as_str().map(PathBuf::from);
        if cwd
            .as_ref()
            .is_some_and(|p| !p.is_absolute() || !p.is_dir())
        {
            return Err("Invalid starting directory".into());
        }
        let (w, h, _) = self.cell();
        let session = Session::start(
            self.size,
            ((w * self.scale) as u16, (h * self.scale) as u16),
            self.wake.clone().ok_or("No window")?,
            cwd,
            env,
        )
        .map_err(|e| e.to_string())?;
        if let Some(cmd) = a["command"].as_str() {
            session.write(format!("{cmd}\r").into_bytes());
        }
        self.tabs.push(Tab {
            id,
            label: a["title"].as_str().unwrap_or_default().into(),
            title: "Shell".into(),
            unread: false,
            session,
        });
        self.next += 1;
        self.error = None;
        if self.tabs.len() == 1 || a["focus"] != false {
            self.select(self.tabs.len() - 1);
        }
        Ok(id)
    }
    pub fn select(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.web.focus = false;
            self.tabs[i].unread = false;
            self.reset();
        }
    }
    pub fn close(&mut self, i: usize, tx: &mut Tx) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            tx.close_window();
            return;
        }
        self.select((self.active - usize::from(i < self.active)).min(self.tabs.len() - 1));
    }
    pub fn send(&mut self, b: Vec<u8>) {
        if let Some(t) = self.tabs.get(self.active) {
            t.session.term.lock().scroll_display(Scroll::Bottom);
            t.session.write(b);
            self.selection = None;
            self.dirty = true;
        }
    }
    pub fn scroll(&mut self, delta: i32) {
        if let Some(t) = self.tabs.get(self.active) {
            t.session.term.lock().scroll_display(Scroll::Delta(delta));
            self.reset();
        }
    }
    pub fn copy(&mut self, tx: &mut Tx) -> bool {
        let Some((a, b)) = self.selection.take() else {
            return false;
        };
        let cols = self.size.cols as usize;
        let mut lines = vec![];
        for (i, row) in self.fx.prev.iter().enumerate() {
            if i * cols > b || (i + 1) * cols <= a {
                continue;
            }
            let line: String = row
                .iter()
                .enumerate()
                .filter(|(x, _)| (a..=b).contains(&(i * cols + x)))
                .map(|(_, c)| c.text.as_str())
                .collect();
            lines.push(line.trim_end().to_owned());
        }
        tx.copy(lines.join("\n"));
        true
    }
    pub fn paste(&mut self, tx: &mut Tx) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let id = tab.id;
        tx.read_clipboard(move |s: &mut State, c, _| {
            if s.tabs.get(s.active).map(|t| t.id) != Some(id) {
                return;
            }
            let mut body = c
                .text()
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\x1b', "");
            if let Some(image) = c.image() {
                let path = data_dir().join("clipboard").join(format!(
                    "{}.png",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                ));
                if let Err(e) = notes::save(&path, image.png()) {
                    s.notice(e.to_string());
                    return;
                }
                body = format!("'{}'", path.display().to_string().replace('\'', "'\"'\"'"));
            }
            if s.tabs[s.active]
                .session
                .term
                .lock()
                .mode()
                .contains(TermMode::BRACKETED_PASTE)
            {
                body = format!("\x1b[200~{body}\x1b[201~")
            } else {
                body = body.replace('\n', "\r")
            }
            s.send(body.into_bytes());
            s.fx.hit(2);
        });
    }
}
pub fn poll(s: &mut State, _t: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    for i in (0..s.tabs.len()).rev() {
        let t = &mut s.tabs[i];
        while let Ok(event) = t.session.events.try_recv() {
            match event {
                Event::Wakeup => {
                    if i == s.active {
                        s.dirty = true
                    } else if !t.unread {
                        t.unread = true;
                        changed = true;
                    }
                }
                Event::PtyWrite(text) => t.session.write(text.into_bytes()),
                Event::Title(title) => {
                    t.title = title;
                    changed = true
                }
                Event::ResetTitle => {
                    t.title = "Shell".into();
                    changed = true
                }
                Event::ColorRequest(n, reply) => {
                    let [r, g, b] = s.palette.get(n).copied().unwrap_or(if n == 257 {
                        BACKGROUND
                    } else {
                        screen::FOREGROUND
                    });
                    t.session
                        .write(reply(alacritty_terminal::vte::ansi::Rgb { r, g, b }).into_bytes());
                }
                Event::Exit | Event::ChildExit(_) => t.session.exited = true,
                _ => {}
            }
        }
        if t.session.exited {
            s.close(i, tx);
            changed = true;
        }
    }
    changed |= s.commands(tx);
    if let Some(t) = s.tabs.get(s.active)
        && (changed || s.dirty)
    {
        tx.set_title(format!("ADHD     /     {}", t.name()));
    }
    if s.dirty {
        s.dirty = false;
        s.refresh();
        changed = true;
    }
    if s.stats.on {
        s.stats.frames += 1;
        s.report();
    }
    if let Err(e) = s.notes.flush() {
        s.notice(e.to_string())
    }
    changed |= s.web.poll();
    changed |= s.media.poll(&mut s.fx, s.wake.clone());
    if let Some((_, until)) = &s.banner {
        if *until <= Instant::now() {
            s.banner = None;
            changed = true;
        } else {
            tx.wake_after(until.saturating_duration_since(Instant::now()));
        }
    }
    s.frames += 1;
    let dt = s.last.elapsed().as_secs_f32();
    if dt >= 1. {
        s.fps = s.frames as f32 / dt;
        s.frames = 0;
        s.last = Instant::now();
    }
    if s.fx.tick() {
        tx.wake_after(Duration::ZERO);
        changed = true;
    } else {
        tx.wake_after(Duration::from_millis(500));
    }
    changed
}

pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let c = match &e.key {
        Key::Command(c) => *c,
        Key::Text(t) => t.chars().next().unwrap_or_default(),
        _ => '\0',
    }
    .to_ascii_lowercase();
    let ctrl = e.mods.ctrl || e.mods.cmd;
    if ctrl && e.mods.shift {
        match c {
            't' => {
                if let Err(err) = s.open(&json!({})) {
                    s.notice(err)
                }
                tx.blur();
                return true;
            }
            'w' => {
                s.close(s.active, tx);
                return true;
            }
            'n' => {
                s.show("notes", tx);
                return true;
            }
            'b' => {
                s.show("browser", tx);
                return true;
            }
            's' | 'y' => {
                s.show(if c == 's' { "shorts" } else { "youtube" }, tx);
                return true;
            }
            'm' | 'p' | ']' | '[' => {
                s.music(match c {
                    'm' => "sync",
                    'p' => "toggle",
                    ']' => "next",
                    _ => "previous",
                });
                return true;
            }
            _ => {}
        }
    }
    if ctrl && e.mods.alt && s.web.video() && matches!(e.key, Key::Up | Key::Down) {
        let short = s.web.mode == "shorts";
        let v = &mut s.fx.cfg.size[short as usize];
        *v = if matches!(e.key, Key::Up) {
            v.saturating_add(4)
        } else {
            v.saturating_sub(4)
        }
        .clamp(10, if short { 60 } else { 80 });
        s.fx.save();
        return true;
    }
    if ctrl && matches!(e.key, Key::Tab) && !s.tabs.is_empty() {
        let n = s.tabs.len();
        s.select((s.active + if e.mods.shift { n - 1 } else { 1 }) % n);
        tx.blur();
        return true;
    }
    if ctrl && c == ',' {
        s.fx.panel = !s.fx.panel;
        tx.blur();
        return true;
    }
    if let Key::Function(n @ 6..=10) = e.key {
        s.fx.toggle(n);
        return true;
    }
    if s.fx.panel && s.fx.key(&e.key) {
        return true;
    }
    if s.notes.open && s.notes.key(e, c, ctrl, tx) {
        return true;
    }
    if tx
        .focused()
        .is_some_and(|k| matches!(k, "note" | "pad" | "address"))
    {
        return false;
    }
    if s.web.focus {
        if ctrl && c == 'v' {
            tx.read_clipboard(|s: &mut State, c, _| {
                s.web.send(json!({"tool":"paste","text":c.text()}))
            });
        } else {
            s.web.key(e);
        }
        return true;
    }
    if ctrl && matches!(c, '+' | '=' | '-' | '0') {
        s.points = match c {
            '0' => POINTS,
            '-' => s.points - 2.,
            _ => s.points + 2.,
        }
        .clamp(10., 40.);
        s.reset();
        s.layout(s.area.0, s.area.1, s.scale);
        return true;
    }
    if ctrl && c == 'c' && (s.copy(tx) || e.mods.shift) {
        return true;
    }
    if ctrl && c == 'v' || e.mods.shift && matches!(e.key, Key::Insert) {
        s.paste(tx);
        return true;
    }
    if e.mods.alt && c == 'v' {
        s.send(vec![22]);
        return true;
    }
    if e.mods.shift && matches!(e.key, Key::PageUp | Key::PageDown) {
        s.scroll(s.size.rows as i32 * if matches!(e.key, Key::PageUp) { 1 } else { -1 });
        return true;
    }
    let Some(t) = s.tabs.get(s.active) else {
        return false;
    };
    let mode = *t.session.term.lock().mode();
    if let Some(mut b) = input::encode(e, mode) {
        if e.mods.shift && matches!(e.key, Key::Enter) {
            b = b"\x1b\r".to_vec()
        }
        if ctrl && matches!(e.key, Key::Backspace) {
            b = vec![23]
        }
        s.fx.hit(match e.key {
            Key::Enter => 1,
            Key::Backspace | Key::Delete => 3,
            _ => 0,
        });
        s.send(b);
        return true;
    }
    false
}
pub fn view(s: &State, _: &mut Cx<State>) -> El {
    ui::root(s)
}
