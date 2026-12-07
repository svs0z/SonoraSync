//! Motor puro en Rust para DSP y sincronización rápida de audio/voz:
//! - Escaneo en streaming de último instante con energía (`f32le`).
//! - Probabilidades de energía RMS por trama (O(N) por suma prefija).
//! - Post-procesado completo de curvas VAD (suavizado, histéresis, fusión, padding).
//! - Refinamiento de líneas LRC contra el stem vocal con detección bidireccional de ataques
//!   y cierre ágil de finales de frase.

use crate::subtitles::{LyricLine, WordTiming};
use serde::{Deserialize, Serialize};
use std::io::{self, Read};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VadPostParams {
    pub smooth_window: usize,
    pub threshold: f64,
    pub neg_threshold: f64,
    pub merge_gap_ms: i64,
    pub min_silence_ms: i64,
    pub min_speech_ms: i64,
    pub speech_pad_ms: i64,
    pub max_speech_ms: i64,
}

impl Default for VadPostParams {
    fn default() -> Self {
        Self {
            smooth_window: 3,
            threshold: 0.5,
            neg_threshold: 0.35,
            merge_gap_ms: 200,
            min_silence_ms: 150,
            min_speech_ms: 250,
            speech_pad_ms: 50,
            max_speech_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VadSegmentOut {
    pub start_ms: i64,
    pub end_ms: i64,
    pub confidence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VadPostOut {
    pub segments: Vec<VadSegmentOut>,
    pub intervals_in: usize,
    pub merged: usize,
    pub filled: usize,
    pub dropped_short: usize,
    pub split: usize,
    pub padded_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefineLrcOut {
    pub lines: Vec<LyricLine>,
    pub refined_count: usize,
}

/// Dynamic Time Warping (CPU) compatible con Whisper `timing.dtw_cpu` + `backtrace`.
/// Recibe una matriz de costes `rows x cols` en row-major (`f64`) y devuelve
/// `(text_indices, time_indices)` ordenados de inicio a fin.
pub fn dtw_cpu(x: &[f64], rows: usize, cols: usize) -> (Vec<i32>, Vec<i32>) {
    if rows == 0 || cols == 0 || x.len() < rows.saturating_mul(cols) {
        return (Vec::new(), Vec::new());
    }

    let stride = rows + 1;
    let total = stride * (cols + 1);
    let mut cost = vec![f32::INFINITY; total];
    let mut trace = vec![255u8; total];
    cost[0] = 0.0;

    // Column-major outer loop (`j` first) matching Whisper's `dtw_cpu` recurrence.
    for j in 1..=cols {
        let col_off = j * stride;
        let prev_col_off = (j - 1) * stride;
        for i in 1..=rows {
            let c0 = cost[prev_col_off + (i - 1)];
            let c1 = cost[col_off + (i - 1)];
            let c2 = cost[prev_col_off + i];

            let (c, t) = if c0 < c1 && c0 < c2 {
                (c0, 0u8)
            } else if c1 < c0 && c1 < c2 {
                (c1, 1u8)
            } else {
                (c2, 2u8)
            };

            let x_val = x[(i - 1) * cols + (j - 1)] as f32;
            cost[col_off + i] = x_val + c;
            trace[col_off + i] = t;
        }
    }

    let mut path_len = 0usize;
    let mut i = rows;
    let mut j = cols;
    let max_len = rows + cols;
    let mut text_rev = Vec::with_capacity(max_len);
    let mut time_rev = Vec::with_capacity(max_len);

    while i > 0 || j > 0 {
        text_rev.push((i as i32) - 1);
        time_rev.push((j as i32) - 1);
        path_len += 1;
        if path_len > max_len {
            break;
        }
        let t = if i == 0 {
            2u8
        } else if j == 0 {
            1u8
        } else {
            trace[j * stride + i]
        };
        match t {
            0 => {
                i -= 1;
                j -= 1;
            }
            1 => {
                i -= 1;
            }
            _ => {
                j -= 1;
            }
        }
    }

    text_rev.reverse();
    time_rev.reverse();
    (text_rev, time_rev)
}

/// Decodifica bytes PCM `f32le` en streaming y devuelve el último instante (ms)
/// cuya energía RMS supera `floor_dbfs`.
pub fn last_energy_ms_f32le_reader<R: Read>(
    mut reader: R,
    sample_rate: u32,
    floor_dbfs: f64,
    ventana_ms: f64,
) -> io::Result<Option<i64>> {
    let sr = sample_rate.max(1) as f64;
    let step_samples = ((sr * ventana_ms / 1000.0).round() as usize).max(1);
    let amp_limit = 10.0f64.powf(floor_dbfs / 20.0);

    let mut raw = [0u8; 64 * 1024];
    let mut leftover = [0u8; 4];
    let mut leftover_len = 0usize;

    let mut total_samples: usize = 0;
    let mut chunk_samples: usize = 0;
    let mut chunk_sq_sum: f64 = 0.0;
    let mut last_active_sample: Option<usize> = None;

    let mut process_sample = |v: f32| {
        let val = if v.is_finite() { v as f64 } else { 0.0 };
        chunk_sq_sum += val * val;
        chunk_samples += 1;
        total_samples += 1;
        if chunk_samples >= step_samples {
            let rms = (chunk_sq_sum / (chunk_samples as f64)).sqrt();
            if rms > amp_limit {
                last_active_sample = Some(total_samples);
            }
            chunk_samples = 0;
            chunk_sq_sum = 0.0;
        }
    };

    loop {
        let n = reader.read(&mut raw)?;
        if n == 0 {
            break;
        }
        let mut idx = 0usize;
        if leftover_len > 0 {
            let need = 4 - leftover_len;
            if n < need {
                leftover[leftover_len..leftover_len + n].copy_from_slice(&raw[..n]);
                leftover_len += n;
                continue;
            }
            leftover[leftover_len..4].copy_from_slice(&raw[..need]);
            process_sample(f32::from_le_bytes(leftover));
            leftover_len = 0;
            idx = need;
        }
        while idx + 4 <= n {
            let bytes: [u8; 4] = raw[idx..idx + 4].try_into().unwrap_or([0; 4]);
            process_sample(f32::from_le_bytes(bytes));
            idx += 4;
        }
        if idx < n {
            leftover[..n - idx].copy_from_slice(&raw[idx..n]);
            leftover_len = n - idx;
        }
    }

    if chunk_samples > 0 {
        let rms = (chunk_sq_sum / (chunk_samples as f64)).sqrt();
        if rms > amp_limit {
            last_active_sample = Some(total_samples);
        }
    }

    Ok(last_active_sample.map(|s| ((s as f64) * 1000.0 / sr).round() as i64))
}

/// Versión en memoria (sobre `&[f32]`) de `last_energy_ms_f32le_reader`.
pub fn last_energy_ms_f32(
    samples: &[f32],
    sample_rate: u32,
    floor_dbfs: f64,
    ventana_ms: f64,
) -> Option<i64> {
    if samples.is_empty() || sample_rate == 0 || ventana_ms <= 0.0 {
        return None;
    }
    let sr = sample_rate as f64;
    let step_samples = ((sr * ventana_ms / 1000.0).round() as usize).max(1);
    let amp_limit = 10.0f64.powf(floor_dbfs / 20.0);
    let mut last_active_sample: Option<usize> = None;
    let mut offset = 0usize;
    while offset < samples.len() {
        let end = (offset + step_samples).min(samples.len());
        let chunk = &samples[offset..end];
        let mut sq_sum = 0.0f64;
        for &v in chunk {
            let val = if v.is_finite() { v as f64 } else { 0.0 };
            sq_sum += val * val;
        }
        let rms = (sq_sum / (chunk.len() as f64)).sqrt();
        if rms > amp_limit {
            last_active_sample = Some(end);
        }
        offset = end;
    }
    last_active_sample.map(|s| ((s as f64) * 1000.0 / sr).round() as i64)
}

/// Calcula `n_bars` picos normalizados `[0.0, 1.0]` a partir de muestras `f32`
/// con la misma lógica de segmentación y redondeo a 4 decimales que `waveform.rs`.
pub fn waveform_peaks_f32(samples: &[f32], n_bars: usize) -> Vec<f32> {
    if n_bars == 0 {
        return Vec::new();
    }
    let n = samples.len();
    if n == 0 {
        return vec![0.0; n_bars];
    }
    let mut raw_peaks = Vec::with_capacity(n_bars);
    let mut global_max = 0.0f64;
    for idx in 0..n_bars {
        let lo = (idx * n) / n_bars;
        let hi = (((idx + 1) * n) / n_bars).max(lo + 1).min(n);
        let mut local_max = 0.0f64;
        if lo < hi {
            for &s in &samples[lo..hi] {
                if s.is_finite() {
                    let v = (s as f64).abs();
                    if v > local_max {
                        local_max = v;
                    }
                }
            }
        }
        if local_max > global_max {
            global_max = local_max;
        }
        raw_peaks.push(local_max);
    }
    if global_max <= 1e-12 {
        return vec![0.0; n_bars];
    }
    raw_peaks
        .into_iter()
        .map(|p| (((p / global_max) * 10000.0).round() / 10000.0) as f32)
        .collect()
}

/// Parsea JSON UTF-8 (`Vec<LyricLine>` o `{"lines": [...]}`), refina con
/// `refine_lrc_with_vocal_pcm` y serializa `RefineLrcOut` (`{"lines": [...], "refined_count": N}`).
pub fn refine_lrc_json(
    samples: &[f32],
    sample_rate: u32,
    lines_json_utf8: &str,
    hop_ms: i64,
) -> Result<String, String> {
    #[derive(Deserialize)]
    struct LinesWrapper {
        lines: Vec<LyricLine>,
    }
    let lines: Vec<LyricLine> = match serde_json::from_str::<Vec<LyricLine>>(lines_json_utf8) {
        Ok(v) => v,
        Err(_) => serde_json::from_str::<LinesWrapper>(lines_json_utf8)
            .map(|w| w.lines)
            .map_err(|e| format!("invalid lines JSON: {e}"))?,
    };
    let out = refine_lrc_with_vocal_pcm(lines, samples, sample_rate, hop_ms);
    serde_json::to_string(&out).map_err(|e| format!("json serialize error: {e}"))
}

/// Lee todo un flujo `f32le` en muestras `f32`.
pub fn read_f32le_all<R: Read>(mut reader: R) -> io::Result<Vec<f32>> {
    let mut raw = Vec::new();
    reader.read_to_end(&mut raw)?;
    let (chunks, _) = raw.as_chunks::<4>();
    let mut out = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let v = f32::from_le_bytes(*chunk);
        out.push(if v.is_finite() { v } else { 0.0 });
    }
    Ok(out)
}

/// Calcula RMS en dBFS por trama usando suma prefija O(N).
pub fn frame_rms_db_f32(
    samples: &[f32],
    sample_rate: u32,
    frame_ms: f64,
    hop_ms: f64,
) -> Vec<f64> {
    let sr = sample_rate.max(1) as f64;
    let frame_len = ((sr * frame_ms / 1000.0).round_ties_even() as usize).max(1);
    let hop_len = ((sr * hop_ms / 1000.0).round_ties_even() as usize).max(1);

    if samples.is_empty() {
        return vec![-200.0];
    }
    if samples.len() < frame_len {
        let mean_sq = samples
            .iter()
            .map(|&s| {
                let v = if s.is_finite() { f64::from(s) } else { 0.0 };
                v * v
            })
            .sum::<f64>()
            / (samples.len() as f64);
        return vec![10.0 * mean_sq.max(1e-20).log10()];
    }

    let mut cumulative = Vec::with_capacity(samples.len() + 1);
    cumulative.push(0.0f64);
    let mut acc = 0.0f64;
    for &s in samples {
        let x = if s.is_finite() { f64::from(s) } else { 0.0 };
        acc += x * x;
        cumulative.push(acc);
    }

    let max_start = samples.len() - frame_len;
    let n_frames = (max_start / hop_len) + 1;
    let mut out = Vec::with_capacity(n_frames);
    let inv_frame = 1.0 / (frame_len as f64);
    let mut start = 0usize;
    while start <= max_start {
        let end = start + frame_len;
        let energy = ((cumulative[end] - cumulative[start]) * inv_frame).max(1e-20);
        out.push(10.0 * energy.log10());
        start += hop_len;
    }
    out
}

/// Convierte PCM `f32` a probabilidades de energía `[0.0, 1.0]` con histéresis en dBFS.
pub fn scan_energy_probs_f32(
    samples: &[f32],
    sample_rate: u32,
    hop_ms: f64,
    frame_ms: f64,
    threshold_dbfs: f64,
    hysteresis_db: f64,
) -> Vec<f64> {
    if samples.is_empty() {
        return Vec::new();
    }
    let frame = frame_ms.max(hop_ms);
    let rms = frame_rms_db_f32(samples, sample_rate, frame, hop_ms);
    let margin = hysteresis_db.max(1.0);
    let low = threshold_dbfs - margin;
    let span = 2.0 * margin;
    rms.into_iter()
        .map(|v| ((v - low) / span).clamp(0.0, 1.0))
        .collect()
}

pub fn smooth_series(values: &[f64], window: usize) -> Vec<f64> {
    if values.is_empty() {
        return Vec::new();
    }
    if window <= 1 {
        return values
            .iter()
            .map(|&v| if v.is_finite() { v } else { 0.0 })
            .collect();
    }
    let win = if window.is_multiple_of(2) {
        window + 1
    } else {
        window
    };
    let half = win / 2;
    let n = values.len();
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0.0f64);
    let mut acc = 0.0f64;
    for &v in values {
        acc += if v.is_finite() { v } else { 0.0 };
        prefix.push(acc);
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let lo = i.saturating_sub(half);
        let hi = (i + half + 1).min(n);
        out.push((prefix[hi] - prefix[lo]) / ((hi - lo) as f64));
    }
    out
}

fn hysteresis_states(probs: &[f64], enter: f64, exit: f64) -> Vec<bool> {
    let hi = enter.max(exit);
    let lo = exit.min(enter);
    let mut active = false;
    let mut out = Vec::with_capacity(probs.len());
    for &p in probs {
        if !active && p >= hi {
            active = true;
        } else if active && p < lo {
            active = false;
        }
        out.push(active);
    }
    out
}

fn states_to_intervals(states: &[bool], hop_ms: f64, frame_ms: f64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut start_idx: Option<usize> = None;
    for (i, &on) in states.iter().enumerate() {
        if on && start_idx.is_none() {
            start_idx = Some(i);
        } else if !on {
            if let Some(si) = start_idx {
                let s = ((si as f64) * hop_ms).round() as i64;
                let e = (((i - 1) as f64) * hop_ms + frame_ms).round() as i64;
                out.push((s, e.max(s)));
                start_idx = None;
            }
        }
    }
    if let Some(si) = start_idx {
        let last = states.len() - 1;
        let s = ((si as f64) * hop_ms).round() as i64;
        let e = (((last as f64) * hop_ms) + frame_ms).round() as i64;
        out.push((s, e.max(s)));
    }
    out
}

fn merge_intervals_raw(intervals: &[(i64, i64)], max_gap_ms: i64) -> Vec<(i64, i64)> {
    if intervals.is_empty() {
        return Vec::new();
    }
    let mut ordered = intervals.to_vec();
    ordered.sort_unstable();
    let mut merged = Vec::with_capacity(ordered.len());
    for (s, e) in ordered {
        if let Some(last) = merged.last_mut() {
            let (ls, le): &mut (i64, i64) = last;
            if s - *le <= max_gap_ms {
                *le = (*le).max(e);
                *ls = (*ls).min(s);
                continue;
            }
        }
        merged.push((s, e.max(s)));
    }
    merged
}

fn interval_confidence(probs: &[f64], hop_ms: f64, start_ms: i64, end_ms: i64) -> f64 {
    if end_ms <= start_ms || probs.is_empty() || hop_ms <= 0.0 {
        return 0.0;
    }
    let first = ((start_ms as f64) / hop_ms).floor().max(0.0) as usize;
    let last = (((end_ms - 1) as f64) / hop_ms).floor().max(0.0) as usize;
    let last = last.min(probs.len() - 1);
    if last < first {
        return 0.0;
    }
    let slice = &probs[first..=last];
    let sum: f64 = slice
        .iter()
        .map(|&p| if p.is_finite() { p } else { 0.0 })
        .sum();
    let avg = sum / (slice.len() as f64);
    avg.clamp(0.0, 1.0)
}

pub fn postprocess_vad_probs(
    probs: &[f64],
    hop_ms: f64,
    frame_ms: f64,
    duration_ms: i64,
    params: &VadPostParams,
) -> VadPostOut {
    if probs.is_empty() {
        return VadPostOut {
            segments: Vec::new(),
            intervals_in: 0,
            merged: 0,
            filled: 0,
            dropped_short: 0,
            split: 0,
            padded_ms: params.speech_pad_ms,
        };
    }

    let smoothed = smooth_series(probs, params.smooth_window);
    let states = hysteresis_states(&smoothed, params.threshold, params.neg_threshold);
    let intervals = states_to_intervals(&states, hop_ms, frame_ms);
    let intervals_in = intervals.len();

    if intervals.is_empty() {
        return VadPostOut {
            segments: Vec::new(),
            intervals_in: 0,
            merged: 0,
            filled: 0,
            dropped_short: 0,
            split: 0,
            padded_ms: params.speech_pad_ms,
        };
    }

    let step1 = merge_intervals_raw(&intervals, params.merge_gap_ms);
    let merged_count = step1.len();

    let step2 = merge_intervals_raw(&step1, params.min_silence_ms);
    let filled_count = step1.len().saturating_sub(step2.len());

    let step3: Vec<(i64, i64)> = step2
        .into_iter()
        .filter(|&(s, e)| (e - s) >= params.min_speech_ms)
        .collect();
    let dropped_short = merged_count.saturating_sub(filled_count).saturating_sub(step3.len());

    let provisional: Vec<(i64, i64)> = if params.max_speech_ms > 0 {
        let mut split_out = Vec::new();
        let min_tail = 400i64;
        for (s, e) in &step3 {
            let dur = e - s;
            if dur <= params.max_speech_ms {
                split_out.push((*s, *e));
            } else {
                let mut pieces = (dur + params.max_speech_ms - 1) / params.max_speech_ms;
                while pieces > 1 && (dur / pieces) < min_tail {
                    pieces -= 1;
                }
                pieces = pieces.max(1);
                let step = (dur as f64) / (pieces as f64);
                for idx in 0..pieces {
                    let ps = s + ((idx as f64) * step).round() as i64;
                    let pe = if idx == pieces - 1 {
                        *e
                    } else {
                        s + (((idx + 1) as f64) * step).round() as i64
                    };
                    split_out.push((ps, pe.max(ps)));
                }
            }
        }
        split_out
    } else {
        step3.clone()
    };
    let split_count = provisional.len().saturating_sub(step3.len());

    let padded = if params.speech_pad_ms > 0 {
        let p: Vec<(i64, i64)> = provisional
            .iter()
            .map(|&(s, e)| {
                let ns = (s - params.speech_pad_ms).max(0);
                let ne = (e + params.speech_pad_ms).min(duration_ms).max(ns);
                (ns, ne)
            })
            .collect();
        if params.merge_gap_ms > 0 {
            merge_intervals_raw(&p, params.merge_gap_ms)
        } else {
            p
        }
    } else {
        provisional
    };

    let segments = padded
        .into_iter()
        .map(|(s, e)| VadSegmentOut {
            start_ms: s,
            end_ms: e,
            confidence: interval_confidence(probs, hop_ms, s, e),
        })
        .collect();

    VadPostOut {
        segments,
        intervals_in,
        merged: merged_count,
        filled: filled_count,
        dropped_short,
        split: split_count,
        padded_ms: params.speech_pad_ms,
    }
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let idx = (p.clamp(0.0, 100.0) / 100.0) * ((sorted.len() - 1) as f64);
    let lo = idx.floor() as usize;
    let hi = idx.ceil() as usize;
    let frac = idx - (lo as f64);
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

fn syllable_count_word(word: &str) -> usize {
    let vowels = "aeiouyáéíóúüàèìòùâêîôûãõ";
    let mut count = 0usize;
    let mut prev = false;
    for ch in word.to_lowercase().chars() {
        let is_v = vowels.contains(ch);
        if is_v && !prev {
            count += 1;
        }
        prev = is_v;
    }
    count.max(1)
}

/// Refina inicios, cierres y palabras de líneas LRC frente a un stem vocal PCM `f32`:
/// - Detecta ataque temprano hasta 140 ms antes si hay silencio previo limpio (>= 260 ms).
/// - Ajusta inicio hacia adelante hasta 1200 ms si la marca cae en silencio previo al verso.
/// - Cierra la cola de frase solo tras >= 1,35 s de silencio sostenido (evitando
///   recortar pausas respiratorias breves de 400–800 ms dentro del mismo verso).
/// - Mapea los sub-tramos activos de energía vocal a las palabras por peso silábico.
pub fn refine_lrc_with_vocal_pcm(
    mut lines: Vec<LyricLine>,
    samples: &[f32],
    sample_rate: u32,
    hop_ms: i64,
) -> RefineLrcOut {
    if lines.is_empty() || samples.is_empty() || sample_rate == 0 {
        return RefineLrcOut {
            lines,
            refined_count: 0,
        };
    }

    let hop_ms = hop_ms.clamp(10, 50);
    let win_ms = hop_ms as f64;
    let rms_db = frame_rms_db_f32(samples, sample_rate, win_ms, hop_ms as f64);
    let n_frames = rms_db.len();
    if n_frames == 0 {
        return RefineLrcOut {
            lines,
            refined_count: 0,
        };
    }

    let mut active_db: Vec<f64> = rms_db.iter().copied().filter(|&v| v > -85.0).collect();
    if active_db.len() < 10 {
        return RefineLrcOut {
            lines,
            refined_count: 0,
        };
    }
    active_db.sort_by(|a, b| a.total_cmp(b));
    let noise_floor = percentile_sorted(&active_db, 15.0);
    let speech_p90 = percentile_sorted(&active_db, 90.0);
    if speech_p90 - noise_floor < 6.0 {
        return RefineLrcOut {
            lines,
            refined_count: 0,
        };
    }
    let thr = (noise_floor + 9.0).max(speech_p90 - 20.0);
    let silent_close_frames = ((1350.0 / (hop_ms as f64)).round() as usize).max(36);
    let micro_bridge_frames = ((225.0 / (hop_ms as f64)).round() as usize).max(5);

    let mut refined_count = 0usize;
    let n_lines = lines.len();

    for idx in 0..n_lines {
        if !lines[idx].words.is_empty() || lines[idx].text.trim().is_empty() {
            continue;
        }
        let tokens: Vec<String> = lines[idx]
            .text
            .split_whitespace()
            .map(str::to_string)
            .collect();
        if tokens.is_empty() {
            continue;
        }

        let orig_start = lines[idx].start_ms.max(0);
        let orig_end = lines[idx].end_ms.max(orig_start + 100);
        let prev_end = if idx > 0 {
            lines[idx - 1].end_ms.max(0)
        } else {
            0
        };
        let next_start = if idx + 1 < n_lines {
            Some(lines[idx + 1].start_ms.max(0))
        } else {
            None
        };

        let mut search_end_ms = orig_end;
        if let Some(ns) = next_start {
            if ns <= orig_end + 50 {
                search_end_ms = (orig_end - 160).max(orig_start + 380);
            }
        }

        // Búsqueda bidireccional segura de ataque vocal si hay espacio limpio antes del verso.
        let mut scan_start_ms = orig_start;
        if idx == 0 || (orig_start - prev_end) >= 260 {
            let safe_floor = if idx == 0 { 0 } else { prev_end + 80 };
            scan_start_ms = (orig_start - 140).max(safe_floor);
        }

        let i0 = ((scan_start_ms / hop_ms).max(0) as usize).min(n_frames.saturating_sub(1));
        let i1 = ((search_end_ms / hop_ms).max((i0 + 1) as i64) as usize).min(n_frames);
        if i1 <= i0 {
            continue;
        }

        let seg = &rms_db[i0..i1];
        let act: Vec<bool> = seg.iter().map(|&v| v >= thr).collect();
        let Some(first) = act.iter().position(|&b| b) else {
            continue;
        };

        let mut last = first;
        let mut silent_run = 0usize;
        for (k, &is_act) in act.iter().enumerate().skip(first) {
            if is_act {
                last = k;
                silent_run = 0;
            } else {
                silent_run += 1;
                if silent_run >= silent_close_frames {
                    break;
                }
            }
        }

        let raw_start = ((i0 + first) as i64) * hop_ms;
        let orig_frame = ((orig_start / hop_ms).max(0) as usize).min(n_frames.saturating_sub(1));
        let pre_frame = orig_frame.saturating_sub(1);
        let truly_early_attack = raw_start < orig_start
            && rms_db[orig_frame] >= thr
            && rms_db[pre_frame] >= thr;
        let act_start =
            if truly_early_attack || (raw_start >= orig_start && (raw_start - orig_start) <= 1200)
            {
                raw_start
            } else {
                orig_start
            };
        if act_start != orig_start && act_start < orig_start && (orig_start - act_start) <= 140 {
            lines[idx].start_ms = act_start;
        }

        let candidate_end = (((i0 + last + 1) as i64) * hop_ms + 110).max(act_start + 320);
        let act_end = orig_end.min(candidate_end);
        if orig_end - act_end >= 450 {
            lines[idx].end_ms = act_end;
        }

        let mut raw_runs: Vec<(usize, usize)> = Vec::new();
        let mut k = first;
        while k <= last {
            if act[k] {
                let run_s = k;
                while k <= last && act[k] {
                    k += 1;
                }
                let run_e = k - 1;
                if let Some((_, prev_re)) = raw_runs.last_mut() {
                    if run_s.saturating_sub(*prev_re + 1) < micro_bridge_frames {
                        *prev_re = run_e;
                        continue;
                    }
                }
                raw_runs.push((run_s, run_e));
            } else {
                k += 1;
            }
        }

        let mut runs_ms: Vec<(i64, i64)> = Vec::new();
        for (r_idx, &(rs_f, re_f)) in raw_runs.iter().enumerate() {
            let mut rs_ms = (((i0 + rs_f) as i64) * hop_ms).max(act_start);
            if r_idx == 0 && (raw_start - orig_start) > 1200 {
                rs_ms = act_start;
            }
            let re_ms = (((i0 + re_f + 1) as i64) * hop_ms + 75)
                .max(rs_ms + 55)
                .min(act_end);
            if let Some((_, prev_e)) = runs_ms.last() {
                if rs_ms <= *prev_e {
                    rs_ms = (*prev_e + 20).min(re_ms - 1);
                }
            }
            if re_ms > rs_ms {
                runs_ms.push((rs_ms, re_ms));
            }
        }
        if runs_ms.is_empty() {
            runs_ms.push((act_start, (act_start + 100).max(act_end)));
        }

        let map_u = |u_val: f64, is_start: bool| -> i64 {
            let mut acc = 0.0f64;
            for (r_i, &(r_s, r_e)) in runs_ms.iter().enumerate() {
                let dur = (r_e - r_s) as f64;
                let cond = if is_start {
                    u_val < acc + dur - 1e-6
                } else {
                    u_val <= acc + dur + 1e-6
                };
                if cond || r_i + 1 == runs_ms.len() {
                    let pos = (u_val - acc).clamp(0.0, dur);
                    return (r_s as f64 + pos).round() as i64;
                }
                acc += dur;
            }
            runs_ms.last().map(|r| r.1).unwrap_or(act_end)
        };

        let weights: Vec<f64> = tokens
            .iter()
            .map(|t| (syllable_count_word(t).max(1)) as f64)
            .collect();
        let total_w: f64 = weights.iter().sum::<f64>().max(tokens.len() as f64);
        let total_active: f64 = runs_ms.iter().map(|&(s, e)| (e - s) as f64).sum();

        let mut new_words = Vec::with_capacity(tokens.len());
        let mut cursor_u = 0.0f64;
        let mut prev_word_end = runs_ms[0].0;
        let line_limit_end = lines[idx].end_ms.max(act_start + 100);

        for (t_i, (tok, w_weight)) in tokens.iter().zip(weights.iter()).enumerate() {
            let next_u = if t_i + 1 == tokens.len() {
                total_active
            } else {
                cursor_u + total_active * (*w_weight / total_w)
            };
            let ws = prev_word_end.max(map_u(cursor_u, true));
            let we = map_u(next_u, false).max(ws + 45).min(line_limit_end);
            prev_word_end = we;
            cursor_u = next_u;
            new_words.push(WordTiming {
                word: tok.clone(),
                start_ms: ws,
                end_ms: we,
                score: None,
            });
        }

        if let Some(last_w) = new_words.last() {
            if last_w.end_ms < lines[idx].end_ms && (lines[idx].end_ms - last_w.end_ms) > 80 {
                lines[idx].end_ms = (last_w.end_ms + 80).min(orig_end);
            }
        }
        lines[idx].words = new_words;
        refined_count += 1;
    }

    RefineLrcOut {
        lines,
        refined_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn last_energy_ms_finds_active_tail_and_ignores_trailing_silence() {
        let sr = 16000u32;
        let mut pcm = vec![0.0f32; sr as usize * 3]; // 3 s
        // Pulso vocal entre 0.5 s y 1.5 s
        for (s, sample) in pcm
            .iter_mut()
            .enumerate()
            .take(sr as usize * 3 / 2)
            .skip(sr as usize / 2)
        {
            *sample = 0.25 * ((s as f32 * 0.12).sin());
        }
        let mut bytes = Vec::with_capacity(pcm.len() * 4);
        for s in &pcm {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let last = last_energy_ms_f32le_reader(Cursor::new(bytes), sr, -45.0, 250.0).unwrap();
        assert_eq!(last, Some(1500));
    }

    #[test]
    fn postprocess_vad_probs_merges_fills_and_pads() {
        let mut probs = vec![0.05; 120]; // 1200 ms @ 10 ms hop
        for p in &mut probs[20..40] {
            *p = 0.9; // 200..400 ms
        }
        for p in &mut probs[48..75] {
            *p = 0.85; // 480..750 ms (80 ms hueco < 150 ms)
        }
        let out = postprocess_vad_probs(
            &probs,
            10.0,
            10.0,
            1200,
            &VadPostParams {
                smooth_window: 1,
                threshold: 0.5,
                neg_threshold: 0.35,
                merge_gap_ms: 200,
                min_silence_ms: 150,
                min_speech_ms: 250,
                speech_pad_ms: 50,
                max_speech_ms: 0,
            },
        );
        assert_eq!(out.segments.len(), 1);
        assert_eq!(out.segments[0].start_ms, 150);
        assert_eq!(out.segments[0].end_ms, 800);
        assert!(out.segments[0].confidence > 0.60);
    }

    #[test]
    fn refine_lrc_trims_long_dead_tail_and_maps_words() {
        let sr = 16000u32;
        let mut pcm = vec![0.0f32; sr as usize * 6]; // 6 s
        // Silencio de fondo bajo (0.001) en todo y voz clara en [1.0s .. 2.2s]
        for (i, s) in pcm.iter_mut().enumerate() {
            *s = if (16000..35200).contains(&i) {
                0.35 * ((i as f32 * 0.09).sin())
            } else {
                0.0008 * ((i as f32 * 0.03).cos())
            };
        }
        let lines = vec![LyricLine {
            index: 0,
            text: "Are you mine".to_string(),
            start_ms: 1000,
            end_ms: 5200,
            words: vec![],
        }];
        let res = refine_lrc_with_vocal_pcm(lines, &pcm, sr, 25);
        assert_eq!(res.refined_count, 1);
        assert_eq!(res.lines[0].words.len(), 3);
        assert!(res.lines[0].end_ms <= 2600);
    }

    #[test]
    fn refine_lrc_preserves_mid_phrase_pause() {
        let sr = 16000u32;
        let mut pcm = vec![0.0f32; sr as usize * 7];
        // Primer grupo [1.0s..2.0s], respiración intra-verso 500ms, segundo grupo [2.5s..4.3s], silencio hasta 7.0s
        for (i, s) in pcm.iter_mut().enumerate() {
            let active = (16000..32000).contains(&i) || (40000..68800).contains(&i);
            *s = if active {
                0.35 * ((i as f32 * 0.09).sin())
            } else {
                0.0008 * ((i as f32 * 0.03).cos())
            };
        }
        let lines = vec![LyricLine {
            index: 0,
            text: "Number one party anthem yeah yeah".to_string(),
            start_ms: 1000,
            end_ms: 6800,
            words: vec![],
        }];
        let res = refine_lrc_with_vocal_pcm(lines, &pcm, sr, 25);
        assert_eq!(res.refined_count, 1);
        assert!(res.lines[0].end_ms >= 4200 && res.lines[0].end_ms <= 4700);
    }

    #[test]
    fn dtw_cpu_finds_diagonal_monotonic_path() {
        // 3x4 matrix with low cost along (0,0)->(1,1)->(1,2)->(2,3)
        let x = [
            0.1, 5.0, 5.0, 5.0,
            5.0, 0.1, 0.1, 5.0,
            5.0, 5.0, 5.0, 0.1,
        ];
        let (text_idx, time_idx) = dtw_cpu(&x, 3, 4);
        assert_eq!(text_idx, vec![0, 1, 1, 2]);
        assert_eq!(time_idx, vec![0, 1, 2, 3]);
    }

    #[test]
    fn frame_rms_and_postprocess_vad_sanitize_non_finite_values() {
        let mut sig = vec![0.0f32; 4410];
        sig[100] = f32::NAN;
        sig[200] = f32::INFINITY;
        for s in &mut sig[1000..2000] {
            *s = 0.5;
        }
        let db = frame_rms_db_f32(&sig, 44100, 10.0, 10.0);
        assert_eq!(db.len(), 10);
        assert!(db.iter().all(|v| v.is_finite()));
        assert!((db[3] - (-6.020599913279624)).abs() < 1e-9);

        let probs = scan_energy_probs_f32(&sig, 44100, 10.0, 10.0, -42.0, 4.0);
        assert!(probs.iter().all(|v| v.is_finite()));
        assert!(probs[3] > 0.99);

        let mut vad_probs = vec![0.05f64; 100];
        for p in &mut vad_probs[20..55] {
            *p = 0.9;
        }
        vad_probs[30] = f64::NAN;
        vad_probs[35] = f64::INFINITY;
        for &smooth_win in &[1usize, 3usize] {
            let out = postprocess_vad_probs(
                &vad_probs,
                10.0,
                10.0,
                1000,
                &VadPostParams {
                    smooth_window: smooth_win,
                    threshold: 0.5,
                    neg_threshold: 0.35,
                    merge_gap_ms: 200,
                    min_silence_ms: 150,
                    min_speech_ms: 200,
                    speech_pad_ms: 0,
                    max_speech_ms: 0,
                },
            );
            assert!(!out.segments.is_empty());
            assert!(out.segments.iter().all(|s| s.confidence.is_finite()));
        }
    }
}
