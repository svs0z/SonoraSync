# Changelog

All notable changes to **SonoraSync** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [3.0.0] — 2026-12-06

### Added
- **Phone & Ambient Recording Vocal Rescue (`SEP-012` / `SEP-011`)**: Automatic vocal separation fallback when initial VAD detects zero vocal segments on non-silent audio (such as phone recordings of loudspeaker playback) even with manual source separation unchecked, plus bounded direct ASR recovery (`vad_filter=False`) when needed, while rejecting true digital silence immediately.
- **Modular Release Architecture (`ManifestV2` + Ed25519)**: Split optional `video-tools` (`ffmpeg` + `ffprobe`, ~77 MB ZIP) from the pruned `ai-engine` (~185 MB ZIP), with Ed25519 manifest signature verification, topological dependency resolution, Windows disk-space checks (`GetDiskFreeSpaceExW`), isolated `%LOCALAPPDATA%\SonoraSync\models` cache, automatic cleanup of downloaded ZIPs, and an in-app **Components & Storage** manager.
- **Unified Single Color Wheel**: Replaced three redundant color picker mechanisms with one unified HSV Hue-Ring + Saturation/Value Square modal (`#color-wheel-modal` / `#cw-canvas`) supporting Hex, H/S/V, and R/G/B inputs across Highlight, Text, Glow, and Custom Theme accents, backed by offscreen ring caching and `requestAnimationFrame` coalescing.
- **Native Rust Core & FFI (`sonorasync-rs` + `sonorasync_native.dll`)**: Native Whisper CPU DTW alignment, 6-stream parallel WinHTTP downloader, 4-thread ZIP extractor, streaming SHA-256 verification, DSP vocal energy sync, `.ass` builder, and photorealistic CD jewel-case renderer.
- **Graphite 3.0 Visual System (Dark & Light Modes)**: Semantic CSS surface tokens across Studio and the native desktop launcher with full Dark and Light Mode contrast parity, persistent user preferences, and sequential card steps (`1`–`6` + `★`) paired with the `1`–`5` quick-jump navigation bar.
- **Pro Video Studio & Timeline Upgrades**: 1x–12x interactive timeline zoom/pan, amber low-confidence word markers, `Shift`-checkbox multi-line batch shifts, clickable word-timing Line Inspector, 11 kinetic animations, independent `glow_color`, centered `● ● ●` countdowns, 21 creator fonts (including `Brat`), and 6 export aspect ratios (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`).
- **Pure-NumPy Silero ONNX Fast-Path**: Direct ONNX Runtime inference using a pre-allocated `(1, 576)` float32 context+window buffer with full state sync-back and strict numerical parity (`<= 1e-6`).

### Changed
- **40% Smaller AI Engine Bundle**: Pruned redundant dependencies (PyAV, `sphn`, `hf_xet`, Tcl/Tk, duplicate binaries, and unused Silero weights) from the packaged engine distribution.
- **Sequential Studio Workflow**: Fixed duplicated step `5` badges by assigning sequential steps `1` Song, `2` Lyrics, `3` Synchronization, `4` Timing editor, `5` Video Studio · TikTok & MP4, `★` Recent projects, and `6` Completed Library.
- **Result Cache Revision (`r13-v300-phone-rescue`)**: Invalidates prior empty-transcript cache entries so rescued tracks are re-evaluated cleanly, and propagates cached vocal/instrumental stems to the Studio Waveform Player even when `keep_stems` is unchecked.
- **Hot-Loop Rust Optimizations**: Optimized `cd_art.rs` pixel compositing loops without altering rendered output.

---

## [2.1.0] — Previous Desktop Release

### Added
- Native Windows desktop shell (`SonoraSync.exe`) powered by Rust + Tauri v2.
- On-demand AI Engine download and offline ZIP import support.
- Standalone `.lrc` / `.srt` / `.ass` validation CLI (`tools/validate_subtitles.py`).
- Word-by-word `.srt`, Enhanced `.lrc` (`<mm:ss.xx>`), `.ass` (`\kf` sweep), and initial MP4 karaoke export.
