<p align="center">
  <img src="resources/jot.png" width="96" alt="Jot icon">
</p>

<h1 align="center">Jot</h1>

<p align="center"><b>A voice task inbox for Linux.</b> Say what you need to do, and it becomes a tidy list of tasks.</p>

---

Jot sits in your top bar. Open it and talk, for example *"call the bank tomorrow at 11, and send Ravi the deck"*. When you pause, or click stop, what you said becomes separate tasks, sorted by day. Tick a task to strike it off.

Jot is written in Rust with GTK 3. Speech is transcribed on your computer by [whisper.cpp](https://github.com/ggerganov/whisper.cpp). Its task file uses the same `tasks.json` format as the macOS version of Jot, so you can copy your tasks from one to the other.

## Features

- **Speak or type:** turn speech into tasks, or type in the box and press Return.
- **On-device speech:** Whisper runs on your computer, so your audio stays there unless you choose Groq's hosted Whisper.
- **Smart splitting:** an LLM (Groq, Grok or Claude) splits what you said into tasks and reads dates and times such as "tomorrow at 5pm". With no API key, Jot splits on sentences instead.
- **Push-to-talk:** hold a global shortcut (Ctrl+Alt+Space by default) anywhere, talk, and let go.
- **Day-by-day list:** tasks are grouped under Today, Yesterday, Tomorrow or the date. You can undo, edit, search and use the keyboard.
- **Daily reminder:** a desktop notification lists your pending tasks every day, at 3 PM by default.
- **Updates in one click:** when a new release is out, Jot tells you in its window, its top-bar menu and a notification. Click **Update** and it installs and restarts.
- **No root needed:** everything installs into your home folder.

## Install

### From a release (no build needed)

Download `jot-linux-x86_64-<version>.tar.gz` from the [Releases](../../releases) page, then run:

```bash
tar -xzf jot-linux-x86_64-*.tar.gz
cd jot-linux
./install.sh
```

The release bundle needs:

- Ubuntu 24.04 or newer, or another distro with glibc 2.39 or later
- an x86-64 CPU with AVX2 (roughly 2013 or newer)
- `pw-record` (from PipeWire, installed by default on Ubuntu) or `arecord`

### From source

Install the build dependencies once:

```bash
sudo apt install -y libgtk-3-dev cmake g++
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # only if Rust isn't installed
```

Then clone the repo and install:

```bash
git clone <this-repo-url> jot
cd jot
./install.sh
```

`install.sh` builds Jot in release mode, copies it to `~/.local/bin/jot`, adds an app-grid entry and icon, and starts it. The first build takes a few minutes because whisper.cpp has to compile. The first time Jot runs, it downloads its speech model (about 190 MB).

On GNOME, the top-bar icon needs the **AppIndicator** extension, which Ubuntu turns on by default.

On GNOME with X11, Jot's icon is a legacy tray icon, because the extension opens those on a single click. Its standard indicator icons need a double-click, and their menu opens only after a short wait. On Wayland and other desktops, Jot uses a standard indicator icon. There, depending on the desktop, opening Jot may need a double-click. Set `JOT_TRAY=sni` or `JOT_TRAY=legacy` to choose the kind of icon yourself.

### Updates

Jot checks this repository's latest GitHub release at most once every 2 hours: a minute after it starts, when you open it, and while it runs. That request sends nothing but Jot's version. You can turn it off under Settings › Updates, or check there by hand.

When a newer version is out, a banner appears in the Jot window, **Update to Jot x.y.z…** appears in the top-bar menu, and a notification appears once for each new version. Click **Update** and Jot:

1. downloads `jot-linux-x86_64-<version>.tar.gz` from the release,
2. checks it against the SHA-256 checksum GitHub publishes for that file,
3. makes sure the new `jot` runs on this computer,
4. replaces `~/.local/bin/jot` in one step, and restarts.

If any step fails, the installed copy is left as it was. A copy run from a build folder, rather than from `~/.local/bin`, opens the release page instead.

### Uninstall

```bash
./uninstall.sh            # removes Jot but keeps your tasks and settings
./uninstall.sh --purge    # also deletes tasks, settings and speech models
```

## Usage

| Action | How |
| --- | --- |
| Open Jot | Click the **j** in the top bar; click again to close (opening Jot starts listening; you can turn this off in Settings) |
| Open the menu | Right-click the **j** |
| Start listening | Middle-click the **j** |
| Stop and add | Pause, click stop, press Return, or click outside the window |
| Push-to-talk | Hold **Ctrl+Alt+Space**, speak, release. Tap it for hands-free mode |
| Tick off / edit / delete | Click the tick box / double-click / hover for the buttons, or right-click |
| Keyboard | ↑ ↓ to move, Space to tick off, Return to edit, Delete to remove, Ctrl+F to search, Esc to close |

### Command line

```text
jot               start Jot, or open it if it's already running
jot --background  start without opening the window (used at login)
jot --listen      start or stop hands-free listening
jot --settings    open Settings
jot --quit        quit Jot
jot --version     print the version
```

## How speech becomes tasks

1. **Transcription:** by default, Whisper runs on your computer. In Settings you can choose a model:

   | Model | Label |
   | --- | --- |
   | `base.en-q5_1` | Fast |
   | `small.en-q5_1` | Balanced (default) |
   | `medium.en-q5_0` | Accurate |
   | `large-v3-turbo-q5_0` | Multilingual |

   You can also switch to Groq's hosted Whisper. That option sends your audio to Groq.
2. **Splitting:** Jot uses the provider you pick in Settings (**Groq**, **Grok (xAI)** or **Claude**) once you paste its API key. If that provider fails, Jot tries the next one that has a saved key.
3. **Fallback:** with no API key saved, Jot splits on sentences and on phrases such as "and then" and "also", and it removes filler such as "I need to".

## Files and settings

| What | Where |
| --- | --- |
| Tasks | `~/.local/share/jot/tasks.json` |
| Settings and API keys | `~/.config/jot/settings.json` (mode `0600`) |
| Speech models | `~/.local/share/jot/models/` |
| Open at login | `~/.config/autostart/jot.desktop` |

## Development

```bash
cargo run              # run a debug build
cargo test             # run the unit tests
./package.sh           # build the portable bundle into dist/
```

`package.sh` builds for any x86-64 CPU with AVX2, not only the one you're building on, and strips your local paths out of the binary. Pushing a tag such as `v1.0.1` runs the **Release** workflow, which builds the bundle and attaches it to a GitHub release.

`.cargo/config.toml` sets `WHISPER_DONT_GENERATE_BINDINGS=1`, so `whisper-rs` uses its pre-generated bindings and you don't need libclang.

### Project layout

```text
src/
├── main.rs         command-line entry point; single-instance GTK application
├── app.rs          app state and behaviour
├── ui.rs           the drop-down window, Settings page and push-to-talk bar
├── style.css       GTK styles
├── tray.rs         top-bar icon (StatusNotifierItem) and its glyph
├── legacy_tray.rs  one-click top-bar icon for GNOME on X11 (XEmbed)
├── hotkey.rs       global push-to-talk shortcut (X11)
├── audio.rs        microphone capture through pw-record / arecord
├── transcribe.rs   speech to text: local whisper.cpp or Groq
├── parser.rs       turns a transcript into tasks (LLM providers, then a simple fallback)
├── store.rs        tasks.json load and save
├── settings.rs     settings.json
├── reminders.rs    daily reminder notification
├── update.rs       update checks and in-place install from GitHub releases
└── paths.rs        XDG paths
resources/jot.png   app icon
install.sh          build (if needed) and install for the current user
uninstall.sh        remove Jot
package.sh          build the shareable tarball
```

## Troubleshooting

- **No icon in the top bar:** run `gnome-extensions enable ubuntu-appindicators@ubuntu.com`. You can always open Jot from the app grid.
- **Shortcut doesn't work:** another app or GNOME may already use it. Choose a different one in Settings › Push-to-talk shortcut.
- **Wayland:** apps can't grab global keys on Wayland. In GNOME Settings › Keyboard › Custom Shortcuts, add a shortcut that runs `jot --listen`. It turns hands-free listening on and off. Hold-to-talk only works on X11.
- **Mic does nothing:** check the input device in Settings › Sound. Jot records with `pw-record`, or with `arecord` if PipeWire isn't installed.
- **Logs:** run `jot` from a terminal to see what it's doing.

## License

[MIT](LICENSE)
