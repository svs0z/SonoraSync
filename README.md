# SonoraSync

🌐 **English** | [Español](README.es.md) | [User Guide (EN)](USER_GUIDE.md) | [Guía de uso (ES)](GUIA_DE_USO.md)

<p align="center">
  <a href="https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/SonoraSync_Setup_3.0.0-win64.exe">
    <img src="https://img.shields.io/badge/Download_for_Windows-5.0_MB_Setup-18C995?style=for-the-badge" alt="Download SonoraSync for Windows">
  </a>
</p>

<p align="center">
  <img src="assets/studio_preview.png" alt="SonoraSync Studio" width="900">
</p>

> [!WARNING]
> **Want the ready-to-run Windows installer? Use the download button above.**
> The installer (`~5.0 MB`) sets up the native **Rust + Tauri v2** desktop shell (`SonoraSync.exe`) and downloads/verifies the modular AI Engine (**`185 MB` ZIP**) and optional **Video Tools (`77 MB` ZIP)** automatically via **6-connection parallel WinHTTP + 4-thread ZIP extraction + SHA-256** on first run.
> [**Releases**](https://github.com/svs0z/SonoraSync/releases/latest) also provides the offline archives.

## What's New in SonoraSync 3.0.0

SonoraSync v3.0.0 delivers a **modular Rust + Tauri v2 architecture, Graphite 3.0 visual overhaul, and 40% smaller Engine download**:

- **Modular Components (`ManifestV2` + Ed25519) & 185 MB Engine ZIP**: Splits optional `video-tools` (`FFmpeg + FFprobe`, `77 MB` ZIP) out of `ai-engine` (`185 MB` ZIP, shedding PyAV, `sphn`, `hf_xet`, Tcl/Tk, unused Silero weights, and duplicate binaries), verifies manifests with **Ed25519 signatures**, resolves component dependencies automatically, keeps **model caches isolated under SonoraSync**, cleans up downloaded ZIPs + full-reset modules cleanly, verifies Windows free disk space, and adds a live **Components & Storage** manager.
- **Graphite 3.0 Unified UI (Dark & Light Modes)**: Consistent Graphite design tokens (`#111318` / `#1C222B` / `#18C995` / `#42CFE0`) across both Desktop Launcher and Studio, Dark/Light switcher, zero dead space, persistent preferences, and enriched **`5 Library`** cards with cover art & timestamps.
- **Interactive Timeline Zoom & 3-Zone Editor**: Timeline adds horizontal zoom (`1x–12x`), mouse pan, auto-follow toggle, and amber low-confidence markers; Editor gains `Shift`-checkbox multi-line batch shifts and a right **Line Inspector** with clickable word chips.
- **Native Rust DTW (`sonorasync_native.dll`), 11 Kinetic Anims & Pro Video Studio**: 6-stream WinHTTP downloader, independent `glow_color`, clean video intros + solo centered `● ● ●` countdowns, spinning CD jewel-case with centering guides, 21 fonts (including `Brat`), and 6 aspect ratios.

## Hybrid Architecture & Languages

| Component | Stack | Role in SonoraSync 3.0.0 |
|---|---|---|
| **Desktop Shell (`crates/karaokesync-desktop`)** | **Rust · Tauri v2 · HTML/CSS/JS** | Native Windows UI container, `ManifestV2` component manager, 6x WinHTTP downloader, 4-thread ZIP extractor, SHA-256 |
| **Native Core, CDylib & CLI (`crates/karaokesync-core`, `karaokesync-native`, `karaokesync-cli`)** | **Rust** | Native Whisper DTW (`sonorasync_native.dll`), DSP vocal energy sync, waveform extractor, ASS builder, jewel-case CD composer |
| **Windows Installer (`installer/karaokesync.iss`)** | **Inno Setup 6** | Lightweight 5.0 MB installer with clean shortcuts and uninstaller |
| **Modular AI Engine & Video Tools (`SonoraSyncEngine`, `video-tools`, `tools/`)** | **Python · PyTorch · Demucs · Silero VAD · FFmpeg** | Modular 185 MB AI bundle + optional 77 MB FFmpeg/FFprobe pack + open offline validator |

**SonoraSync tells you exactly when someone sings and what they sing.**

It analyzes a song or video completely on your computer and produces:

1. **A millisecond-accurate timeline** of `VOZ` (Vocals),
   `VOZ+INSTRUMENTAL` (Vocals + Music), `INSTRUMENTAL`, `SILENCIO` (Silence) and
   `RUIDO` (Noise). Demucs `htdemucs` separates the vocal stem, and a **hybrid
   Silero Neural VAD + vocal-stem energy** detector keeps sustained notes,
   vibratos and melismas from being cut off early.
2. **Aligned lyrics & karaoke media** when you provide lyrics (or local AI
   auto-subtitles from video): `.lrc`, `.srt`, **`.ass` (`\kf` sweep + `● ● ●`
   countdown)**, `.json`, and ready-to-share **`.mp4` karaoke video (`16:9`,
   `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)**. The alignment uses **stable-ts / faster-whisper forced
   alignment** on the isolated vocal track (with optional 20 ms phonetic CTC
   refinement), with ~65 ms median error in the measured run. It does not
   blindly transcribe, invent words, translate a long intro into the wrong
   language or loop choruses.
3. **A `.txt` report** that opens perfectly in Notepad, with every warning and
   every timing.

## Why SonoraSync vs. CapCut Pro / Blind Auto-Captions

| | **SonoraSync** | CapCut Pro / blind auto-captions |
|---|---|---|
| Runs completely locally | **Yes** | Usually cloud or editor-account based |
| Price | **Free** for personal, educational and evaluation use | Subscription/paid advanced caption tools |
| Vocal separation | **Demucs `htdemucs`** before analysis | Usually works on the mixed track |
| Invents words? | **No**; it warns and marks estimates | ASR can hallucinate, translate the wrong language or loop |
| Long intros | Classified as instrumental, silence or noise | Blind ASR may invent lyrics or translations |
| Word-by-word `.srt` | **Yes**, for CapCut Free, DaVinci Resolve and Premiere Pro | Some paid workflows only |
| `.ass` & MP4 video export | **`.ass` (`\kf` + `● ● ●` countdown)** & **6-ratio MP4 export (`16:9` / `9:16` / `1:1` / `4:5` / `4:3` / `21:9`)** | Tied to online editor export |
| Music-player lyrics | `.lrc` and **Enhanced LRC** (`<mm:ss.xx>`) for MusicBee, Navidrome, Plex, AIMP, foobar2000 | Usually video captions only |
| Your data | Stays on your computer | Depends on the service |

## How it works in practice

1. Open `SonoraSync.exe`.
2. Drag the song or video onto the window or choose it with the Windows picker.
3. Paste the lyrics, load an `.lrc` / `.txt` / `.srt`, search LRCLIB, or leave lyrics empty for AI video auto-subtitles.
4. Choose the precision preset, optional 20 ms CTC refinement, and the outputs.
5. Press **Synchronize**.
6. Review the timeline: the real waveform shows audio amplitude, green blocks are lyric lines, the cyan band is detected singing. Fine-tune in the editor with **Tap-Sync (`T`)** or **per-line loop**.
7. Save `.lrc`, `.srt`, **`.ass`**, `.json`, render a **6-ratio MP4 (`16:9` / `9:16` / `1:1` / `4:5` / `4:3` / `21:9`)** karaoke video, or press **Copy LRC** / **Copy SRT**.

### Studio highlights

- **Video compatibility (`.mp4`, `.mov`, `.mkv`, `.webm`, `.avi`, `.m4v`)**, **Auto-subtitles with AI (no lyrics needed)**, and **Extract audio (`.wav`)** + **Separate vocals & background (`_vocals.wav` / `_no_vocals.wav`)**.
- **`.ass` Karaoke export (`\kf` progressive sweep + automatic `● ● ●` countdown)** after intros or instrumental gaps ≥ 3.5–4 s.
- **MP4 Karaoke Video Export (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)** with original video, blurred cover art, or dark background, plus original/instrumental/vocals track selection.
- **Word-by-word SRT (CapCut / Reels / TikTok)** and **Enhanced LRC** (`<mm:ss.xx>`) checkboxes.
- **Live karaoke stage** with **word-by-word highlighting**, **`● ● ●` countdown**, and **Fullscreen (`F`)**.
- **Real audio waveform** in both the 56-bar player and the interactive timeline (paired with the **cyan VAD vocal band** under green lyric blocks).
- **Tap-Sync (`T`)**, **per-line loop**, low-confidence line highlighting, and optional **20 ms CTC phonetic refinement**.
- **Real drag & drop** of audio, video and lyrics over the window.
- **Copy LRC** / **Copy SRT** to the clipboard.
- Four interface languages: English, Español, Português and Français.

## Companion open-source subtitle validator (`tools/validate_subtitles.py`)

This public showcase includes a standalone zero-dependency Python utility [`tools/validate_subtitles.py`](tools/validate_subtitles.py) to validate `.lrc`, `.srt`, and `.ass` timing monotonicity, syntax, and karaoke `\kf` tags offline:

```bash
python tools/validate_subtitles.py song.lrc song.srt song.ass
```

## Requirements

- Windows 10 or 11, 64-bit.
- ~535 MB base app (`SonoraSync` 13 MB + modular AI Engine 518 MB) + ~211 MB optional Video Tools + ~1.5–2.1 GB cached AI weights on demand.
- Internet only the first time, to download components and models. Afterwards it works offline.
- No Python, ffmpeg or administrator permissions required for `SonoraSync.exe`.

## Installation

1. Download **`SonoraSync_Setup_3.0.0-win64.exe`** (~5.0 MB) from Releases and run it.
2. On first launch, let SonoraSync download the SHA-256 verified modular AI Engine (**`185 MB` ZIP**) and optional **`video-tools` (`77 MB` ZIP)** or pick `SonoraSync_Engine_3.0.0-win64.zip` offline.
3. Load a song or video and enjoy SonoraSync Studio.

The first song takes a few minutes (models download and Demucs runs). Repeating
the same song takes seconds thanks to the cache.

## Measured accuracy

- Pipeline mechanics against exact synthetic ground truth: **±50 ms**, and the
  only deviation is exactly the configured padding.
- Agreement with the official Silero implementation on real music: **0.13 s in
  45 s** (0.3 %).
- Real lyric alignment in the project run: **~65 ms median error**, with one
  repeated-chorus line at 12.7 s. No automatic aligner is perfect, which is why
  SonoraSync includes a visual editor and never hides uncertain results.

## Documentation

- [Complete user guide (English)](USER_GUIDE.md)
- [Read this README in Spanish](README.es.md)
- [Guía de uso completa (Español)](GUIA_DE_USO.md)

## License

**Proprietary software — all rights reserved.** Personal, educational and
evaluation use is allowed. Commercial use, sale, redistribution or publishing a
modified version as your own is not. See `LICENSE` in the package/repository.
