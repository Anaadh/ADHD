# ADHD on Windows, macOS and Linux

This is the ADHD Miami Vice terminal in Rust, on [Rune](https://github.com/anomalyco/rune). It has the look, effects, sounds and tools of the C++ ADHD in the parent folder, and uses the same settings and notes files. The parent [README](../README.md) describes the effects and the settings in detail; this one covers what is new or different.

## Build

You need a current stable Rust. This version was built with 1.100.1.

```sh
cargo run --release
```

On Linux, install the ALSA headers first (`libasound2-dev` on Debian and Ubuntu, `alsa-lib-devel` on Fedora), or build without sound: `cargo build --release --no-default-features`.

| Option | Effect |
| --- | --- |
| `--plain` | Keeps the shell's own prompt |
| `--wsl` | Starts WSL (Windows) |
| `--mcp` | Runs the MCP server for agents on stdio |
| `--music <action>` | Controls the music of a running window |

ADHD starts Windows PowerShell on Windows, and your login shell elsewhere. bash, zsh, fish and PowerShell get ADHD's prompt. Your own startup files run first and are not changed.

## Keys

| Key | Action |
| --- | --- |
| Ctrl + , | Settings |
| Ctrl + Shift + T / W | New tab / close tab (also ⌘T and ⌘W) |
| Ctrl + Tab, Ctrl + Shift + Tab | Next / previous tab |
| Ctrl + B, then V or - | Split the pane to the right / down |
| Ctrl + B, then an arrow or H J K L | Move to another pane; with Shift, swap the panes |
| Ctrl + B, then Z, X or R | Zoom, close or resize the pane |
| F6, F7, F8, F9, F10 | Intensity, scene, effects, cursor demo, sound |
| Ctrl + plus / minus / 0 | Text size |
| Ctrl + Shift + N | Notes |
| Ctrl + Shift + Y / S / B | YouTube, Shorts, agent browser |
| Ctrl + Shift + P, ] and [ | Play or pause, next and previous song |
| Ctrl + Shift + M | Beat sync |
| Ctrl + click | Open a link |
| Shift + drag | Select text in a program that uses the mouse |

Drop files on a pane to type their paths.

## What each system needs

| | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Song and controls | Built in | `playerctl` | Spotify or Music. macOS asks once for permission. |
| Beat sync | Built in | `parec` (PulseAudio or PipeWire) | A loopback device such as BlackHole. macOS asks for microphone access, but the microphone itself is never used. |
| YouTube and agent browser | Chrome, Edge, Brave or Chromium | the same | the same |

A missing helper turns off only its own feature.

## Differences from the C++ version

- Panes can be split.
- YouTube and the agent browser are windows of your Chromium browser and not panes inside ADHD, because Rune cannot embed a web page. The video floats as the system's picture-in-picture. They use a separate profile in ADHD's data folder, so sign-ins stay. While that browser runs, it has a DevTools port open to programs on this computer, so sign in there only to accounts you would let an agent use. `ADHD_BROWSER` names another browser program.
- Programs can use the mouse, ask for the terminal's colours and set the clipboard (not read it).

## Agents

```sh
claude mcp add adhd -- /path/to/adhd --mcp
```

An agent inside an ADHD tab controls its own window. The control channel is a named pipe on Windows and a socket in a private folder elsewhere; both accept only your user. `send_text` types into a shell, so an agent with this server can run commands in any tab.

## Data

| System | Folder |
| --- | --- |
| Windows | `%LOCALAPPDATA%\ADHD` |
| macOS | `~/Library/Application Support/ADHD` |
| Linux | `$XDG_CONFIG_HOME/adhd` or `~/.config/adhd` |

## Efficiency

Only rows whose text changed are shaped again. The effects are drawn on the GPU over the finished page, so they do not redo the text. They run at 60 frames a second, at 30 when another window has the keyboard, and stop when the window is covered. On a computer without a GPU, such as in WSL, the processor draws them: the background then runs at 15 frames a second, and at up to 30 while you type or output arrives. With effects off (F8), ADHD draws only when something changes. `ADHD_STATS=1` prints frame counts and times.

## Test

```sh
cargo test
cargo test -- --ignored   # drives a real browser without a window
```

Debug builds render a scene to a file: `adhd --snap out.png --scene effects --at 2`.
