# RushCut — 100% Rust Screen Recorder, Cap-Style Video Studio & YouTube Uploader

A super-optimized, self-contained native desktop application built **100% in Rust** (`egui` + `wgpu`, zero WebView, **zero external FFmpeg required**) for recording your screen or individual app windows, capturing computer audio + microphone, editing all your rushes with Cap-style smooth zooms and voiceovers, and exporting/uploading straight to YouTube.

## Architecture (Scalable 6-Crate Cargo Workspace)

- **`crates/rushcut-core`** — Pure Rust NLE domain model: projects, multi-track timeline (video rushes, system audio, mic, voiceover, music), razor cut & ripple delete, Cap-style smooth zoom engine (`ZoomSegment`, easing curves, click-based Auto-Zoom), canvas beautifier, YouTube presets.
- **`crates/rushcut-codec`** — **100% embedded Rust media codec & container engine (zero FFmpeg!)**:
  - **H.264 encode & decode**: `openh264` (statically compiled with `UsageType::ScreenContentRealTime`).
  - **AAC-LC audio encoding**: `fdk-aac-rs` (pure Rust port of Fraunhofer FDK AAC).
  - **Fast-start MP4 muxing**: `muxide` (`moov` before `mdat` for instant YouTube & web playback).
  - **MP4 demuxing & universal audio decoding**: `mp4` + `symphonia` (WAV, MP3, AAC, M4A, MP4, FLAC, OGG).
- **`crates/rushcut-capture`** — Native Windows capture engine:
  - Monitor & single-app window enumeration (`EnumDisplayMonitors`, `EnumWindows`, DWM cloak filtering).
  - Zero-reallocation screen & window frame capture (`BitBlt` / `PrintWindow PW_RENDERFULLCONTENT`) + cursor/click telemetry for Auto-Zoom.
  - Dual-stream WASAPI audio recording via `cpal` (System Audio Loopback + Microphone) with live RMS level meters.
- **`crates/rushcut-render`** — High-speed `rayon`-parallelized Cap-style frame compositor, 48 kHz stereo multi-track audio mixer with automatic voiceover ducking, and pure-Rust YouTube MP4 export pipeline.
- **`crates/rushcut-youtube`** — Google OAuth 2.0 PKCE loopback auth + YouTube Data API v3 chunked resumable uploader.
- **`crates/rushcut-app`** — Native `egui` + `wgpu` Studio UI (Recorder, Multi-Track Editor, Live Voiceover, Export & YouTube).

## Quick Start (Zero External Dependencies!)

Just build and run with Cargo — no FFmpeg installation needed:

```powershell
cargo run --release -p rushcut-app
```

## Editor Shortcuts

- `Space` — Play / Pause (with live mixed audio)
- `S` — Razor-split video & audio at playhead
- `Z` — Add a Cap-style smooth Zoom segment at playhead (click anywhere on the video preview while selected to aim the zoom!)
- `Delete` — Ripple-delete selected clip or zoom

## YouTube Direct Upload Setup

1. In [Google Cloud Console](https://console.cloud.google.com/), enable **YouTube Data API v3**.
2. Create an **OAuth 2.0 Client ID** of type **Desktop app**.
3. Open the **Export & YouTube** tab in RushCut, paste your Client ID and Client Secret, and click **Connect in Browser**.
