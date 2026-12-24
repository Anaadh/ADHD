//! What agents can do with the window, `main.cpp` `handleRequest`. The requests come from
//! `control.rs`, and `tools.json` describes them.

use std::path::PathBuf;

use rune::Tx;
use serde_json::{Value, json};

use crate::control::Job;
use crate::fx::Key as Touch;
use crate::music::{Command, clock};
use crate::notes;
use crate::settings::Id;
use crate::sound::Cue;
use crate::web::Task;
use crate::{MAX_TABS, State};

type Answer = Result<String, String>;

impl State {
    /// Answers the requests that came in, and the ones that had to wait.
    pub fn serve(&mut self, tx: &mut Tx) -> bool {
        let jobs: Vec<Job> = self
            .control
            .iter()
            .flat_map(|c| c.jobs.try_iter())
            .collect();
        let served = !jobs.is_empty();
        for job in jobs {
            if let Some(job) = self.request(job, tx) {
                // The player has to report the change before the answer.
                self.waiting.push((self.time + 0.9, job));
                tx.wake_after(std::time::Duration::from_millis(920));
            }
        }
        while let Some(i) = self.waiting.iter().position(|(at, _)| *at <= self.time) {
            finish(&self.waiting.remove(i).1, self.playing());
        }
        served
    }

    /// Returns the job when its answer comes later.
    fn request(&mut self, job: Job, tx: &mut Tx) -> Option<Job> {
        let Ok(request) = serde_json::from_str::<Value>(&job.request) else {
            finish(&job, Err("Malformed request.".into()));
            return None;
        };
        let (tool, args) = (
            request["tool"].as_str().unwrap_or_default(),
            &request["args"],
        );
        if tool.starts_with("browser_") || tool.starts_with("youtube") {
            match &self.web {
                Some(web) => web.send(Task {
                    tool: tool.into(),
                    args: args.clone(),
                    job: Some(job),
                }),
                None => finish(&job, Err("The browser is off.".into())),
            }
            return None;
        }
        if tool == "music" {
            return match self.music_action(args["action"].as_str().unwrap_or("status")) {
                Ok(true) => Some(job),
                Ok(false) => {
                    finish(&job, self.playing());
                    None
                }
                Err(why) => {
                    finish(&job, Err(why));
                    None
                }
            };
        }
        let caller = request["caller"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .unwrap_or(0);
        finish(&job, self.tool(tool, args, caller, tx));
        None
    }

    fn tool(&mut self, tool: &str, args: &Value, caller: u32, tx: &mut Tx) -> Answer {
        let arg = |name: &str| args[name].as_str().unwrap_or_default();
        let flag = |name: &str| args[name].as_bool().unwrap_or(false);
        match tool {
            "list_tabs" => {
                let list: Vec<Value> = (0..self.tabs.len())
                    .map(|i| {
                        let tab = &self.tabs[i];
                        let mut entry = json!({
                            "id": tab.id, "index": i + 1, "title": self.tab_name(i), "active": i == self.active,
                            "unread": tab.unread, "self": tab.id == caller,
                        });
                        let panes = tab.layout.ids().len();
                        if panes > 1 {
                            entry["panes"] = json!(panes);
                        }
                        entry
                    })
                    .collect();
                return Ok(Value::from(list).to_string());
            }
            "new_tab" => {
                if self.tabs.len() >= MAX_TABS {
                    return Err(format!("The window already has {MAX_TABS} tabs."));
                }
                let cwd = Some(arg("cwd"))
                    .filter(|dir| !dir.is_empty())
                    .map(PathBuf::from);
                if cwd.as_ref().is_some_and(|dir| !dir.is_dir()) {
                    return Err("cwd is not a folder.".into());
                }
                let name = Some(arg("title")).filter(|t| !t.is_empty()).map(Into::into);
                let i = self
                    .add_tab(cwd, name)
                    .map_err(|e| format!("Could not start the shell: {e}"))?;
                if args["focus"].as_bool().unwrap_or(true) {
                    self.select(i, tx);
                } else {
                    self.arrange_tab(i);
                }
                let command = arg("command");
                let pane = self.tabs[i].layout.focus();
                if !command.is_empty()
                    && let Some(pane) = self.panes.get_mut(&pane)
                {
                    pane.input(format!("{}\r", typed(command)).into_bytes());
                }
                return Ok(json!({"id": self.tabs[i].id}).to_string());
            }
            "notify" => {
                if arg("text").is_empty() {
                    return Err("text is empty.".into());
                }
                let seconds = args["seconds"].as_f64().unwrap_or(5.0).clamp(1.0, 30.0);
                self.say(arg("text"), seconds, tx);
                self.sound.play(Cue::Paste, self.time);
                return Ok("Shown.".into());
            }
            _ => {}
        }
        if tool.starts_with("notes_") {
            return self.notes_tool(tool, args, tx);
        }
        if ![
            "close_tab",
            "select_tab",
            "rename_tab",
            "send_text",
            "read_tab",
        ]
        .contains(&tool)
        {
            return Err(format!("Unknown tool {tool}."));
        }
        let id = args["id"].as_f64().unwrap_or(-1.0);
        let i = self
            .tabs
            .iter()
            .position(|tab| tab.id as f64 == id)
            .ok_or_else(|| format!("No tab with id {id}. Call list_tabs."))?;
        let focus = self.tabs[i].layout.focus();
        match tool {
            "close_tab" => {
                if self.tabs[i].id == caller && !flag("force") {
                    return Err("That is your own tab. Pass force to close it.".into());
                }
                self.close_tab(i, tx);
                Ok(format!("Closed tab {id}."))
            }
            "select_tab" => {
                if i != self.active {
                    self.select(i, tx);
                }
                Ok(format!("Tab {id} is active."))
            }
            "rename_tab" => {
                if arg("title").is_empty() {
                    return Err("title is empty.".into());
                }
                self.tabs[i].name = Some(arg("title").into());
                Ok("Renamed.".into())
            }
            "send_text" => {
                let mut text = typed(arg("text"));
                let enter = flag("enter");
                if enter {
                    text.push('\r');
                }
                let sent = text.len();
                if i == self.active {
                    self.input(
                        focus,
                        text.into_bytes(),
                        if enter { Touch::Submit } else { Touch::Tap },
                    );
                } else if let Some(pane) = self.panes.get_mut(&focus) {
                    pane.input(text.into_bytes());
                }
                Ok(format!("Sent {sent} bytes to tab {id}."))
            }
            _ => {
                let lines = args["lines"].as_f64().unwrap_or(0.0).max(0.0) as usize;
                Ok(self
                    .panes
                    .get(&focus)
                    .map_or(String::new(), |pane| pane.screen(&self.palette, lines)))
            }
        }
    }

    /// Does a music action. Returns whether the answer has to wait for the player.
    fn music_action(&mut self, action: &str) -> Result<bool, String> {
        if !self.music.on() {
            return Err("Music is off in test modes.".into());
        }
        let command = match action {
            "status" => return Ok(false),
            "sync_on" | "sync_off" => {
                self.set(Id::BeatSync, (action == "sync_on") as i32, true);
                return Ok(false);
            }
            "toggle" => Command::Toggle,
            "play" => Command::Play,
            "pause" => Command::Pause,
            "next" | "skip" => Command::Next,
            "previous" | "prev" => Command::Previous,
            _ => {
                return Err(format!(
                    "Unknown action {action}. Use status, toggle, play, pause, next, previous, sync_on or sync_off."
                ));
            }
        };
        self.music.send(command);
        Ok(true)
    }

    fn playing(&self) -> Answer {
        let sync = if self.fx.prefs.on(Id::BeatSync) {
            "Beat sync on."
        } else {
            "Beat sync off."
        };
        let Some(song) = self.music.song() else {
            return Ok(format!(
                "No music app is playing. Open Spotify and start a song.\n{sync}"
            ));
        };
        let state = if song.playing { "Playing" } else { "Paused" };
        let mut out = format!("{state} {}", song.title);
        if !song.artist.is_empty() {
            out += &format!(" - {}", song.artist);
        }
        if song.duration > 1.0 {
            out += &format!("  [{} / {}]", clock(song.now()), clock(song.duration));
        }
        Ok(format!("{out}\n{sync}"))
    }

    fn notes_tool(&mut self, tool: &str, args: &Value, tx: &mut Tx) -> Answer {
        let arg = |name: &str| args[name].as_str().unwrap_or_default();
        // What the user typed a moment ago comes first.
        self.pad.save();
        let Some(pads) = self.pad.pads() else {
            return Err("The notes folder could not be opened.".into());
        };
        let named = Some(arg("pad")).filter(|name| !name.is_empty());
        let done = match tool {
            "notes_show" => {
                if let Some(name) = named {
                    pads.select(&pads.known(name)?);
                }
                let want = args["close"] != true;
                if let Some(mode) = args["mode"].as_str() {
                    self.pad.reading = mode == "view";
                }
                if want != self.pad.open {
                    self.toggle_pad(tx);
                }
                Ok(format!(
                    "The notes pad is {}.",
                    if want { "open" } else { "closed" }
                ))
            }
            "notes_pads" => {
                match args["action"].as_str().unwrap_or("list") {
                    "list" => {}
                    "create" => pads.create(arg("name"))?,
                    "rename" => {
                        let current = pads.current();
                        let from = Some(arg("name"))
                            .filter(|n| !n.is_empty())
                            .unwrap_or(&current);
                        pads.rename(from, arg("to"))?;
                    }
                    "delete" => pads.remove(arg("name"))?,
                    "switch" => pads.select(&pads.known(arg("name"))?),
                    _ => return Err("action is list, create, rename, delete or switch.".into()),
                }
                let current = pads.current();
                let mut out = "Pads (* is open in the notes pane):".to_string();
                for pad in pads.list() {
                    out += if pad == current { "\n* " } else { "\n  " };
                    out += &pad;
                }
                Ok(out)
            }
            "notes_read" => {
                let name = named.map_or_else(|| Ok(pads.current()), |name| pads.known(name))?;
                pads.load(&name)
                    .map_err(|e| format!("The pad could not be read: {e}"))
            }
            "notes_write" => {
                let name = match named {
                    None => pads.current(),
                    Some(name) => pads.find(name).map_or_else(|| notes::named(name), Ok)?,
                };
                let mut text = arg("text").to_string();
                if args["append"] == true {
                    let mut old = pads
                        .load(&name)
                        .map_err(|e| format!("The pad could not be read: {e}"))?;
                    if !old.is_empty() && !old.ends_with('\n') {
                        old.push('\n');
                    }
                    text = old + &text;
                }
                pads.save(&name, &text)
                    .map_err(|e| format!("The notes could not be saved: {e}"))?;
                let file = pads.file(&name);
                Ok(format!(
                    "Saved {} bytes to the pad {name} ({}).",
                    text.len(),
                    file.display()
                ))
            }
            _ => return Err(format!("Unknown tool {tool}.")),
        };
        self.pad.reload();
        done
    }
}

fn finish(job: &Job, answer: Answer) {
    let (ok, text) = match answer {
        Ok(text) => (true, text),
        Err(text) => (false, text),
    };
    job.answer(json!({"ok": ok, "text": text}).to_string());
}

/// Text as the keyboard would send it: a line end is Enter.
fn typed(text: &str) -> String {
    text.replace("\r\n", "\r").replace('\n', "\r")
}
