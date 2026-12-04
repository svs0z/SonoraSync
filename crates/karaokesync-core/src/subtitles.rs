//! Generación pura en Rust de subtítulos ASS (karaoke `\kf`, opacidad, colores
//! personalizados, transición TikTok Glow `\fad+\blur`), recorte por ventana
//! `[clip_start_ms, clip_end_ms]` y exportación SRT/LRC.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WordTiming {
    pub word: String,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LyricLine {
    #[serde(default)]
    pub index: usize,
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub words: Vec<WordTiming>,
}

fn default_glow_color() -> String {
    "#38bdf8".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AssStyleOptions {
    pub play_res_x: u32,
    pub play_res_y: u32,
    pub countdown: bool,
    pub font_name: String,
    pub font_size: u32,
    pub position: String,
    pub highlight_color: String,
    pub text_color: String,
    pub text_opacity: f64,
    pub karaoke_sweep: bool,
    pub tiktok_glow: bool,
    #[serde(default = "default_glow_color")]
    pub glow_color: String,
    pub lyric_anim: String,
    pub text_y_pct: Option<f64>,
    pub text_x_pct: Option<f64>,
    pub bold: bool,
    pub italic: bool,
    pub uppercase: bool,
    pub version: String,
}

impl Default for AssStyleOptions {
    fn default() -> Self {
        Self {
            play_res_x: 1280,
            play_res_y: 720,
            countdown: true,
            font_name: "Segoe UI".to_string(),
            font_size: 58,
            position: "bottom".to_string(),
            highlight_color: "#22d3a5".to_string(),
            text_color: "#ffffff".to_string(),
            text_opacity: 100.0,
            karaoke_sweep: true,
            tiktok_glow: false,
            glow_color: default_glow_color(),
            lyric_anim: "sweep".to_string(),
            text_y_pct: None,
            text_x_pct: None,
            bold: true,
            italic: false,
            uppercase: false,
            version: crate::APP_VERSION.to_string(),
        }
    }
}

pub fn sanitize_inline(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Convierte `#RRGGBB` + opacidad `[0, 100]` a color ASS `&HAABBGGRR` (`00` = opaco, `FF` = transparente).
pub fn hex_to_ass_color_with_alpha(hex_color: &str, opacity_pct: f64, default_hex: &str) -> String {
    let clean = hex_color.trim().trim_start_matches('#');
    let chosen = if clean.len() == 6 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        clean
    } else {
        default_hex.trim().trim_start_matches('#')
    };
    let rr = &chosen[0..2].to_ascii_uppercase();
    let gg = &chosen[2..4].to_ascii_uppercase();
    let bb = &chosen[4..6].to_ascii_uppercase();
    let clamped = opacity_pct.clamp(10.0, 100.0);
    let alpha = (((100.0 - clamped) / 100.0) * 255.0).round() as u8;
    format!("&H{alpha:02X}{bb}{gg}{rr}")
}

/// Calcula el alpha ASS combinado (`base_opaque_ratio` 0..1 multiplicado por `opacity_pct`).
fn scaled_ass_color(bbggrr: &str, base_opacity_ratio: f64, user_opacity_pct: f64) -> String {
    let ratio = (base_opacity_ratio * (user_opacity_pct.clamp(10.0, 100.0) / 100.0)).clamp(0.0, 1.0);
    let alpha = ((1.0 - ratio) * 255.0).round() as u8;
    format!("&H{alpha:02X}{bbggrr}")
}

pub fn format_ass_timestamp(ms: i64) -> String {
    let clamped = ms.max(0);
    let total_cs = (clamped + 5) / 10;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let secs = total_s % 60;
    let total_m = total_s / 60;
    let mins = total_m % 60;
    let hours = total_m / 60;
    format!("{hours}:{mins:02}:{secs:02}.{cs:02}")
}

/// Recorta y desplaza líneas y palabras al intervalo `[clip_start_ms, clip_end_ms]`.
pub fn clip_lines_to_window(
    lines: &[LyricLine],
    clip_start_ms: i64,
    clip_end_ms: Option<i64>,
) -> Vec<LyricLine> {
    let start_origin = clip_start_ms.max(0);
    let end_limit = clip_end_ms.map(|e| e.max(start_origin + 200));
    let clip_dur = end_limit.map(|e| e - start_origin);

    let mut out = Vec::new();
    for line in lines {
        let txt = sanitize_inline(&line.text);
        if txt.is_empty() {
            continue;
        }
        let l_start = line.start_ms.max(0);
        let l_end = line.end_ms.max(l_start + 150);

        if l_end <= start_origin {
            continue;
        }
        if let Some(lim) = end_limit {
            if l_start >= lim {
                continue;
            }
        }

        let new_start = (l_start - start_origin).max(0);
        let mut new_end = (l_end - start_origin).max(new_start + 150);
        if let Some(dur) = clip_dur {
            new_end = new_end.min(dur);
        }
        if new_end <= new_start + 40 {
            continue;
        }

        let mut new_words = Vec::new();
        for w in &line.words {
            let wt = sanitize_inline(&w.word);
            if wt.is_empty() {
                continue;
            }
            if w.end_ms <= start_origin {
                continue;
            }
            if let Some(lim) = end_limit {
                if w.start_ms >= lim {
                    continue;
                }
            }
            let ws = (w.start_ms - start_origin).max(new_start).min(new_end);
            let we = (w.end_ms - start_origin).max(ws + 10).min(new_end);
            if we > ws {
                new_words.push(WordTiming {
                    word: wt,
                    start_ms: ws,
                    end_ms: we,
                    score: w.score,
                });
            }
        }

        let clipped_txt = if !new_words.is_empty() && new_words.len() < line.words.len() {
            new_words
                .iter()
                .map(|w| w.word.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            txt
        };

        out.push(LyricLine {
            index: out.len(),
            text: clipped_txt,
            start_ms: new_start,
            end_ms: new_end,
            words: new_words,
        });
    }
    out
}

fn ass_escape(text: &str) -> String {
    sanitize_inline(text)
        .replace('\\', "\\\\")
        .replace('{', "\\{")
        .replace('}', "\\}")
}

fn syllable_estimate(word: &str) -> usize {
    let vowels = "aeiouyáéíóúüàèìòùâêîôûãõ";
    let mut count = 0usize;
    let mut prev_vowel = false;
    for ch in word.to_lowercase().chars() {
        let is_v = vowels.contains(ch);
        if is_v && !prev_vowel {
            count += 1;
        }
        prev_vowel = is_v;
    }
    count.max(1)
}

fn ass_karaoke_payload(
    line: &LyricLine,
    start_ms: i64,
    end_ms: i64,
    opts: &AssStyleOptions,
    lowercase: bool,
) -> String {
    let tx = |s: &str| {
        if opts.uppercase {
            ass_escape(&s.to_uppercase())
        } else if lowercase {
            ass_escape(&s.to_lowercase())
        } else {
            ass_escape(s)
        }
    };

    let anim_norm = opts.lyric_anim.trim().to_ascii_lowercase();
    let k_tag = if matches!(anim_norm.as_str(), "typewriter" | "word_pop") {
        "\\k"
    } else {
        "\\kf"
    };

    if !opts.karaoke_sweep && !matches!(anim_norm.as_str(), "typewriter" | "word_pop") {
        return tx(&line.text);
    }

    if line.words.is_empty() {
        let clean = sanitize_inline(&line.text);
        let words: Vec<&str> = clean.split_whitespace().collect();
        let raw_dur = (end_ms - start_ms).max(10) as f64;
        if words.len() > 1 {
            let weights: Vec<usize> = words.iter().map(|w| syllable_estimate(w)).collect();
            let total_syll: usize = weights.iter().sum::<usize>().max(1);
            let nat_cap = if anim_norm == "slow_wipe" {
                (total_syll * 620 + 900).max(2800) as f64
            } else {
                (total_syll * 480 + 700).max(2400) as f64
            };
            let sweep_ms = raw_dur.min(nat_cap).round() as i64;
            let mut out = String::new();
            let mut elapsed: i64 = 0;
            for (idx, (tok, wt)) in words.iter().zip(weights.iter()).enumerate() {
                let w_ms = if idx + 1 == words.len() {
                    (sweep_ms - elapsed).max(10)
                } else {
                    let part = ((sweep_ms as f64) * (*wt as f64 / total_syll as f64)).round() as i64;
                    let clamped = part.max(10);
                    elapsed += clamped;
                    clamped
                };
                let cs = ((w_ms as f64) / 10.0).round().max(1.0) as i64;
                if idx > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{{{k_tag}{cs}}}{}", tx(tok));
            }
            return out;
        }
        let cs = ((raw_dur.min(2600.0)) / 10.0).round().max(1.0) as i64;
        return format!("{{{k_tag}{cs}}}{}", tx(&clean));
    }

    let mut out = String::new();
    let mut cursor = start_ms;
    for w in &line.words {
        let w_txt = tx(&w.word);
        if w_txt.is_empty() {
            continue;
        }
        let w_start = w.start_ms.max(cursor).min(end_ms);
        let w_end = w.end_ms.max(w_start).min(end_ms);
        let gap = w_start - cursor;
        if gap >= 30 {
            let gap_cs = ((gap as f64) / 10.0).round().max(1.0) as i64;
            if !out.is_empty() {
                let _ = write!(out, "{{{k_tag}{gap_cs}}} ");
            } else {
                let _ = write!(out, "{{{k_tag}{gap_cs}}}");
            }
        } else if !out.is_empty() {
            out.push(' ');
        }
        let dur_cs = (((w_end - w_start).max(10) as f64) / 10.0).round().max(1.0) as i64;
        let _ = write!(out, "{{{k_tag}{dur_cs}}}{w_txt}");
        cursor = w_end;
    }

    if out.is_empty() {
        let cs = ((((end_ms - start_ms).max(10) as f64).min(2600.0)) / 10.0)
            .round()
            .max(1.0) as i64;
        format!("{{{k_tag}{cs}}}{}", tx(&line.text))
    } else {
        out
    }
}

fn anim_override_prefix(opts: &AssStyleOptions, pos_override: Option<(i32, i32)>, res_y: u32) -> String {
    let anim = opts.lyric_anim.trim().to_ascii_lowercase();
    let mut tags = String::new();

    match anim.as_str() {
        "slide_up" | "slide" => {
            if let Some((px, py)) = pos_override {
                let slide_dy = ((res_y as f64) * 0.025).round().clamp(14.0, 36.0) as i32;
                let _ = write!(tags, "\\move({px},{},{px},{py},0,220)\\fad(180,110)", py + slide_dy);
            } else {
                tags.push_str("\\fad(180,110)\\fscx96\\fscy96\\t(0,180,\\fscx100\\fscy100)");
            }
        }
        _ => {
            if let Some((px, py)) = pos_override {
                let _ = write!(tags, "\\pos({px},{py})");
            }
            match anim.as_str() {
                "slow_wipe" | "wipe" => {
                    tags.push_str("\\fad(280,180)\\blur0.6");
                }
                "fade_glow" | "glow" => {
                    tags.push_str("\\fad(240,200)\\blur1.6\\fscx98\\fscy98\\t(0,220,\\fscx101\\fscy101)");
                }
                "pop_bounce" | "pop" => {
                    tags.push_str("\\fad(90,90)\\fscx86\\fscy86\\t(0,130,\\fscx106\\fscy106)\\t(130,220,\\fscx100\\fscy100)");
                }
                "typewriter" => {
                    tags.push_str("\\fad(70,90)");
                }
                "word_pop" => {
                    tags.push_str("\\fad(80,80)\\fscx90\\fscy90\\t(0,110,\\fscx105\\fscy105)\\t(110,190,\\fscx100\\fscy100)");
                }
                "blur_focus" => {
                    tags.push_str("\\fad(200,140)\\blur7.5\\t(0,230,\\blur0.3)");
                }
                "wave_float" => {
                    tags.push_str("\\fad(160,140)\\frz-1.4\\fscx97\\fscy97\\t(0,320,\\frz0.9\\fscx101\\fscy101)\\t(320,640,\\frz0\\fscx100\\fscy100)");
                }
                "karaoke_pill" => {
                    tags.push_str("\\fad(120,100)");
                }
                "glitch_rgb" => {
                    tags.push_str("\\fad(60,60)\\fscx105\\fscy97\\t(0,55,\\fscx96\\fscy103)\\t(55,110,\\fscx102\\fscy99)\\t(110,170,\\fscx100\\fscy100)");
                }
                _ => {
                    if opts.tiktok_glow {
                        tags.push_str("\\fad(120,80)\\blur1.1");
                    }
                }
            }
        }
    }

    if tags.is_empty() {
        tags
    } else {
        format!("{{{tags}}}")
    }
}

pub fn build_ass(
    lines: &[LyricLine],
    opts: &AssStyleOptions,
    metadata: &HashMap<String, String>,
) -> String {
    let res_x = opts.play_res_x.max(320);
    let res_y = opts.play_res_y.max(240);
    let font_px = opts.font_size.clamp(24, 140);
    let cd_size = ((res_x.min(res_y) as f64 * 0.08).round().max(36.0) * 0.72).round().max(28.0) as u32;
    let font_clean = {
        let s: String = opts
            .font_name
            .chars()
            .map(|c| if matches!(c, ',' | '{' | '}' | '\r' | '\n') { ' ' } else { c })
            .collect();
        let norm = sanitize_inline(&s);
        if norm.is_empty() {
            "Segoe UI".to_string()
        } else {
            norm
        }
    };
    let is_brat = matches!(
        font_clean.to_ascii_lowercase().as_str(),
        "brat" | "brat (charli xcx)"
    );
    let ass_font_name = if is_brat {
        "Arial Narrow".to_string()
    } else {
        font_clean
    };

    let text_col = hex_to_ass_color_with_alpha(&opts.text_color, opts.text_opacity, "ffffff");
    let high_col = hex_to_ass_color_with_alpha(&opts.highlight_color, opts.text_opacity, "22d3a5");
    let primary_col = if opts.karaoke_sweep { &high_col } else { &text_col };
    let secondary_col = &text_col;
    let cd_col = primary_col;

    let outline_alpha = if opts.tiktok_glow { 0.85 } else { 1.0 };
    let outline_col = scaled_ass_color("120B07", outline_alpha, opts.text_opacity);
    let back_col = scaled_ass_color("000000", 0.50, opts.text_opacity);

    let bold_flag = if is_brat {
        0
    } else if opts.bold {
        -1
    } else {
        0
    };
    let italic_flag = if opts.italic { -1 } else { 0 };
    let scale_x = if is_brat { 88 } else { 100 };
    let char_spacing = if is_brat { -1 } else { 0 };

    let pos_norm = match opts.position.trim().to_ascii_lowercase().as_str() {
        "middle" | "center" => "center",
        "top" => "top",
        _ => "bottom",
    };

    let anim_norm = opts.lyric_anim.trim().to_ascii_lowercase();
    let has_free_pos = opts.text_y_pct.filter(|v| v.is_finite()).is_some()
        || opts.text_x_pct.filter(|v| v.is_finite()).is_some();

    let is_pill = anim_norm == "karaoke_pill";
    let glow_border_col = hex_to_ass_color_with_alpha(&opts.glow_color, (opts.text_opacity.clamp(10.0, 100.0)) * 0.78, "F8BD38");
    let pill_border_col = scaled_ass_color("180E08", 0.72, opts.text_opacity);
    let border_style = if is_pill { 3 } else { 1 };
    let (align, margin_v, cd_align, cd_margin_v): (u8, i32, u8, i32) = match pos_norm {
        "center" => (5, 0, 5, 0),
        "top" => {
            let mv = (res_y as f64 * if res_y > res_x { 0.12 } else { 0.08 }).round() as i32;
            (if has_free_pos { 5 } else { 8 }, mv, 8, mv)
        }
        _ => {
            let mv = (res_y as f64 * if res_y > res_x { 0.18 } else { 0.11 }).round() as i32;
            (if has_free_pos { 5 } else { 2 }, mv, 2, mv)
        }
    };

    let pos_override: Option<(i32, i32)> = if has_free_pos || anim_norm == "slide_up" || anim_norm == "slide" {
        let px = if let Some(xp) = opts.text_x_pct.filter(|v| v.is_finite()) {
            ((res_x as f64) * (xp.clamp(12.0, 88.0) / 100.0)).round() as i32
        } else {
            (res_x / 2) as i32
        };
        let py = if let Some(yp) = opts.text_y_pct.filter(|v| v.is_finite()) {
            ((res_y as f64) * (yp.clamp(8.0, 92.0) / 100.0)).round() as i32
        } else {
            match pos_norm {
                "center" => (res_y / 2) as i32,
                "top" => (margin_v + (font_px / 2) as i32).min(res_y as i32 - 32),
                _ => (res_y as i32 - margin_v - (font_px / 2) as i32).max(32),
            }
        };
        Some((px, py))
    } else {
        None
    };

    let title_raw = metadata
        .get("ti")
        .or_else(|| metadata.get("title"))
        .map(String::as_str)
        .unwrap_or("SonoraSync");
    let artist_raw = metadata
        .get("ar")
        .or_else(|| metadata.get("artist"))
        .map(String::as_str)
        .unwrap_or("");
    let title_joined = if artist_raw.is_empty() {
        sanitize_inline(title_raw)
    } else {
        sanitize_inline(&format!("{artist_raw} - {title_raw}"))
    };
    let title = if title_joined.is_empty() {
        "SonoraSync".to_string()
    } else {
        title_joined
    };

    let (outline_px, shadow_px) = if is_brat {
        ("1.2", "0")
    } else if is_pill {
        ("10", "0")
    } else if opts.tiktok_glow || anim_norm == "fade_glow" || anim_norm == "glow" {
        ("2.2", "2.8")
    } else {
        ("3", "2")
    };
    let karaoke_outline_col = if is_pill { &pill_border_col } else { &outline_col };
    let mut anim_prefix = anim_override_prefix(opts, pos_override, res_y);
    if is_brat && !anim_prefix.contains("\\blur") {
        if anim_prefix.is_empty() {
            anim_prefix = "{\\blur1.3}".to_string();
        } else if anim_prefix.ends_with('}') {
            anim_prefix.pop();
            anim_prefix.push_str("\\blur1.3}");
        }
    }
    let cd_pos_prefix = match (has_free_pos, pos_override) {
        (true, Some((px, py))) => format!("{{\\an5\\pos({px},{py})}}"),
        _ => String::new(),
    };

    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "[Script Info]");
    let _ = writeln!(out, "; Generated by SonoraSync {}", opts.version);
    let _ = writeln!(out, "Title: {title}");
    let _ = writeln!(out, "ScriptType: v4.00+");
    let _ = writeln!(out, "WrapStyle: 0");
    let _ = writeln!(out, "ScaledBorderAndShadow: yes");
    let _ = writeln!(out, "YCbCr Matrix: TV.709");
    let _ = writeln!(out, "PlayResX: {res_x}");
    let _ = writeln!(out, "PlayResY: {res_y}");
    let _ = writeln!(out);
    let _ = writeln!(out, "[V4+ Styles]");
    let _ = writeln!(
        out,
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding"
    );
    let _ = writeln!(
        out,
        "Style: Karaoke,{ass_font_name},{font_px},{primary_col},{secondary_col},{karaoke_outline_col},{back_col},{bold_flag},{italic_flag},0,0,{scale_x},100,{char_spacing},0,{border_style},{outline_px},{shadow_px},{align},48,48,{margin_v},1"
    );
    if opts.tiktok_glow {
        let _ = writeln!(
            out,
            "Style: KaraokeGlow,{ass_font_name},{font_px},&HFF000000,&HFF000000,{glow_border_col},&HFF000000,{bold_flag},{italic_flag},0,0,{scale_x},100,{char_spacing},0,1,9.0,0,{align},48,48,{margin_v},1"
        );
    }
    let _ = writeln!(
        out,
        "Style: Countdown,Segoe UI,{cd_size},{cd_col},{cd_col},{outline_col},{back_col},-1,0,0,0,100,100,2,0,1,2,1,{cd_align},48,48,{cd_margin_v},1"
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "[Events]");
    let _ = writeln!(
        out,
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
    );

    let valid: Vec<&LyricLine> = lines
        .iter()
        .filter(|l| !sanitize_inline(&l.text).is_empty())
        .collect();
    let mut prev_end: i64 = 0;

    for (pos, line) in valid.iter().enumerate() {
        let start_ms = line.start_ms.max(0);
        let mut end_ms = line.end_ms.max(start_ms + 300);
        if pos + 1 < valid.len() {
            let next_start = valid[pos + 1].start_ms.max(0);
            if next_start > start_ms {
                end_ms = end_ms.min(next_start);
            }
        }

        if opts.countdown {
            let gap = start_ms - prev_end;
            let needs_cd = (pos == 0 && start_ms >= 3500) || (pos > 0 && gap >= 4000);
            if needs_cd {
                let floor = if pos > 0 { prev_end } else { 0 };
                let dots = ["● ● ●", "● ● ○", "● ○ ○"];
                for (step, sym) in dots.iter().enumerate() {
                    let t0 = floor.max(start_ms - ((3 - step as i64) * 1000));
                    let t1 = start_ms.min((t0 + 100).max(start_ms - ((2 - step as i64) * 1000)));
                    if t1 > t0 && t0 < start_ms {
                        let _ = writeln!(
                            out,
                            "Dialogue: 1,{},{},Countdown,,0,0,0,,{cd_pos_prefix}{sym}",
                            format_ass_timestamp(t0),
                            format_ass_timestamp(t1),
                        );
                    }
                }
            }
        }

        if opts.tiktok_glow {
            let plain_txt = if opts.uppercase {
                ass_escape(&sanitize_inline(&line.text).to_uppercase())
            } else if is_brat {
                ass_escape(&sanitize_inline(&line.text).to_lowercase())
            } else {
                ass_escape(&sanitize_inline(&line.text))
            };
            let mut glow_prefix = anim_prefix.clone();
            if glow_prefix.ends_with('}') {
                glow_prefix.pop();
                glow_prefix.push_str("\\1a&HFF&\\4a&HFF&\\blur8.5}");
            } else {
                glow_prefix = "{\\1a&HFF&\\4a&HFF&\\blur8.5}".to_string();
            }
            let _ = writeln!(
                out,
                "Dialogue: 0,{},{},KaraokeGlow,,0,0,0,,{glow_prefix}{plain_txt}",
                format_ass_timestamp(start_ms),
                format_ass_timestamp(end_ms),
            );
        }

        let payload = ass_karaoke_payload(line, start_ms, end_ms, opts, is_brat);
        let _ = writeln!(
            out,
            "Dialogue: 0,{},{},Karaoke,,0,0,0,,{anim_prefix}{payload}",
            format_ass_timestamp(start_ms),
            format_ass_timestamp(end_ms),
        );
        prev_end = end_ms;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_opacity_scales_ass_alpha_correctly() {
        assert_eq!(hex_to_ass_color_with_alpha("#22d3a5", 100.0, "ffffff"), "&H00A5D322");
        assert_eq!(hex_to_ass_color_with_alpha("#ff0000", 50.0, "ffffff"), "&H800000FF");
    }

    #[test]
    fn clip_lines_shifts_and_truncates_cleanly() {
        let lines = vec![
            LyricLine {
                index: 0,
                text: "Too early".to_string(),
                start_ms: 0,
                end_ms: 4000,
                words: vec![],
            },
            LyricLine {
                index: 1,
                text: "Middle verse".to_string(),
                start_ms: 9000,
                end_ms: 14000,
                words: vec![
                    WordTiming {
                        word: "Middle".to_string(),
                        start_ms: 9000,
                        end_ms: 11000,
                        score: None,
                    },
                    WordTiming {
                        word: "verse".to_string(),
                        start_ms: 11000,
                        end_ms: 13500,
                        score: None,
                    },
                ],
            },
            LyricLine {
                index: 2,
                text: "Too late".to_string(),
                start_ms: 25000,
                end_ms: 28000,
                words: vec![],
            },
        ];

        let clipped = clip_lines_to_window(&lines, 10000, Some(20000));
        assert_eq!(clipped.len(), 1);
        assert_eq!(clipped[0].start_ms, 0);
        assert_eq!(clipped[0].end_ms, 4000);
        assert_eq!(clipped[0].words.len(), 2);
        assert_eq!(clipped[0].words[0].start_ms, 0);
        assert_eq!(clipped[0].words[0].end_ms, 1000);
        assert_eq!(clipped[0].words[1].start_ms, 1000);
    }

    #[test]
    fn build_ass_emits_tiktok_glow_and_opacity() {
        let opts = AssStyleOptions {
            text_opacity: 60.0,
            tiktok_glow: true,
            highlight_color: "#ff2e93".to_string(),
            ..Default::default()
        };
        let lines = vec![LyricLine {
            index: 0,
            text: "Hola mundo".to_string(),
            start_ms: 500,
            end_ms: 2200,
            words: vec![],
        }];
        let ass = build_ass(&lines, &opts, &HashMap::new());
        assert!(ass.contains("{\\fad(120,80)\\blur1.1}"));
        assert!(ass.contains("&H66932EFF"));
    }

    #[test]
    fn build_ass_emits_trending_animations_and_free_position() {
        let lines = vec![LyricLine {
            index: 0,
            text: "Are you mine".to_string(),
            start_ms: 1000,
            end_ms: 3400,
            words: vec![],
        }];

        let pop_ass = build_ass(
            &lines,
            &AssStyleOptions {
                lyric_anim: "pop_bounce".to_string(),
                text_y_pct: Some(74.0),
                play_res_x: 720,
                play_res_y: 1280,
                ..Default::default()
            },
            &HashMap::new(),
        );
        assert!(pop_ass.contains("\\pos(360,947)"));
        assert!(pop_ass.contains("\\fscx106\\fscy106"));

        let slide_ass = build_ass(
            &lines,
            &AssStyleOptions {
                lyric_anim: "slide_up".to_string(),
                play_res_x: 720,
                play_res_y: 1280,
                ..Default::default()
            },
            &HashMap::new(),
        );
        assert!(slide_ass.contains("\\move(360,"));
    }

    #[test]
    fn build_ass_free_pos_places_countdown_dots_at_drag_coordinates_and_supports_brat() {
        let lines = vec![LyricLine {
            index: 0,
            text: "Number One Party".to_string(),
            start_ms: 5000,
            end_ms: 8200,
            words: vec![
                WordTiming { word: "Number".to_string(), start_ms: 5000, end_ms: 6000, score: None },
                WordTiming { word: "One".to_string(), start_ms: 6000, end_ms: 7000, score: None },
                WordTiming { word: "Party".to_string(), start_ms: 7000, end_ms: 8200, score: None },
            ],
        }];

        let ass = build_ass(
            &lines,
            &AssStyleOptions {
                play_res_x: 1512,
                play_res_y: 648,
                font_name: "Brat".to_string(),
                text_x_pct: Some(70.0),
                text_y_pct: Some(50.0),
                ..Default::default()
            },
            &HashMap::new(),
        );
        assert!(ass.contains("Style: Karaoke,Arial Narrow,"));
        assert!(ass.contains(",0,0,0,0,88,100,-1,"));
        assert!(ass.contains("{\\an5\\pos(1058,324)}● ● ●"));
        assert!(ass.contains("number") && ass.contains("party"));
    }

    #[test]
    fn build_ass_emits_glow_color_pro_anims_and_aligned_countdown() {
        let lines = vec![LyricLine {
            index: 0,
            text: "Hello Neon World".to_string(),
            start_ms: 5000,
            end_ms: 8200,
            words: vec![
                WordTiming { word: "Hello".to_string(), start_ms: 5000, end_ms: 6000, score: None },
                WordTiming { word: "Neon".to_string(), start_ms: 6000, end_ms: 7000, score: None },
                WordTiming { word: "World".to_string(), start_ms: 7000, end_ms: 8200, score: None },
            ],
        }];

        let glow_ass = build_ass(
            &lines,
            &AssStyleOptions {
                tiktok_glow: true,
                glow_color: "#ff2e97".to_string(),
                lyric_anim: "word_pop".to_string(),
                position: "bottom".to_string(),
                ..Default::default()
            },
            &HashMap::new(),
        );
        // Independent glow color style & event + aligned bottom countdown (MarginV 79 == Karaoke MarginV)
        assert!(glow_ass.contains("Style: KaraokeGlow,"));
        assert!(glow_ass.contains("972EFF"));
        assert!(glow_ass.contains("Dialogue: 0,0:00:05.00,0:00:08.20,KaraokeGlow,,0,0,0,,"));
        assert!(glow_ass.contains("Dialogue: 0,0:00:05.00,0:00:08.20,Karaoke,,0,0,0,,"));
        assert!(glow_ass.contains("Style: Countdown,Segoe UI,42,"));
        assert!(glow_ass.contains(",2,48,48,79,1\n"));
        assert!(glow_ass.contains("Dialogue: 1,0:00:04.00,0:00:05.00,Countdown,,0,0,0,,● ○ ○"));

        let pill_ass = build_ass(
            &lines,
            &AssStyleOptions {
                lyric_anim: "karaoke_pill".to_string(),
                ..Default::default()
            },
            &HashMap::new(),
        );
        assert!(pill_ass.contains(",0,3,10,0,"));
        for anim in ["blur_focus", "wave_float", "glitch_rgb"] {
            let a = build_ass(
                &lines,
                &AssStyleOptions {
                    lyric_anim: anim.to_string(),
                    ..Default::default()
                },
                &HashMap::new(),
            );
            assert!(a.contains("Dialogue: 0,"), "failed anim {anim}");
        }
    }
}
