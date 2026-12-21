# ADHD

On Linux, [build the Rune port](adhd-rune/README.md). It uses your local shell and the shortcuts below. The Windows build instructions and PowerShell examples apply to the C++ version.

ADHD Miami Vice is a Windows x64 terminal prototype. It renders with VSync at the refresh rate of the window's display, for example 144 FPS on a 144 Hz monitor. Run ADHD.exe with ghostty-vt.dll and the fonts directory beside it. It starts Windows PowerShell in the current directory with `TERM=xterm-256color` and `COLORTERM=truecolor` for the session. Change to your project folder and type `claude` or `codex`. Use `ADHD.exe --wsl` for WSL.

| Key | Action |
| --- | --- |
| Ctrl + comma or footer Settings | Open or close the effect settings panel |
| Ctrl + Shift + T or + in the tab strip | Open a new tab |
| Ctrl + Shift + W, tab × or middle-click | Close a tab. Closing the last tab exits. |
| Ctrl + Tab / Ctrl + Shift + Tab | Next / previous tab |
| F6 | Cycle reactive intensity between Soft, Vivid (default) and Max |
| F7 | Cycle Orbit, Rain and Signal |
| F8 | Toggle effects and continuous rendering |
| F9 | Toggle a cursor motion demo over the live shell |
| F10 | Mute or enable sound independently of F8 |
| Ctrl + plus / minus / 0 | Zoom in / out / reset |
| Mouse wheel or Shift + Page Up / Down | Scroll history |
| Drag then Ctrl + Shift + C | Copy visible text |
| Ctrl + V or Shift + Insert | Paste text |
| Alt + V | Forward image paste to Claude Code on Windows or WSL. Claude handles the clipboard and shows an attachment chip. |
| Right-click | Copy selection or paste |
| Ctrl + C | Copy the selection; with nothing selected, interrupt as usual |
| Ctrl + V with an image | Save it as a PNG and paste its path. Claude Code and Codex attach it. |
| Ctrl + Shift + Y or footer YouTube | Open or close the corner YouTube player |
| Ctrl + Shift + S | Open or close the YouTube Shorts feed |
| Ctrl + Shift + B | Open or close the agent browser pane |
| Ctrl + Shift + N | Open or close the notes pad |
| Ctrl + Shift + P | Play or pause music |
| Ctrl + Shift + ] / [ | Next / previous song |
| Ctrl + Shift + M | Turn beat sync on or off |

ADHD gives its PowerShell session a two-line prompt with the folder, Git branch when detected, time and last command status. Launch with `--plain` to keep the normal PowerShell prompt. This leaves PowerShell profile files unchanged.

## Settings panel

The panel has separate controls for screen shake (0–200 %, with an On/Off switch), particle amount (0–200 %), motion blur (0–200 %), SFX volume (0–100 %) and glow (0–200 %). Drag a slider or use Up/Down to select a row and Left/Right to change it by 5. Enter or Preview plays a test impact. Esc closes the panel. Changes save at once. The F6, F7, F8 and F10 choices are also saved. While the panel is open, arrow keys, Enter and Esc go to the panel. Other typing still goes to the shell.

Enter shakes the text area for 155 ms and a large clear shakes it for 220 ms. F6 adjusts shake strength and particle density. F8 disables visual effects. Short synthesized sounds accompany typing, deletion, Enter, paste and clears. F10 toggles audio without changing Windows volume. Playback is optional if no audio device is available.

Typing sends small sparks along curved, falling or wave-shaped paths depending on the scene. Enter sends two light trails along the baseline. Paste uses a shorter pulse. Letters settle with overshoot and directional blur. Single deletions lift and rotate over 120 ms with a faint motion trail and four to eight sparks according to F6 intensity. A bulk clear lifts letters in small groups over 110 ms with a few dim sparks, leaving the new prompt unobstructed. These animations follow visible cell changes, including streamed output. The renderer uses a circular GPU cache of 224 glyphs. Large redraws show excess changes immediately. Manual history scrolling and layout changes skip text transitions.

The footer buttons also work by mouse. JetBrains Mono NL Nerd Font Mono is loaded privately from the bundled Nerd Fonts v3.5.1 files. See fonts/OFL.txt and fonts/README.md.

F9 moves the displayed cursor only. Keyboard input still goes to the shell. Leave the demo before typing. The footer shows the render loop rate and average frame interval while animating. A frame-latency waitable swap chain paces one frame per display refresh. Minimized windows pause rendering. F8 saves GPU power while reading.

Glow scales every light in the window: a neon blur behind the terminal text in each glyph's own color, edge flashes on Enter and clears, a soft underglow on the input line, the cursor bloom, sparks and the active tab. Set it to 0 % to turn all glow off.

## YouTube player

Ctrl + Shift + Y or the footer YouTube button opens a small player in the lower-right corner. If the clipboard holds a YouTube link, the video starts at once. Otherwise the player asks for a link. Video, Shorts, live and playlist links work, and so does a `t=` start time. The player uses the Microsoft Edge WebView2 Runtime, which Windows 11 includes. Click the terminal to give the keyboard back to the shell. Ctrl + Shift + Y closes the player even while it has the keyboard. The full-screen button fills the window. The player hides while the settings panel is open. Links that open a new window go to your default browser.

Shorts show the video only, without the YouTube page: click the video to pause, turn the wheel for the next or previous Short, press M to mute. In the player box, "or watch Shorts" (or Ctrl + Shift + S) opens a tall Shorts feed on the right. When a Short ends, the feed moves to the next one by itself. A `youtube.com/shorts/` link in the clipboard starts the feed at that Short.

The video floats like picture-in-picture on a phone. Drag the dotted strip above it to move it; let go and it snaps into the nearest corner. Drag any edge or corner of the frame, like a window, to make it bigger or smaller; the edge lights up when you can. The diagonal grip at the strip's inner end, the mouse wheel over the strip, and Ctrl + Alt + Up / Down do the same. The × closes it. Corner and size are saved, separately for videos and Shorts. Agents can set them with the `youtube` tool's `corner` and `size`.

The lines button in the strip switches how text and video share the window. Float (the default) keeps the full width, so text under the video is normal and only the lines behind it are covered. Wrap reflows the text beside the video, keeping clear of its whole column. A terminal has one line width for every row, so text cannot be narrow beside the video and full width below it at the same time.

The terminal text reflows beside any open pane, so nothing hides under it. The right side holds one pane at a time: the player, the browser or the notes pad.

## Notes pad

Ctrl + Shift + N, or the Notes button in the footer, opens a markdown scratch pad on the right. Keep as many pads as you like: the list at the top switches between them, + makes a new one, the pencil renames the open one and the bin deletes it. Each pad is a file in `%LOCALAPPDATA%\ADHD\notes`; it saves by itself and is there next time. Deleted pads move to `notes\trash`, so nothing is lost by accident. Ctrl + E switches between Edit (markdown source with highlighting) and View (rendered page).

- Enter continues a bullet, numbered or task list. Enter on an empty item ends the list.
- Tab and Shift + Tab indent and outdent list lines.
- Ctrl + B and Ctrl + I make bold and italic. Ctrl + L turns a line into a task or ticks it.
- In View, click a task box to tick it. Links open in your browser.

Headings, nested lists, tasks, quotes, code, tables, links and rules all render.

## Agent browser

Ctrl + Shift + B, or an agent's `browser_open` call, opens a browser pane on the right. The strip above it shows AGENT, the page title and the address, and pulses while a page loads. You can watch the agent work live and click or type in the page yourself. Agent actions do not take the keyboard from the terminal. The browser keeps its own profile in `%LOCALAPPDATA%\ADHD\Browser`, so sign-ins stay for next time.

## Music and beat sync

The mini player at the right of the tab strip shows the song that Spotify, or any app in the Windows media controls, is playing. Click previous, play/pause or next. It needs no Spotify login. When nothing plays, its Spotify button opens the app.

Beat sync listens to the sound your PC plays and finds the beats locally. On each beat the effects pulse: side light, ambient glow, a small nudge of the text and the beat dot in the player. Loud passages raise the glow. The shake and glow settings scale it. The note button in the mini player, Ctrl + Shift + M or `music sync_off` turns it off. F8 turns it off with the other effects.

Shell commands in ADHD's PowerShell:

| Command | Action |
| --- | --- |
| `play` | Play or pause |
| `skip` / `prev` | Next / previous song |
| `np` | Show the song, time and beat sync state |
| `music <action>` | `status`, `toggle`, `play`, `pause`, `next`, `previous`, `sync_on`, `sync_off` |

## Agent control (MCP)

`ADHD.exe --mcp` is a small MCP server on stdio. It lets an AI agent drive the tabs of a running ADHD window. Every shell that ADHD starts gets `ADHD_PIPE` (the window's control pipe) and `ADHD_TAB` (its own tab id). An agent started inside a tab therefore controls its own window. Outside ADHD, the server uses the first ADHD window it finds.

| Tool | What it does |
| --- | --- |
| `list_tabs` | Lists tabs with id, title, active, unread and `self` (the agent's own tab) |
| `new_tab` | Opens a tab with an optional title, starting folder and command to run |
| `close_tab` | Closes a tab. Closing the agent's own tab needs `force`. |
| `select_tab` | Switches the window to a tab |
| `rename_tab` | Changes a tab's label |
| `send_text` | Types text into a tab. Newlines become Enter. |
| `read_tab` | Returns the visible text of a tab, optionally only the last N lines |
| `youtube` | Opens the corner player with a YouTube link, asks for a link when none is given, or closes the player with `close` |
| `browser_open`, `browser_navigate`, `browser_back` | Open the browser pane and load pages |
| `browser_read` | Page text and a list of links, buttons and fields |
| `browser_click`, `browser_type`, `browser_press` | Act on the page like a user |
| `browser_eval`, `browser_screenshot`, `browser_close` | Run JavaScript, take a picture, close the pane |
| `notes_pads` | List, create, rename, delete or switch scratch pads |
| `notes_show`, `notes_read`, `notes_write` | Show the notes pane, read a pad, replace or append text (the open pad, or `pad`) |
| `music` | Read the song, play, pause, skip, or turn beat sync on or off |
| `notify` | Shows a banner in the window for 1 to 30 seconds |

Register it with Claude Code:

```powershell
claude mcp add adhd -- "C:\path\to\ADHD.exe" --mcp
```

For Codex, add this to `~/.codex/config.toml`:

```toml
[mcp_servers.adhd]
command = "C:\\path\\to\\ADHD.exe"
args = ["--mcp"]
```

The pipe `\\.\pipe\ADHD-<pid>` refuses remote clients and accepts only the user who started ADHD. `send_text` types into a shell, so an agent with this server can run commands in any tab.

## Build and test

Use Visual Studio 2022 with Desktop development with C++, the Windows SDK and CMake. CMake downloads the pinned libghostty-vt 1.1.0 Windows archive on first configure.

```powershell
cmake -S . -B build -G "Visual Studio 17 2022" -A x64
cmake --build build --config Release
.\build\Release\ADHD.exe
```

Run from a writable scratch directory. Both tests write smoke.txt and smoke.bmp there and close after five seconds.

- `ADHD.exe --benchmark` opens a temporary window, cycles effects, types OX, erases X, submits OK MIAMI! to Read-Host and streams a sentence in chunks. It checks scrollback, glyph animations, shake, particle effects, muted sound playback when available and a full PowerShell clear. It captures typing.bmp, delete.bmp, enter.bmp, stream.bmp and clear.bmp. Use `--test-fx` for the same test with the window hidden.
- `ADHD.exe --test-codex` starts the interactive Codex CLI without input and checks for a startup screen or update menu after five seconds.
- `ADHD.exe --test-tabs` opens a hidden window with two tabs, switches back to the first, closes it and checks that each tab kept its own output.
- `ADHD.exe --smoke` runs a hidden PowerShell session, resizes it, checks a marker and runs the installed claude.exe and codex.exe version commands. Inspect smoke.txt for version output. The exit code checks the marker only.

## Prototype scope

Up to 12 tabs per window, each with its own shell. Background tabs keep reading output and show a dot when they print. ConPTY and libghostty-vt handle the terminal. DirectWrite and Direct2D on D3D11 cache the text layer and composite the moving effects. Motion blur uses cursor trails and short scroll samples. Settings save to %LOCALAPPDATA%\ADHD\settings.ini. Test modes use settings-test.ini in the current directory and start from defaults. Advanced keyboard protocols, mouse reporting to full-screen apps, complex text shaping, cross-viewport selection and device loss recovery are incomplete. F6–F9 are reserved by the terminal.










