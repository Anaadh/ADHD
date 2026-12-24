//! Rune key events to the bytes an xterm-256color terminal sends.

use alacritty_terminal::term::TermMode;
use rune::{Key, KeyEvent, Mods};

/// The xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl.
fn modifier(e: &KeyEvent) -> u8 {
    1 + e.mods.shift as u8 + 2 * e.mods.alt as u8 + 4 * e.mods.ctrl as u8
}

/// `CSI 1;m X` with modifiers, else `CSI X` (or `SS3 X` in application cursor mode).
fn cursor_key(e: &KeyEvent, letter: char, mode: TermMode) -> Vec<u8> {
    let m = modifier(e);
    if m > 1 {
        format!("\x1b[1;{m}{letter}").into_bytes()
    } else if mode.contains(TermMode::APP_CURSOR) {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

/// `CSI n ~` keys (Insert, Delete, PageUp, PageDown, F5..F12).
fn tilde_key(e: &KeyEvent, n: u8) -> Vec<u8> {
    let m = modifier(e);
    if m > 1 {
        format!("\x1b[{n};{m}~").into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

/// Ctrl plus a printable key as a C0 control byte, as terminals send it.
fn control(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}

/// A mouse report, for programs that ask for the mouse: `button` as xterm numbers it, at a cell.
pub fn mouse(
    button: u8,
    (col, row): (usize, usize),
    down: bool,
    mods: Mods,
    mode: TermMode,
) -> Vec<u8> {
    let held = button + 4 * mods.shift as u8 + 8 * mods.alt as u8 + 16 * mods.ctrl as u8;
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if down { 'M' } else { 'm' };
        return format!("\x1b[<{held};{};{}{end}", col + 1, row + 1).into_bytes();
    }
    // The old form has one byte for each number, and no cells past 223.
    if col > 222 || row > 222 {
        return Vec::new();
    }
    let held = if down { held } else { held | 3 };
    vec![0x1b, b'[', b'M', 32 + held, 33 + col as u8, 33 + row as u8]
}

/// The bytes for `e`, or `None` when the key means nothing to a shell.
pub fn encode(e: &KeyEvent, mode: TermMode) -> Option<Vec<u8>> {
    let alt = |mut b: Vec<u8>| {
        if e.mods.alt {
            b.insert(0, 0x1b);
        }
        b
    };
    let bytes = match &e.key {
        // Ctrl+letter arrives as Command off macOS; on macOS Command is ⌘ and stays with the app.
        Key::Command(c) if e.mods.ctrl => alt(vec![control(*c)?]),
        Key::Command(_) => return None,
        Key::Text(t) if e.mods.ctrl => {
            let c = t.chars().next()?;
            alt(vec![control(c)?])
        }
        Key::Text(t) => alt(t.as_bytes().to_vec()),
        // main.cpp: Shift+Enter is Meta+Enter, a new line in Claude Code; Ctrl+Backspace deletes a word.
        Key::Enter if e.mods.shift => b"\x1b\r".to_vec(),
        Key::Enter => alt(b"\r".to_vec()),
        Key::Backspace => alt(if e.mods.ctrl { vec![0x17] } else { vec![0x7f] }),
        Key::Tab if e.mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => alt(b"\t".to_vec()),
        Key::Escape => b"\x1b".to_vec(),
        Key::Up => cursor_key(e, 'A', mode),
        Key::Down => cursor_key(e, 'B', mode),
        Key::Right => cursor_key(e, 'C', mode),
        Key::Left => cursor_key(e, 'D', mode),
        Key::Home => cursor_key(e, 'H', mode),
        Key::End => cursor_key(e, 'F', mode),
        Key::Insert => tilde_key(e, 2),
        Key::Delete => tilde_key(e, 3),
        Key::PageUp => tilde_key(e, 5),
        Key::PageDown => tilde_key(e, 6),
        Key::Function(n) => match n {
            1..=4 => {
                let letter = (b'P' + n - 1) as char;
                let m = modifier(e);
                if m > 1 {
                    format!("\x1b[1;{m}{letter}").into_bytes()
                } else {
                    format!("\x1bO{letter}").into_bytes()
                }
            }
            5 => tilde_key(e, 15),
            6..=10 => tilde_key(e, 11 + n),
            11 | 12 => tilde_key(e, 12 + n),
            _ => return None,
        },
        _ => return None,
    };
    Some(bytes)
}
