# ADHD on Linux

Build from this directory with a Rust 2024 toolchain and a working Rune graphics backend.

```sh
cargo run --locked
```

The window, terminal grid, animations, editor and controls use Rune. Each tab has an independent Alacritty terminal and PTY. On Linux, Bash and Zsh read their normal startup files and then get the Miami Vice prompt and the commands `music`, `play`, `skip`, `prev` and `np`. Use `cargo run --locked -- --plain` to keep your prompt. ADHD writes its own startup wrappers under its data directory and leaves your shell profiles alone. Other shells use their regular prompt.

See the [shortcut table](../README.md) for controls. Ctrl+Shift+T opens a tab. Ctrl+comma opens settings. F8 stops visual effects and beat sync, and F10 mutes synthesized sound. Ctrl+Shift+N opens notes. The notes header lets you switch pads, create one, rename it or move it to trash. Ctrl+E toggles Markdown preview. Ctrl+V pastes text or the path of a saved PNG. Alt+V forwards Ctrl+V to the terminal application.

## Desktop integrations

| Feature | Runtime dependencies and behavior |
| --- | --- |
| Browser and YouTube | Node.js and Chromium on PATH. Set `ADHD_CHROMIUM` for a different Chromium executable. A child process streams frames to Rune through private pipes. The browser and player share a persistent profile. Close the pane to stop the child. |
| Music | `qdbus6` queries the desktop MPRIS session, preferring Spotify. `xdg-open` opens Spotify and Markdown web links. |
| Sound and beat sync | `paplay` and `parec` with PulseAudio or PipeWire's PulseAudio service. Beat sync analyzes the default output monitor locally. Ctrl+Shift+M toggles it. |
| Agent control | Run the built executable with `--mcp` for a stdio MCP server. The tool definitions are shared with the [Windows implementation](../control.h). Each window listens on a Unix socket in a private directory under `$XDG_RUNTIME_DIR`. Child shells get `ADHD_PIPE` and `ADHD_TAB`. Only connect agents you trust to run shell commands, edit notes and operate your browser. |

Settings, Markdown files, deleted notes, clipboard PNGs, shell wrappers and the Chromium profile live under `$XDG_DATA_HOME/adhd` (default `~/.local/share/adhd`). Override the directory with `ADHD_HOME`. Clipboard images persist until removed.

The browser is a streamed Chromium page. Playback depends on Chromium codecs, the website's current player and sign-in restrictions. A site may reject automated browsers. Use Ctrl+Shift+Y for a link and Ctrl+Shift+S for Shorts. Drag the title to move a floating player, use Ctrl+Alt+Up/Down to resize, and toggle Float/Wrap to reserve terminal space. The full-size button expands within the app.

## Checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets --no-deps -- -D warnings
cargo test --locked
cargo build --locked
target/debug/adhd --scene sample --snap /tmp/adhd.png
env -u WAYLAND_DISPLAY XDG_SESSION_TYPE=x11 ADHD_XTEST=1 xvfb-run -a -s "-screen 0 2300x1500x24" python tests/desktop.py
```

The desktop test uses a temporary data directory, real shell sessions and a loopback HTTP fixture. It needs Python 3, Xvfb, xdotool, xclip, ImageMagick, Node.js and Chromium. Only enable ADHD_XTEST on an isolated display. Set `TEST_SHELL=/usr/bin/zsh` to test Zsh instead of Bash. It checks the player pane without signing in or streaming a public video.
