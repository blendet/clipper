# Clipper

A lightweight game clipper for Windows. It runs quietly in the tray, keeps the last
few minutes of your screen in memory, and saves a clip when you press a hotkey. Clips
are sorted into one folder per game, with separate audio tracks for the game, voice
chat and your microphone.

- **Press a key, get a clip.** No recording to start or stop. A short chime plays when
  you press it.
- **Works with any game**, fullscreen included. Nothing is injected into the game.
- **Light.** Video is captured and encoded on the graphics card, so the CPU barely
  notices (about 1 % on an i5-10400F with an RTX 2060).
- **Library** with your clips grouped by game: play, rename, favourite and trim them.
- **Share to Discord** in two clicks: pick a size (10 MB fits free Discord), and the
  clip is on your clipboard ready to paste.
- **Never deletes your clips.** Old clips only get a reminder.

## Install

1. Download **`Clipper-x.y.z-Setup.exe`** from the
   [latest release](https://github.com/blendet/clipper/releases/latest).
2. Run it. No admin rights are needed, and FFmpeg is included.
3. Windows may show **"Windows protected your PC"**, because the installer isn't
   signed with a paid certificate. Click **More info → Run anyway**.

That's it. A red dot appears in the tray: Clipper is recording. It starts with Windows
from now on. Open the library from the Start Menu (**Clipper**) or by clicking the tray
icon.

### Requirements

- **Windows 11.** Windows 10 is untested.
- **An NVIDIA graphics card** (GTX 10-series or newer) with a recent driver. Clipper
  uses the card's NVENC encoder. AMD and Intel graphics are not supported yet.

### Uninstall

**Settings → Apps → Installed apps → Clipper → Uninstall.** Your clips in
`Videos\Clipper` are kept.

## Using it

| Default hotkey | Saves the last |
|---|---|
| **Alt+F9** | 30 seconds |
| **Alt+F10** | 1 minute |
| **Alt+F11** | 2 minutes |

Change the keys and lengths, or add up to 6, in **Settings**. Settings warns you at
once if another program already uses a key.

- **Clips** go to `Videos\Clipper\<Game>\`. The game is whatever was in the
  foreground when you pressed the hotkey.
- **Trim:** open a clip and click **Trim** (or press T). Drag the handles, or press I
  and O to set the start and end. **Save as copy** keeps the original; **Replace
  original** moves the original to the Recycle Bin.
- **Share:** open a clip and click **Share**. Pick a size and which audio to keep (for
  example, leave out voice chat). The file is copied, so press Ctrl+V in Discord.
- **Tray icon:** red dot = recording, grey ring = off, amber = a problem it is
  retrying. Right-click it to turn recording on or off.
- **Notifications** for saved clips are off by default (the chime is enough). Turn
  them on in Settings. Errors always show.

### Audio tracks

Each clip has up to 4 audio tracks:

1. **Everything:** all audio mixed. Discord and most players play this one.
2. **Game & PC audio:** everything except voice chat.
3. **Voice chat:** Discord (add other apps in Settings).
4. **Microphone.**

Video editors such as Premiere and DaVinci Resolve show them as separate tracks.

## Troubleshooting

- **A hotkey does nothing:** another program owns that key. The NVIDIA App and
  GeForce Experience use **Alt+F10** for Instant Replay; turn Instant Replay off there
  or pick another key in Settings. Discord, Steam and overlays often grab F-keys too.
  On some keyboards the F-keys are media keys unless you hold **Fn** or turn on
  F-Lock.
- **A game records as a black screen:** Settings → Advanced → Capture method →
  **Desktop Duplication**.
- **Logs:** `%LOCALAPPDATA%\Clipper\recorder.log`.
- **Save from a script or Stream Deck:** `clipper-recorder.exe --save 60`.

## How it works

```
Windows Graphics Capture ─GPU─► NVENC H.264 ─pipe─► recorder RAM ring buffer
WASAPI process loopback (game, Discord) + mic ────► recorder RAM ring buffer
hotkey ─► cut from the last keyframe ─► FFmpeg remux (no re-encode) ─► MP4
```

There are two programs:

| Program | When it runs | What it does |
|---|---|---|
| `clipper-recorder.exe` (2.5 MB) | Always, in the tray | Capture, replay buffer, hotkeys, saving |
| `clipper-library.exe` (12 MB) | Only while its window is open | Browse, play, trim, share, settings |

- Frames stay on the GPU from capture to encode.
- Capture uses the same Windows API as OBS and the Snipping Tool, so nothing touches
  the game process. That keeps anti-cheat risk low.
- Video is kept already compressed in RAM. A 2-minute buffer stays under about 400 MB.
- A keyframe is forced every 2 s, so a clip starts at most 2 s before the time you
  asked for.

## Building from source

Requirements: [Rust](https://rustup.rs) (MSVC toolchain), [Node.js](https://nodejs.org)
20+, and FFmpeg 8.0 or newer with NVENC on PATH (for example
`winget install Gyan.FFmpeg`).

```powershell
git clone https://github.com/blendet/clipper
cd clipper
.\scripts\build.ps1        # builds both exes into dist\Clipper
.\scripts\install.ps1      # installs them for your user and starts the recorder
cargo test --workspace     # unit tests
```

To make the installer people download:

```powershell
.\scripts\release.ps1      # -> dist\Clipper-<version>-Setup.exe, with FFmpeg bundled
```

If the build fails with a linker error about long paths, clone to a short folder
such as `C:\src\clipper`.

| Path | Contents |
|---|---|
| `crates/common` | Settings, paths, hotkeys, game names, favourites database, autostart |
| `crates/recorder` | Tray app, capture, audio, replay buffer, saving |
| `library/` | Tauri 2 + Svelte 5 clip library |
| `scripts/` | Build, install and release scripts |

Set `CLIPPER_HOME=<folder>` to run with separate settings, data and clips, for
testing.

## License

Clipper is [MIT licensed](LICENSE). The installer includes
[FFmpeg](https://ffmpeg.org), which is licensed under the GNU GPL; its license is
installed next to it as `FFmpeg-LICENSE.txt`.
