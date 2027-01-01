# RushCut — Screen Recorder, Cap-Style Video Studio & YouTube Uploader in Rust

A super-optimized, self-contained native desktop application written in **Rust** (`egui` + `wgpu`, no WebView, **no FFmpeg to install**) for recording your screen or individual app windows, capturing computer audio + microphone, editing all your rushes with Cap-style smooth zooms and voiceovers, and exporting/uploading straight to YouTube.

## Install

Download `RushCut-win-Setup.exe` from the [latest release](https://github.com/ptit-dev3313/rushcut/releases/latest) and run it. RushCut is then in the Start menu, and in Windows Settings to uninstall it. No administrator rights are needed.

The installer is not signed, so Windows may show a "Windows protected your PC" screen: choose **More info**, then **Run anyway**.

New versions are downloaded in the background and installed when RushCut closes. This can be turned off under Options, where RushCut also says whether it is the latest version, and **Check for updates** and **Restart to update** do it right away. Projects and settings are kept apart from the app and survive updates.

## Projects

Each project is a folder, created wherever you choose:

```
My project/
  My project.rushcut   the edit (JSON)
  Media/               recordings and voiceovers
  Exports/             rendered videos
```

- Files inside the folder are stored with relative paths, so the whole folder can be moved or backed up. Imported files are used where they are, not copied.
- Changes are saved automatically (can be turned off in the project menu). Older `.rushcut.json` projects still open.
- `rushcut-app <file.rushcut>` opens a project directly.

The Record tab shrinks the window to a narrow panel. While recording, only a small bar with the time, the sound levels and Stop stays on screen; it does not appear in the video.

Every shortcut can be changed under Options (`Ctrl+,`). `Ctrl+Shift+F9` starts and stops a recording from any program, even with RushCut minimized.

Run the tests with `cargo test --workspace`. Set `RUSHCUT_SCREENSHOTS=<folder>` to also get PNGs of every screen.

## Architecture (Scalable 6-Crate Cargo Workspace)

- **`crates/rushcut-core`** — Pure Rust NLE domain model: projects, multi-track timeline (video rushes, system audio, mic, voiceover, music), razor cut & ripple delete, Cap-style smooth zoom engine (`ZoomSegment`, easing curves, click-based Auto-Zoom), canvas beautifier, YouTube presets.
- **`crates/rushcut-codec`** — **embedded media codec and container engine (no FFmpeg)**:
  - **H.264 encode & decode**: Cisco's `openh264` (C++), built into the exe (`UsageType::ScreenContentRealTime` for exports). Along with the AAC encoder and the cryptography behind HTTPS (`ring`, `aws-lc`), it is the only part that isn't Rust.
  - **AAC-LC audio encoding**: `fdk-aac` (Fraunhofer's encoder, C++).
  - **MP4 writing**: `mp4`. Recordings go straight to disk; exports can start playing before they are fully downloaded.
  - **MP4 reading & universal audio decoding**: `mp4` + `symphonia` (WAV, MP3, AAC, M4A, MP4, FLAC, OGG).
- **`crates/rushcut-capture`** — Native Windows capture engine:
  - Monitor & single-app window enumeration (`EnumDisplayMonitors`, `EnumWindows`, DWM cloak filtering).
  - Zero-reallocation screen & window frame capture (`BitBlt` / `PrintWindow PW_RENDERFULLCONTENT`) + cursor/click telemetry for Auto-Zoom.
  - Dual-stream WASAPI audio recording via `cpal` (System Audio Loopback + Microphone) with live RMS level meters.
- **`crates/rushcut-render`** — High-speed `rayon`-parallelized Cap-style frame compositor, 48 kHz stereo multi-track audio mixer with automatic voiceover ducking, and YouTube MP4 export pipeline.
- **`crates/rushcut-youtube`** — Google OAuth 2.0 PKCE loopback auth + YouTube Data API v3 chunked resumable uploader.
- **`crates/rushcut-app`** — Native `egui` + `wgpu` Studio UI (Recorder, Multi-Track Editor, Live Voiceover, Export & YouTube).

## Quick Start (Zero External Dependencies!)

Just build and run with Cargo — no FFmpeg installation needed:

```powershell
cargo run --release -p rushcut-app
```

## Releasing

```powershell
.\scripts\release.ps1          # 0.2.0 -> 0.2.1; or: minor, major, 1.0.0
```

It sets the version, commits, tags and pushes. GitHub Actions then runs the tests, builds the installer and publishes the release that installed copies update from. Commit subjects since the previous version become the release notes.

`.\scripts\package.ps1` builds the same installer locally. It needs PowerShell 7.4, the .NET SDK and `cargo install cargo-about --features cli`.

If RushCut closes unexpectedly, the reason is in `rushcut.log`, in `%APPDATA%\RushCut\RushCut\config`.

## Editor Shortcuts

These are the defaults; change them under Options.

- `Space` — Play / Pause (with live mixed audio)
- `S` — Razor-split video & audio at playhead
- `Z` — Add a smooth zoom at the playhead (while it is selected, drag the frame on the preview to choose what it shows; drag a corner to zoom more or less)
- `Delete` or `Backspace` — Ripple-delete the selected clip (with its group) or zoom
- `Ctrl+click` — Select several clips (fixed)
- `Ctrl+G`, `Ctrl+Shift+G` — Group, ungroup. A recording and its sound start out grouped
- `Ctrl+Z`, `Ctrl+Shift+Z` or `Ctrl+Y` — Undo, redo
- `Left`, `Right`, `Home`, `End` — Move the playhead
- `Ctrl+scroll` — Scale the timeline (fixed)

## YouTube Direct Upload Setup

1. In [Google Cloud Console](https://console.cloud.google.com/), enable **YouTube Data API v3**.
2. Create an **OAuth 2.0 Client ID** of type **Desktop app**.
3. Open the **Export & YouTube** tab in RushCut, paste your Client ID and Client Secret, and click **Connect in Browser**.

## License

MIT, see [LICENSE](LICENSE). The libraries RushCut uses have their own licenses, listed in `THIRD-PARTY-NOTICES.txt` beside the installed app. H.264 and AAC may be covered by patents in some countries; no patent license comes with RushCut.
