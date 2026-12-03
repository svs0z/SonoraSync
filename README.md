# SonoraSync

🌐 **English** | [Español](README.es.md) | [User Guide (EN)](USER_GUIDE.md) | [Guía de uso (ES)](GUIA_DE_USO.md)

<p align="center">
  <a href="https://github.com/svs0z/SonoraSync/releases/download/v2.0.0/SonoraSync_Setup_2.0.0-win64.exe">
    <img src="https://img.shields.io/badge/Download_for_Windows-4.9_MB_Setup-2f6f4f?style=for-the-badge" alt="Download SonoraSync for Windows">
  </a>
</p>

<p align="center">
  <img src="assets/studio_preview.png" alt="SonoraSync Studio" width="900">
</p>

> [!WARNING]
> **Want the ready-to-run Windows installer? Use the download button above.**
> The installer (`~4.9 MB`) sets up the native **Rust + Tauri v2** desktop shell (`SonoraSync.exe`) and downloads/verifies the local AI Engine (`~383 MB`) automatically via SHA-256 on first run.
> [**Releases**](https://github.com/svs0z/SonoraSync/releases/latest) also provides the offline engine archive.

## What's New in SonoraSync 2.0.0

SonoraSync v2.0.0 marks a full architectural leap from standalone Python to a **hybrid native Rust + Tauri desktop application**:

- **Native Rust Core & Tauri v2 Desktop Shell (`crates/` + `sonorasync-rs`)**: hardware-fast audio waveform extraction, DSP energy/VAD/LRC refinement, ASS subtitle building, SHA-256 verification, and photorealistic CD jewel-case rendering (`include_bytes!`, zero external file dependencies).
- **AI Drift Verification & Correction for LRCLIB / `.lrc`**: bundles Whisper + `stable-ts` directly inside `SonoraSyncEngine` to check `.lrc` timestamps against vocals (`ai_adjust_timed_lyrics`), repairing verse offsets, orphan edge words, and sustained tails.
- **Minimalist Step-by-Step Studio**: organized into 4 focused tabs (`1 Media & Lyrics` · `2 Sync` · `3 Editor` · `4 Video Studio`) with a neutral obsidian-platinum logo, cohesive Neon themes, glow slider, and open HSV/HSL Color Wheel.
- **TikTok / Reels MP4 Video Studio**: live synchronized `<video>` playback, photorealistic acrylic jewel case + spinning CD, Dark Studio or blurred cover backdrop, **free X/Y drag, vertical/horizontal centering snap guides & corner resize for CD/cover, lyrics and `● ● ●` countdowns**, **21 creator-ready fonts (including `Brat`)**, **6 trending lyric animations**, **6 aspect ratios (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)**, and a **sliding dual-handle clip trimmer** with synced front-trim playhead.

## Hybrid Architecture & Languages

| Component | Stack | Role in SonoraSync 2.0.0 |
|---|---|---|
| **Desktop Shell (`crates/karaokesync-desktop`)** | **Rust · Tauri v2 · HTML/CSS/JS** | Native Windows UI container, WinHTTP downloader, SHA-256 verification |
| **Native Core & CLI (`crates/karaokesync-core`, `karaokesync-cli`)** | **Rust** | DSP vocal energy sync, waveform extractor, ASS builder, jewel-case CD composer |
| **Windows Installer (`installer/karaokesync.iss`)** | **Inno Setup 6** | Lightweight 4.9 MB installer with clean shortcuts and uninstaller |
| **Local AI Engine & Validator (`SonoraSyncEngine`, `tools/`)** | **Python · PyTorch · Demucs · Silero VAD · FFmpeg** | On-demand local AI vocal separation/alignment bundle + open offline validator |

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
- About 1.4 GB of disk space after extraction.
- Internet only the first time, to download models. Afterwards it works offline.
- No Python, ffmpeg or administrator permissions required for `SonoraSync.exe`.

## Installation

1. Download **`SonoraSync_Setup_2.0.0-win64.exe`** (~4.9 MB) from Releases and run it.
2. On first launch, let SonoraSync download the SHA-256 verified AI Engine (~383 MB) or pick `SonoraSync_Engine_2.0.0-win64.zip` offline.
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
