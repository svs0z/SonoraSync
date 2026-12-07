//! Biblioteca dinámica nativa (`sonorasync_native.dll`) consumida desde Python via `ctypes`
//! para eliminar dependencias pesadas (Numba/LLVM) y acelerar DSP/FFT/VAD/LRC/waveform en Rust.

#![allow(clippy::missing_safety_doc)]

use karaokesync_core::dsp_fft::{
    frame_spectral_flatness_f32, mdx_istft_f32, mdx_stft_f32, MDX_CHUNK_SIZE, MDX_DIM_F,
    MDX_DIM_T,
};
use karaokesync_core::dsp_sync::{
    dtw_cpu, frame_rms_db_f32, last_energy_ms_f32, postprocess_vad_probs, refine_lrc_json,
    scan_energy_probs_f32, waveform_peaks_f32, VadPostParams,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::slice;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VadPostStatsC {
    pub intervals_in: usize,
    pub merged: usize,
    pub filled: usize,
    pub dropped_short: usize,
    pub split: usize,
    pub padded_ms: i64,
}

/// Calcula el camino DTW en una matriz `rows x cols` en row-major (`f64`).
///
/// Escribe los pares `(text_idx, time_idx)` en `out_text_idx` y `out_time_idx`
/// (ambos de capacidad mínima `rows + cols`) y guarda la longitud en `*out_len`.
/// Devuelve `0` en caso de éxito o código negativo si los punteros/dimensiones son inválidos.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_dtw_cpu(
    x_ptr: *const f64,
    rows: usize,
    cols: usize,
    out_text_idx: *mut i32,
    out_time_idx: *mut i32,
    out_capacity: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() {
        return -1;
    }
    *out_len = 0;

    if rows == 0 || cols == 0 {
        return 0;
    }
    if x_ptr.is_null() || out_text_idx.is_null() || out_time_idx.is_null() {
        return -2;
    }
    let Some(total_elems) = rows.checked_mul(cols) else {
        return -3;
    };

    let x = slice::from_raw_parts(x_ptr, total_elems);
    let (text_idx, time_idx) = dtw_cpu(x, rows, cols);
    let len = text_idx.len().min(time_idx.len());
    if len > out_capacity {
        return -4;
    }

    let dst_text = slice::from_raw_parts_mut(out_text_idx, out_capacity);
    let dst_time = slice::from_raw_parts_mut(out_time_idx, out_capacity);
    dst_text[..len].copy_from_slice(&text_idx[..len]);
    dst_time[..len].copy_from_slice(&time_idx[..len]);
    *out_len = len;
    0
}

/// MDX-Net STFT: `(2, 261120)` row-major `f32` -> `(1, 4, 3072, 256)` row-major `f32`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_mdx_stft(
    chunk_ptr: *const f32,
    n_samples: usize,
    out_ptr: *mut f32,
) -> i32 {
    if chunk_ptr.is_null() || out_ptr.is_null() {
        return -1;
    }
    if n_samples != MDX_CHUNK_SIZE {
        return -2;
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let chunk = slice::from_raw_parts(chunk_ptr, 2 * MDX_CHUNK_SIZE);
        let out = slice::from_raw_parts_mut(out_ptr, 4 * MDX_DIM_F * MDX_DIM_T);
        match mdx_stft_f32(chunk, out) {
            Ok(()) => 0,
            Err(_) => -2,
        }
    }));
    res.unwrap_or(-3)
}

/// MDX-Net iSTFT: `(1, 4, 3072, 256)` row-major `f32` -> `(2, 261120)` row-major `f32`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_mdx_istft(
    spec_ptr: *const f32,
    out_ptr: *mut f32,
) -> i32 {
    if spec_ptr.is_null() || out_ptr.is_null() {
        return -1;
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let spec = slice::from_raw_parts(spec_ptr, 4 * MDX_DIM_F * MDX_DIM_T);
        let out = slice::from_raw_parts_mut(out_ptr, 2 * MDX_CHUNK_SIZE);
        match mdx_istft_f32(spec, out) {
            Ok(()) => 0,
            Err(_) => -2,
        }
    }));
    res.unwrap_or(-3)
}

/// RMS en dBFS por trama (`f64`), idéntico a `dsp_sync::frame_rms_db_f32`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_frame_rms_db(
    pcm_ptr: *const f32,
    n_samples: usize,
    sample_rate: u32,
    frame_ms: f64,
    hop_ms: f64,
    out_db: *mut f64,
    out_capacity: usize,
    out_frames: *mut usize,
) -> i32 {
    if out_frames.is_null() {
        return -1;
    }
    *out_frames = 0;
    if sample_rate == 0 || !frame_ms.is_finite() || frame_ms <= 0.0 || !hop_ms.is_finite() {
        return -2;
    }
    if n_samples > 0 && pcm_ptr.is_null() {
        return -1;
    }

    let eff_hop = if hop_ms > 0.0 { hop_ms } else { frame_ms };
    let res = catch_unwind(AssertUnwindSafe(|| {
        let samples = if n_samples == 0 {
            &[]
        } else {
            slice::from_raw_parts(pcm_ptr, n_samples)
        };
        let vals = frame_rms_db_f32(samples, sample_rate, frame_ms, eff_hop);
        *out_frames = vals.len();
        if vals.len() > out_capacity || out_db.is_null() {
            return -2;
        }
        let dst = slice::from_raw_parts_mut(out_db, vals.len());
        dst.copy_from_slice(&vals);
        0
    }));
    res.unwrap_or(-3)
}

/// Planitud espectral por trama (`f64`), equivalente a `audio_io.frame_spectral_flatness`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_frame_spectral_flatness(
    pcm_ptr: *const f32,
    n_samples: usize,
    sample_rate: u32,
    frame_ms: f64,
    hop_ms: f64,
    fft_size: usize,
    fft_ms: f64,
    out_flat: *mut f64,
    out_capacity: usize,
    out_frames: *mut usize,
) -> i32 {
    if out_frames.is_null() {
        return -1;
    }
    *out_frames = 0;
    if sample_rate == 0 || !frame_ms.is_finite() || frame_ms <= 0.0 || !hop_ms.is_finite() || !fft_ms.is_finite() {
        return -2;
    }
    if n_samples > 0 && pcm_ptr.is_null() {
        return -1;
    }

    let res = catch_unwind(AssertUnwindSafe(|| {
        let samples = if n_samples == 0 {
            &[]
        } else {
            slice::from_raw_parts(pcm_ptr, n_samples)
        };
        let vals =
            frame_spectral_flatness_f32(samples, sample_rate, frame_ms, hop_ms, fft_size, fft_ms);
        *out_frames = vals.len();
        if vals.len() > out_capacity || out_flat.is_null() {
            return -2;
        }
        let dst = slice::from_raw_parts_mut(out_flat, vals.len());
        dst.copy_from_slice(&vals);
        0
    }));
    res.unwrap_or(-3)
}

/// Probabilidades de energía `[0.0, 1.0]` con histéresis (`dsp_sync::scan_energy_probs_f32`).
#[no_mangle]
pub unsafe extern "C" fn sonorasync_energy_probs(
    pcm_ptr: *const f32,
    n_samples: usize,
    sample_rate: u32,
    hop_ms: f64,
    frame_ms: f64,
    threshold_dbfs: f64,
    hysteresis_db: f64,
    out_probs: *mut f64,
    out_capacity: usize,
    out_frames: *mut usize,
) -> i32 {
    if out_frames.is_null() {
        return -1;
    }
    *out_frames = 0;
    if sample_rate == 0 || !hop_ms.is_finite() || hop_ms <= 0.0 || !frame_ms.is_finite() || frame_ms <= 0.0 {
        return -2;
    }
    if n_samples == 0 {
        return 0;
    }
    if pcm_ptr.is_null() {
        return -1;
    }

    let res = catch_unwind(AssertUnwindSafe(|| {
        let samples = slice::from_raw_parts(pcm_ptr, n_samples);
        let probs = scan_energy_probs_f32(
            samples,
            sample_rate,
            hop_ms,
            frame_ms,
            threshold_dbfs,
            hysteresis_db,
        );
        *out_frames = probs.len();
        if probs.len() > out_capacity || out_probs.is_null() {
            return -2;
        }
        let dst = slice::from_raw_parts_mut(out_probs, probs.len());
        dst.copy_from_slice(&probs);
        0
    }));
    res.unwrap_or(-3)
}

/// Post-procesado VAD completo (`dsp_sync::postprocess_vad_probs`).
#[no_mangle]
pub unsafe extern "C" fn sonorasync_postprocess_vad(
    probs_ptr: *const f64,
    n_frames: usize,
    hop_ms: f64,
    frame_ms: f64,
    duration_ms: i64,
    smooth_window: usize,
    threshold: f64,
    neg_threshold: f64,
    merge_gap_ms: i64,
    min_silence_ms: i64,
    min_speech_ms: i64,
    speech_pad_ms: i64,
    max_speech_ms: i64,
    out_starts_ms: *mut i64,
    out_ends_ms: *mut i64,
    out_confs: *mut f64,
    out_capacity: usize,
    out_count: *mut usize,
    out_stats: *mut VadPostStatsC,
) -> i32 {
    if out_count.is_null() {
        return -1;
    }
    *out_count = 0;
    if !hop_ms.is_finite() || hop_ms <= 0.0 || !frame_ms.is_finite() || frame_ms <= 0.0 {
        return -2;
    }
    if n_frames > 0 && probs_ptr.is_null() {
        return -1;
    }

    let res = catch_unwind(AssertUnwindSafe(|| {
        let probs = if n_frames == 0 {
            &[]
        } else {
            slice::from_raw_parts(probs_ptr, n_frames)
        };
        let params = VadPostParams {
            smooth_window,
            threshold,
            neg_threshold,
            merge_gap_ms,
            min_silence_ms,
            min_speech_ms,
            speech_pad_ms,
            max_speech_ms,
        };
        let out = postprocess_vad_probs(probs, hop_ms, frame_ms, duration_ms, &params);
        if !out_stats.is_null() {
            *out_stats = VadPostStatsC {
                intervals_in: out.intervals_in,
                merged: out.merged,
                filled: out.filled,
                dropped_short: out.dropped_short,
                split: out.split,
                padded_ms: out.padded_ms,
            };
        }
        let n = out.segments.len();
        *out_count = n;
        if n == 0 {
            return 0;
        }
        if n > out_capacity
            || out_starts_ms.is_null()
            || out_ends_ms.is_null()
            || out_confs.is_null()
        {
            return -2;
        }
        let dst_s = slice::from_raw_parts_mut(out_starts_ms, n);
        let dst_e = slice::from_raw_parts_mut(out_ends_ms, n);
        let dst_c = slice::from_raw_parts_mut(out_confs, n);
        for (i, seg) in out.segments.iter().enumerate() {
            dst_s[i] = seg.start_ms;
            dst_e[i] = seg.end_ms;
            dst_c[i] = seg.confidence;
        }
        0
    }));
    res.unwrap_or(-3)
}

/// Último instante (ms) cuya energía RMS supera `floor_dbfs` (`-1` si silencio).
#[no_mangle]
pub unsafe extern "C" fn sonorasync_last_energy_ms(
    pcm_ptr: *const f32,
    n_samples: usize,
    sample_rate: u32,
    floor_dbfs: f64,
    ventana_ms: f64,
    out_ms: *mut i64,
) -> i32 {
    if out_ms.is_null() {
        return -1;
    }
    *out_ms = -1;
    if sample_rate == 0 || !ventana_ms.is_finite() || ventana_ms <= 0.0 || !floor_dbfs.is_finite() {
        return -2;
    }
    if n_samples == 0 {
        return 0;
    }
    if pcm_ptr.is_null() {
        return -1;
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let samples = slice::from_raw_parts(pcm_ptr, n_samples);
        let last = last_energy_ms_f32(samples, sample_rate, floor_dbfs, ventana_ms);
        *out_ms = last.unwrap_or(-1);
        0
    }));
    res.unwrap_or(-3)
}

/// Refina líneas LRC contra vocal PCM `f32`, devolviendo UTF-8 JSON `{"lines": [...], "refined_count": N}`.
/// El llamante debe liberar el buffer devuelto con `sonorasync_free_buffer(*out_json_ptr, *out_json_len)`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_refine_lrc(
    pcm_ptr: *const f32,
    n_samples: usize,
    sample_rate: u32,
    lines_json_utf8: *const u8,
    lines_json_len: usize,
    hop_ms: i64,
    out_json_ptr: *mut *mut u8,
    out_json_len: *mut usize,
) -> i32 {
    if out_json_ptr.is_null() || out_json_len.is_null() {
        return -1;
    }
    *out_json_ptr = std::ptr::null_mut();
    *out_json_len = 0;

    if lines_json_utf8.is_null() || (n_samples > 0 && pcm_ptr.is_null()) {
        return -1;
    }

    let res = catch_unwind(AssertUnwindSafe(|| {
        let raw_json = slice::from_raw_parts(lines_json_utf8, lines_json_len);
        let Ok(json_str) = std::str::from_utf8(raw_json) else {
            return -2;
        };
        let samples = if n_samples == 0 {
            &[]
        } else {
            slice::from_raw_parts(pcm_ptr, n_samples)
        };
        let Ok(out_str) = refine_lrc_json(samples, sample_rate, json_str, hop_ms) else {
            return -2;
        };
        let boxed = out_str.into_bytes().into_boxed_slice();
        let len = boxed.len();
        let ptr = Box::into_raw(boxed) as *mut u8;
        *out_json_ptr = ptr;
        *out_json_len = len;
        0
    }));
    res.unwrap_or(-3)
}

/// Libera un buffer UTF-8 asignado por `sonorasync_refine_lrc`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_free_buffer(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        let _ = Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len));
    }
}

/// Picos de forma de onda normalizados `[0.0, 1.0]` desde PCM `f32`.
#[no_mangle]
pub unsafe extern "C" fn sonorasync_waveform_peaks(
    pcm_ptr: *const f32,
    n_samples: usize,
    n_bars: usize,
    out_peaks: *mut f32,
) -> i32 {
    if out_peaks.is_null() {
        return -1;
    }
    if n_bars == 0 {
        return -2;
    }
    if n_samples > 0 && pcm_ptr.is_null() {
        return -1;
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        let samples = if n_samples == 0 {
            &[]
        } else {
            slice::from_raw_parts(pcm_ptr, n_samples)
        };
        let peaks = waveform_peaks_f32(samples, n_bars);
        let dst = slice::from_raw_parts_mut(out_peaks, n_bars);
        dst.copy_from_slice(&peaks);
        0
    }));
    res.unwrap_or(-3)
}
