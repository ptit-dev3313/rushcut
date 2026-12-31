# RushCut — Pure Rust Screen Recorder, Cap-Style Video Studio & YouTube Uploader

A super-optimized, native desktop application built 100% in Rust (`egui` + `wgpu`, zero WebView) for recording your screen or individual app windows, capturing computer audio + microphone, editing all your rushes with Cap-style smooth zooms and voiceovers, and exporting/uploading straight to YouTube.

## Architecture (Scalable Cargo Workspace)

- **`crates/rushcut-core`** — Pure Rust NLE domain model: projects, multi-track timeline (video rushes, system audio, mic, voiceover, music), razor cut & ripple delete, Cap-style smooth zoom engine (`ZoomSegment`, easing curves, click-based Auto-Zoom), canvas beautifier, YouTube presets.
- **`crates/rushcut-capture`** — Native Windows capture engine:
  - Monitor & single-app window enumeration (`EnumDisplayMonitors`, `EnumWindows`, DWM cloak filtering).
  - Zero-reallocation screen & window frame capture (`BitBlt` / `PrintWindow PW_RENDERFULLCONTENT`) + cursor/click telemetry for Auto-Zoom.
  - Dual-stream WASAPI audio recording via `cpal` (System Audio Loopback + Microphone) with live RMS level meters.
- **`crates/rushcut-render`** — High-speed parallel compositor & export pipeline:
  - `rayon`-parallelized Cap-style frame compositor (gradient/solid canvas, padding, rounded corners, drop shadow, bilinear zoom/pan, cursor spotlight & click ripples).
  - 48 kHz stereo multi-track audio mixer with fade ramps, soft limiter, and **automatic audio ducking** when voiceover speaks.
  - Streaming FFmpeg export pipeline with automatic GPU encoder detection (`h264_nvenc`, `h264_amf`, `h264_qsv`, or `libx264`).
- **`crates/rushcut-youtube`** — Google OAuth 2.0 PKCE loopback auth + YouTube Data API v3 chunked resumable uploader.
- **`crates/rushcut-app`** — Native `egui` + `wgpu` Studio UI (Recorder, Multi-Track Editor, Live Voiceover, Export & YouTube).

## Quick Start (Windows)

1. **Install FFmpeg** (required for MP4 recording & export — RushCut auto-detects it from PATH or WinGet):
   ```powershell
   winget install Gyan.FFmpeg
   ```
2. **Build & Run (Release mode for maximum performance):**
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
