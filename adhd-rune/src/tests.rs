//! Drives the real view with pointer, wheel, key and clipboard input, without a window or a shell.

use rune::{ClipboardContent, Env, Key, KeyEvent, Modifier, Mods, Runtime, WheelEvent};

use super::*;

const WINDOW: (f32, f32) = (1100.0, 710.0);
const CTRL: Mods = Mods {
    cmd: true,
    ctrl: true,
    ..Mods::NONE
};

struct App {
    rt: Runtime<State>,
    clipboard: rune::clipboard::MemoryClipboard,
}

impl App {
    fn new(text: &str) -> App {
        let mut state = init();
        state
            .panes
            .insert(0, Pane::fixed(text, Size { cols: 80, rows: 24 }));
        let mut rt = Runtime::new(state, view::view, WINDOW, Env::new(true, 1.0));
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        let mut app = App { rt, clipboard };
        app.settle();
        app
    }

    /// Runs frames until layout, polling and clipboard reads have caught up.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.rt.frame(1.0 / 60.0);
            self.rt.update(|s, tx| {
                let t = s.time + 1.0 / 60.0;
                poll(s, t, tx);
            });
        }
        self.rt.frame(1.0 / 60.0);
    }

    fn key(&mut self, key: Key, mods: Mods) {
        self.rt.update(|s, tx| {
            on_key(s, &KeyEvent { key, mods }, tx);
        });
        self.settle();
    }

    fn ctrl(&mut self, c: char) {
        self.key(Key::Command(c), CTRL);
    }

    /// The prefix and then `key`.
    fn prefix(&mut self, key: &str) {
        self.ctrl('b');
        self.key(Key::Text(key.into()), Mods::NONE);
    }

    /// The window point in the middle of a cell of pane `id`.
    fn point(&self, id: PaneId, col: usize, row: usize) -> (f32, f32) {
        let s = &self.rt.state;
        let (cw, ch, _) = s.cell();
        let p = &s.panes[&id];
        (
            p.rect.x + p.inset + (col as f32 + 0.5) * cw,
            p.rect.y + p.inset + (row as f32 + 0.5) * ch,
        )
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.rt.pointer_move(from.0, from.1);
        self.rt.pointer_down(from.0, from.1);
        self.settle();
        self.rt.pointer_move(to.0, to.1);
        self.settle();
        self.rt.pointer_up(to.0, to.1);
        self.settle();
    }

    fn right_click(&mut self, (x, y): (f32, f32)) {
        self.rt.pointer_move(x, y);
        self.rt.secondary_down(x, y);
        self.rt.secondary_up(x, y);
        self.settle();
    }

    fn wheel(&mut self, (x, y): (f32, f32), ticks: f32) {
        self.rt.wheel_event(
            WheelEvent::new(0.0, ticks * 48.0)
                .at(x, y)
                .ticks(Some(ticks)),
        );
        self.settle();
    }

    /// What pane `id` was sent since the last call.
    fn typed(&mut self, id: PaneId) -> String {
        match &mut self.rt.state.panes.get_mut(&id).unwrap().source {
            Source::Fixed { typed, .. } => String::from_utf8(std::mem::take(typed)).unwrap(),
            Source::Shell(_) => unreachable!(),
        }
    }

    fn copied(&self) -> Option<String> {
        self.clipboard.text().map(|t| t.to_string())
    }
}

#[test]
fn dragging_selects_and_ctrl_c_copies() {
    let mut app = App::new("hello world\r\nsecond line");
    let (from, to) = (app.point(0, 6, 0), app.point(0, 5, 1));
    app.drag(from, to);
    app.ctrl('c');
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    assert_eq!(app.copied().unwrap(), format!("world{newline}second"));
    assert_eq!(app.rt.state.selection, None);
    assert_eq!(app.rt.state.toast.as_ref().unwrap().text, "Copied.");
    assert_eq!(app.typed(0), "");
    app.ctrl('c');
    assert_eq!(app.typed(0), "\x03", "without a selection it interrupts");
}

#[test]
fn a_click_selects_nothing_and_typing_ends_a_selection() {
    let mut app = App::new("hello");
    let (a, b) = (app.point(0, 0, 0), app.point(0, 3, 0));
    app.drag(a, a);
    assert_eq!(app.rt.state.selection, None);
    app.drag(a, b);
    assert!(app.rt.state.selection.is_some());
    app.key(Key::Text("x".into()), Mods::NONE);
    assert_eq!(app.rt.state.selection, None);
    assert_eq!(app.typed(0), "x");
}

#[test]
fn wide_characters_copy_without_gaps() {
    let mut app = App::new("|\u{65e5}\u{672c}|");
    let (a, b) = (app.point(0, 0, 0), app.point(0, 5, 0));
    app.drag(a, b);
    app.right_click(a);
    assert_eq!(
        app.copied().unwrap(),
        "|\u{65e5}\u{672c}|",
        "the right button copies"
    );
    assert_eq!(app.typed(0), "");
}

#[test]
fn pasting() {
    let mut app = App::new("");
    app.clipboard.set_text("one line");
    app.ctrl('v');
    assert_eq!(app.typed(0), "one line");
    let at = app.point(0, 3, 3);
    app.right_click(at);
    assert_eq!(app.typed(0), "one line", "the right button pastes");

    app.clipboard.set_text("a\r\nb\nc\x1b[201~\x03");
    app.key(Key::Insert, Mods::SHIFT);
    assert_eq!(app.typed(0), "", "several lines ask first");
    app.key(Key::Enter, Mods::NONE);
    assert_eq!(app.typed(0), "", "the default is no");
    assert!(app.rt.state.confirm.is_none());
    app.ctrl('v');
    app.key(Key::Text("y".into()), Mods::NONE);
    assert_eq!(
        app.typed(0),
        "a\rb\rc[201~",
        "control characters are dropped"
    );
    app.ctrl('v');
    app.rt.click("Yes");
    app.settle();
    assert_eq!(app.typed(0), "a\rb\rc[201~", "the button answers too");

    let mut app = App::new("\x1b[?2004h");
    app.clipboard.set_text("a\nb");
    app.ctrl('v');
    assert_eq!(
        app.typed(0),
        "\x1b[200~a\rb\x1b[201~",
        "a bracketed paste needs no question"
    );
}

#[test]
fn an_image_pastes_as_a_file() {
    let mut app = App::new("");
    let image = rune::ClipboardImage::from_rgba(1, 1, &[255, 0, 0, 255]).unwrap();
    app.clipboard
        .set_content(ClipboardContent::default().with_image(image));
    app.ctrl('v');
    let path = app.typed(0);
    let path = std::path::Path::new(path.trim_matches('"'));
    assert!(std::fs::read(path).unwrap().starts_with(b"\x89PNG"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_wheel_scrolls_three_lines() {
    let lines: String = (0..100).map(|i| format!("{i}\r\n")).collect();
    let mut app = App::new(&lines);
    let at = app.point(0, 3, 3);
    app.wheel(at, 1.0);
    assert_eq!(app.rt.state.panes[&0].offset, 3);
    app.wheel(at, 2.0);
    assert_eq!(app.rt.state.panes[&0].offset, 9);
    app.wheel(at, -1.0);
    assert_eq!(app.rt.state.panes[&0].offset, 6);
    app.key(Key::PageUp, Mods::SHIFT);
    let rows = app.rt.state.panes[&0].size.rows as usize;
    assert_eq!(app.rt.state.panes[&0].offset, 6 + rows);
    app.key(Key::Text("x".into()), Mods::NONE);
    assert_eq!(
        app.rt.state.panes[&0].offset, 0,
        "typing goes back to the bottom"
    );

    let mut app = App::new("\x1b[?1049h");
    app.wheel(at, 1.0);
    app.wheel(at, -2.0);
    assert_eq!(
        app.typed(0),
        "\x1b[A\x1b[B\x1b[B",
        "a full-screen program gets arrows"
    );
}

#[test]
fn zooming_changes_the_grid() {
    let mut app = App::new("");
    let cols = app.rt.state.panes[&0].size.cols;
    app.ctrl('=');
    assert_eq!(app.rt.state.points, 20.0);
    assert!(app.rt.state.panes[&0].size.cols < cols);
    for _ in 0..20 {
        app.ctrl('-');
    }
    assert_eq!(app.rt.state.points, 10.0);
    app.ctrl('0');
    assert_eq!(
        (app.rt.state.points, app.rt.state.panes[&0].size.cols),
        (18.0, cols)
    );
}

#[test]
fn splitting_both_ways() {
    let mut app = App::new("");
    let whole = app.rt.state.panes[&0].size;
    app.prefix("v");
    let s = &app.rt.state;
    assert!(
        s.panes[&1].rect.x > s.panes[&0].rect.x,
        "v splits to the right"
    );
    assert!(s.panes[&0].size.cols < whole.cols / 2 + 1);
    app.prefix("-");
    let s = &app.rt.state;
    assert!(s.panes[&2].rect.y > s.panes[&1].rect.y, "- splits down");
    assert_eq!(s.layout().focus(), 2);

    app.key(Key::Text("x".into()), Mods::NONE);
    assert_eq!(
        (app.typed(0), app.typed(1), app.typed(2)),
        ("".into(), "".into(), "x".into())
    );
    app.prefix("h");
    app.key(Key::Text("y".into()), Mods::NONE);
    assert_eq!(app.typed(0), "y", "the keys follow the focus");
    app.ctrl('b');
    app.ctrl('b');
    assert_eq!(app.typed(0), "\x02", "the prefix twice reaches the shell");

    app.prefix("x");
    assert_eq!(app.rt.state.layout().focus(), 2);
    app.prefix("x");
    assert_eq!(app.rt.state.panes.len(), 1);
    assert_eq!(
        app.rt.state.panes[&1].size, whole,
        "the last pane fills the window"
    );
}

#[test]
fn narrowing_keeps_the_first_lines_on_screen() {
    let mut app = App::new(&format!("first\r\n{}\r\nlast", "x".repeat(70)));
    app.prefix("v");
    let pane = &app.rt.state.panes[&0];
    assert!(pane.size.cols < 70);
    assert_eq!(pane.history, 0);
    assert_eq!(pane.text(0, 4), "first");
    assert_eq!(pane.caret, Some((4, 3)));
}

#[test]
fn the_mouse_focuses_and_moves_dividers() {
    let mut app = App::new("left");
    app.prefix("v");
    let at = app.point(0, 2, 2);
    app.drag(at, at);
    assert_eq!(app.rt.state.layout().focus(), 0);
    let gap = app.rt.state.dividers[0].clone();
    let from = (gap.rect.x + gap.rect.w / 2.0, 300.0);
    app.drag(from, (from.0 + 200.0, 300.0));
    let moved = app.rt.state.dividers[0].rect.x - gap.rect.x;
    assert!((moved - 200.0).abs() <= 1.0, "moved {moved}");
    let s = &app.rt.state;
    assert!(s.panes[&0].size.cols > s.panes[&1].size.cols);
}

/// A keyboard also reports Ctrl and Shift themselves going down and up.
#[test]
fn modifier_keys_do_not_end_the_prefix() {
    let mut app = App::new("");
    app.prefix("v");
    let modifier = |modifier, pressed| Key::Modifier { modifier, pressed };
    app.key(modifier(Modifier::ControlLeft, true), CTRL);
    app.ctrl('b');
    app.key(modifier(Modifier::ControlLeft, false), Mods::NONE);
    assert_eq!(app.rt.state.mode, Mode::Prefix);
    app.key(modifier(Modifier::ShiftLeft, true), Mods::SHIFT);
    app.key(Key::Text("H".into()), Mods::SHIFT);
    let s = &app.rt.state;
    assert!(s.panes[&1].rect.x < s.panes[&0].rect.x, "Shift+H swaps");
    app.prefix("r");
    app.key(modifier(Modifier::ShiftLeft, true), Mods::SHIFT);
    assert_eq!(app.rt.state.mode, Mode::Resize);
}

#[test]
fn resize_mode_and_pane_zoom() {
    let mut app = App::new("");
    app.prefix("v");
    let before = app.rt.state.dividers[0].ratio;
    app.prefix("r");
    app.key(Key::Left, Mods::NONE);
    app.key(Key::Text("h".into()), Mods::NONE);
    assert!((app.rt.state.dividers[0].ratio - (before - 0.1)).abs() < 1e-5);
    app.key(Key::Escape, Mods::NONE);
    assert_eq!(app.rt.state.mode, Mode::Shell);
    assert_eq!(app.typed(1), "", "nothing leaks into the shell");
    app.prefix("z");
    assert_eq!(app.rt.state.panes[&1].rect.w, WINDOW.0);
    app.prefix("z");
    assert!(app.rt.state.panes[&1].rect.w < WINDOW.0);
}

#[test]
fn notes_take_the_keyboard_and_save() {
    let mut app = App::new("shell");
    let cols = app.rt.state.panes[&0].size.cols;
    let keys = Mods {
        shift: true,
        ..CTRL
    };
    app.key(Key::Command('n'), keys);
    assert!(app.rt.state.pad.open);
    assert!(app.rt.state.panes[&0].size.cols < cols);
    for text in ["-", " ", "a"] {
        app.rt.key(KeyEvent {
            key: Key::Text(text.into()),
            mods: Mods::NONE,
        });
    }
    app.rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    app.rt.key(KeyEvent {
        key: Key::Text("b".into()),
        mods: Mods::NONE,
    });
    for _ in 0..20 {
        app.settle();
    }
    let pads = app.rt.state.pad.pads().unwrap();
    assert_eq!(pads.load(&pads.current()).unwrap(), "- a\n- b");
    // The same shortcut closes it from inside the editor, and the terminal has its width back.
    app.rt.key(KeyEvent {
        key: Key::Command('n'),
        mods: keys,
    });
    app.settle();
    assert!(!app.rt.state.pad.open);
    assert_eq!(app.rt.state.panes[&0].size.cols, cols);
}

#[test]
fn links_are_found() {
    let text = "see (https://a.b/c_(d)), https://e.f.\r\n\x1b]8;;https://g.h\x1b\\linked\x1b]8;;\x1b\\ \x1b]8;;file:///x\x1b\\no";
    let app = App::new(text);
    let pane = &app.rt.state.panes[&0];
    let cols = pane.size.cols as usize;
    assert_eq!(pane.link(1), None);
    assert_eq!(pane.link(8).as_deref(), Some("https://a.b/c_(d)"));
    assert_eq!(pane.link(30).as_deref(), Some("https://e.f"));
    assert_eq!(pane.link(cols + 2).as_deref(), Some("https://g.h"));
    assert_eq!(pane.link(cols + 8), None);
}

#[test]
fn programs_get_the_mouse_they_ask_for() {
    let mut app = App::new("\x1b[?1002h\x1b[?1006hx");
    let (from, to) = (app.point(0, 2, 1), app.point(0, 4, 1));
    app.drag(from, to);
    app.wheel(from, 1.0);
    assert!(app.rt.state.selection.is_none());
    assert_eq!(
        app.typed(0),
        "\x1b[<0;3;2M\x1b[<32;5;2M\x1b[<0;5;2m\x1b[<64;3;2M"
    );
}

#[test]
fn dropped_files_are_quoted() {
    let mut app = App::new("");
    app.rt
        .update(|s, tx| s.dropped(0, &["/a/b.txt".into(), "/it's here".into()], tx));
    let quoted = if cfg!(windows) {
        "'/it''s here'"
    } else {
        r"'/it'\''s here'"
    };
    assert_eq!(app.typed(0), format!("/a/b.txt {quoted} "));
}
