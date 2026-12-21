use super::*;
use rune::{ScrollSpec, TextEdit, text_input};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use ui::*;

pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap().to_string_lossy(),
        std::process::id()
    ));
    let mut opts = fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    let r = file.write_all(bytes).and_then(|_| fs::rename(&tmp, path));
    if r.is_err() {
        let _ = fs::remove_file(tmp);
    }
    r
}
fn path(name: &str) -> io::Result<PathBuf> {
    if name.trim().is_empty()
        || name.len() > 120
        || name.starts_with('.')
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err(io::Error::other("Invalid pad name"));
    }
    let p = data_dir().join("notes").join(format!("{name}.md"));
    if p.is_symlink() {
        return Err(io::Error::other("Cannot open a symlink"));
    }
    Ok(p)
}
pub struct Notes {
    pub open: bool,
    pub preview: bool,
    pub body: TextEdit,
    name: String,
    saved: String,
    pads: Vec<String>,
    field: TextEdit,
    action: String,
}
impl Notes {
    pub fn new() -> Self {
        let mut n = Self {
            open: false,
            preview: false,
            body: TextEdit::new(""),
            name: "Scratch".into(),
            saved: String::new(),
            pads: vec![],
            field: TextEdit::new(""),
            action: String::new(),
        };
        n.list();
        let name = fs::read_to_string(data_dir().join("active-pad"))
            .ok()
            .filter(|p| n.pads.contains(p))
            .unwrap_or_else(|| n.pads[0].clone());
        if let Ok(body) = path(&name).and_then(fs::read_to_string) {
            n.load(&name, body);
        }
        n
    }
    fn list(&mut self) {
        self.pads = fs::read_dir(data_dir().join("notes"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                f.file_name()
                    .to_str()?
                    .strip_suffix(".md")
                    .map(String::from)
            })
            .filter(|n| path(n).is_ok())
            .collect();
        if self.pads.is_empty() {
            self.pads.push("Scratch".into());
        }
        self.pads.sort();
    }
    fn load(&mut self, name: &str, body: String) {
        self.name = name.into();
        self.saved = body.clone();
        self.body = TextEdit::new(body);
        self.action.clear();
    }
    pub fn flush(&mut self) -> io::Result<()> {
        if self.saved != self.body.text {
            save(&path(&self.name)?, self.body.text.as_bytes())?;
            self.saved = self.body.text.clone();
        }
        Ok(())
    }
    pub fn request(&mut self, tool: &str, a: &Value) -> io::Result<String> {
        self.flush()?;
        let name = a[if tool == "notes_pads" { "name" } else { "pad" }]
            .as_str()
            .unwrap_or(&self.name)
            .to_owned();
        let p = path(&name)?;
        if tool == "notes_read" {
            return if name == self.name {
                Ok(self.body.text.clone())
            } else {
                fs::read_to_string(p)
            };
        }
        if tool == "notes_write" {
            let mut body = if a["append"] == true && p.exists() {
                fs::read_to_string(&p)?
            } else {
                String::new()
            };
            body.push_str(a["text"].as_str().ok_or(io::Error::other("Missing text"))?);
            save(&p, body.as_bytes())?;
            if name == self.name {
                self.load(&name, body)
            }
        } else {
            let action = if tool == "notes_show" {
                "switch"
            } else {
                a["action"].as_str().unwrap_or("list")
            };
            match action {
                "create" => {
                    if p.exists() {
                        return Err(io::ErrorKind::AlreadyExists.into());
                    }
                    save(&p, b"")?;
                    self.load(&name, String::new());
                }
                "rename" => {
                    let to = a["to"].as_str().unwrap_or("");
                    let dest = path(to)?;
                    if dest.exists() {
                        return Err(io::ErrorKind::AlreadyExists.into());
                    }
                    if !p.exists() && name == self.name {
                        save(&p, self.body.text.as_bytes())?;
                    }
                    fs::rename(p, dest)?;
                    if name == self.name {
                        self.name = to.into();
                    }
                }
                "delete" => {
                    let trash = data_dir().join("notes/trash");
                    fs::create_dir_all(&trash)?;
                    if p.exists() {
                        fs::rename(
                            p,
                            trash.join(format!(
                                "{}-{name}.md",
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap()
                                    .as_nanos()
                            )),
                        )?;
                    }
                    self.list();
                    if name == self.name {
                        let next = self.pads[0].clone();
                        let p = path(&next)?;
                        self.load(
                            &next,
                            if p.exists() {
                                fs::read_to_string(p)?
                            } else {
                                String::new()
                            },
                        );
                    }
                }
                "switch" => {
                    if name != self.name {
                        self.load(&name, fs::read_to_string(p)?);
                    }
                    self.open = a["close"] != true;
                    if let Some(mode) = a["mode"].as_str() {
                        self.preview = mode == "view";
                    }
                }
                "list" => {}
                _ => return Err(io::Error::other("Unknown pad action")),
            }
        }
        self.list();
        self.action.clear();
        save(&data_dir().join("active-pad"), self.name.as_bytes())?;
        Ok(self
            .pads
            .iter()
            .map(|n| format!("{} {n}", if *n == self.name { "*" } else { " " }))
            .collect::<Vec<_>>()
            .join("\n"))
    }
    fn submit(s: &mut State, tx: &mut Tx) {
        let n = &mut s.notes;
        let a = json!({"action":n.action,"name":if n.action=="create"{&n.field.text}else{&n.name},"to":n.field.text});
        if let Err(e) = n.request("notes_pads", &a) {
            s.notice(e.to_string())
        } else {
            tx.focus("note", false)
        }
    }
    pub fn key(&mut self, e: &KeyEvent, c: char, ctrl: bool, tx: &mut Tx) -> bool {
        if tx.focused() == Some("pad") {
            if matches!(e.key, Key::Escape) {
                self.action.clear();
                tx.focus("note", false);
                return true;
            }
            return false;
        }
        if ctrl && c == 'e' {
            self.preview = !self.preview;
            if !self.preview {
                tx.focus("note", false)
            }
            return true;
        }
        if tx.focused() != Some("note") {
            return false;
        }
        let edit = &mut self.body;
        let pos = edit.focus;
        let line = &edit.text[..pos];
        let start = line.rfind('\n').map_or(0, |i| i + 1);
        let line = &line[start..];
        let indent = &line[..line.len() - line.trim_start().len()];
        let trim = line.trim_start();
        if ctrl && matches!(c, 'b' | 'i') {
            let m = if c == 'b' { "**" } else { "*" };
            let a = edit.anchor.min(pos);
            let selected = edit.selected().to_string();
            edit.insert(&format!("{m}{selected}{m}"));
            edit.set_selection(a + m.len(), a + m.len() + selected.len());
            return true;
        }
        if ctrl && c == 'l' {
            let rest = edit.text[start..].trim_start_matches(' ');
            let (len, mark) = if rest.starts_with("- [ ] ") {
                (6, "- [x] ")
            } else if rest.starts_with("- [x] ") {
                (6, "- [ ] ")
            } else if rest.starts_with("- ") {
                (2, "- [ ] ")
            } else {
                (0, "- [ ] ")
            };
            let at = start + indent.len();
            edit.set_selection(at, at + len);
            edit.insert(mark);
            return true;
        }
        if matches!(e.key, Key::Tab) {
            if !e.mods.shift {
                edit.insert("    ")
            } else {
                let n = indent.len().min(4);
                edit.set_selection(start, start + n);
                edit.insert("");
            }
            return true;
        }
        if matches!(e.key, Key::Enter) && !e.mods.shift {
            let prefix = if trim.starts_with("- [ ] ") || trim.starts_with("- [x] ") {
                "- [ ] ".into()
            } else if let Some(mark) = ["- ", "* ", "+ "].into_iter().find(|m| trim.starts_with(m))
            {
                mark.to_string()
            } else if let Some((n, _)) = trim.split_once(". ")
                && let Ok(n) = n.parse::<u32>()
            {
                format!("{}. ", n.saturating_add(1))
            } else {
                return false;
            };
            if trim.len() == prefix.len() {
                edit.set_selection(start, pos);
                edit.insert("")
            } else {
                edit.insert(&format!("\n{indent}{prefix}"))
            }
            return true;
        }
        false
    }
    pub fn view(&self, w: f32) -> El {
        let mut top = row().center_y().gap(3.).child(
            btn(&self.name, true, |s, _| {
                s.notes.action = if s.notes.action == "list" { "" } else { "list" }.into()
            })
            .grow(1.)
            .min_w(0.),
        );
        for (title, action) in [("+", "create"), ("✎", "rename"), ("−", "delete")] {
            top = top.child(btn(title, false, move |s, tx| {
                s.notes.field = TextEdit::new(if action == "rename" {
                    &s.notes.name
                } else {
                    ""
                });
                s.notes.action = action.into();
                if action != "delete" {
                    tx.focus_when_shown("pad", false)
                }
            }));
        }
        top = top
            .child(btn(
                if self.preview { "Edit" } else { "View" },
                true,
                |s, tx| {
                    s.notes.preview = !s.notes.preview;
                    if !s.notes.preview {
                        tx.focus_when_shown("note", false)
                    }
                },
            ))
            .child(btn("×", false, |s, tx| s.show("notes", tx)));
        let mut pane = col()
            .w((w * 0.38).clamp(310., 660.).min(w * 0.8))
            .h_full()
            .padding(10.)
            .radius(10.)
            .fill(color(BAR))
            .gap(8.)
            .child(top);
        if self.action == "list" {
            let mut list = col().key("pads").max_h(170.).scroll(ScrollSpec::default());
            for pad in &self.pads {
                let name = pad.clone();
                list = list.child(btn(pad, self.name == *pad, move |s, _| {
                    if let Err(e) = s
                        .notes
                        .request("notes_pads", &json!({"action":"switch","name":name}))
                    {
                        s.notice(e.to_string())
                    }
                }));
            }
            pane = pane.child(list);
        } else if !self.action.is_empty() {
            let mut line = row().center_y();
            if self.action != "delete" {
                line = line.child(
                    text_input(&self.field, TextStyle::new(14., 400.))
                        .key("pad")
                        .label("Pad name")
                        .grow(1.)
                        .single_line()
                        .color(color(CYAN))
                        .on_edit(|s: &mut State| &mut s.notes.field)
                        .on_submit(Self::submit),
                );
            }
            pane = pane.child(
                line.child(btn(
                    if self.action == "delete" {
                        "Move to trash"
                    } else {
                        "Save"
                    },
                    true,
                    Self::submit,
                ))
                .child(btn("Cancel", false, |s, _| s.notes.action.clear())),
            );
        }
        if self.preview {
            return pane.child(self.markdown());
        }
        pane.child(
            text_input(
                &self.body,
                TextStyle::new(15., 400.)
                    .family(rune::Family::intern(MONO))
                    .lh(23.),
            )
            .key("note")
            .label("Markdown note")
            .wrap()
            .spans(self.highlights())
            .w_full()
            .grow(1.)
            .min_h(0.)
            .return_inserts_newline(true)
            .color(color(screen::FOREGROUND))
            .on_edit(|s: &mut State| &mut s.notes.body),
        )
    }
    fn highlights(&self) -> Vec<rune::Span> {
        let mut offset = 0;
        self.body
            .text
            .split_inclusive('\n')
            .filter_map(|line| {
                let start = offset;
                offset += line.len();
                let ink = match line.trim_start().chars().next() {
                    Some('#') => ACCENT,
                    Some('>' | '*' | '+' | '-') => CYAN,
                    Some('`') => [255, 195, 125],
                    _ => return None,
                };
                Some(rune::Span::new(start, offset).color(color(ink)))
            })
            .collect()
    }
    fn markdown(&self) -> El {
        use pulldown_cmark::{Event as E, Options, Parser, Tag, TagEnd};
        let mut body = String::new();
        let mut spans = vec![];
        let mut links = vec![];
        let mut size = 15.;
        let mut bold = false;
        let mut italic = false;
        let mut code = false;
        let mut link = None;
        let mut lists = vec![];
        for (event, range) in Parser::new_ext(
            &self.body.text,
            Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS,
        )
        .into_offset_iter()
        {
            match event {
                E::Start(Tag::Heading { level, .. }) => {
                    size = 28. - level as u8 as f32 * 2.;
                    bold = true
                }
                E::End(TagEnd::Heading(_)) => {
                    size = 15.;
                    bold = false;
                    body.push('\n')
                }
                E::Start(Tag::Strong) => bold = true,
                E::End(TagEnd::Strong) => bold = false,
                E::Start(Tag::Emphasis) => italic = true,
                E::End(TagEnd::Emphasis) => italic = false,
                E::Start(Tag::CodeBlock(_)) => code = true,
                E::End(TagEnd::CodeBlock) => code = false,
                E::Start(Tag::BlockQuote(_)) => body.push_str("┃  "),
                E::Start(Tag::Link { dest_url, .. }) => link = Some(dest_url.to_string()),
                E::End(TagEnd::Link) => link = None,
                E::Start(Tag::List(n)) => lists.push(n),
                E::End(TagEnd::List(_)) => {
                    lists.pop();
                }
                E::Start(Tag::Item) => {
                    if !body.is_empty() && !body.ends_with('\n') {
                        body.push('\n')
                    }
                    body.push_str(&"    ".repeat(lists.len().saturating_sub(1)));
                    if let Some(Some(num)) = lists.last_mut() {
                        body.push_str(&format!("{num}. "));
                        *num = num.saturating_add(1)
                    } else {
                        body.push_str("• ")
                    }
                }
                E::End(TagEnd::Paragraph | TagEnd::TableHead | TagEnd::TableRow)
                | E::SoftBreak
                | E::HardBreak => body.push('\n'),
                E::End(TagEnd::TableCell) => body.push_str("   │   "),
                E::TaskListMarker(done) => {
                    let start = body.len();
                    body.push_str(if done { "☑ " } else { "☐ " });
                    links.push(rune::Link::new(
                        start..body.len(),
                        format!("task:{}", range.start),
                    ));
                }
                E::Text(_) | E::Code(_) => {
                    let start = body.len();
                    let mono = code || matches!(event, E::Code(_));
                    if let E::Text(t) | E::Code(t) = event {
                        body.push_str(&t);
                    }
                    let mut span = rune::Span::new(start, body.len()).size(size);
                    if bold {
                        span = span.bold()
                    }
                    if italic {
                        span = span.italic()
                    }
                    if mono {
                        span = span.mono().color(color([255, 195, 125])).bg(color(LIT), 1.)
                    }
                    if size > 15. {
                        span = span.color(color(ACCENT))
                    }
                    if let Some(url) = link
                        .as_ref()
                        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                    {
                        links.push(rune::Link::new(start..body.len(), url));
                        span = span.underline(color(CYAN)).color(color(CYAN));
                    }
                    spans.push(span);
                }
                E::Rule => body.push_str("──────────────────\n"),
                _ => {}
            }
        }
        let mut doc = text(body)
            .wrap_anywhere()
            .w_full()
            .font(TextStyle::new(15., 400.).lh(28.))
            .color(color(screen::FOREGROUND))
            .spans(spans);
        for link in links {
            doc = doc.link(link);
        }
        col()
            .key("preview")
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .child(doc.on_link(|s: &mut State, id, _| {
                if let Some(n) = id
                    .strip_prefix("task:")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let b = &mut s.notes.body;
                    if let Some(mark) = b.text.get(n..n + 3) {
                        let done = mark == "[ ]";
                        b.set_selection(n, n + 3);
                        b.insert(if done { "[x]" } else { "[ ]" });
                    }
                } else if id.starts_with("https://") || id.starts_with("http://") {
                    let _ = std::process::Command::new("xdg-open").arg(id).spawn();
                }
            }))
    }
}

#[test]
fn pad_names_stay_inside_notes() {
    for name in ["", "..", "../other", "a/b", "a\\b", "\0", "\n"] {
        assert!(path(name).is_err());
    }
    assert!(path("Project 🌊").unwrap().ends_with("notes/Project 🌊.md"));
}
