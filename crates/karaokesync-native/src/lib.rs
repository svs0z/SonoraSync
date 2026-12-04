//! Biblioteca dinámica nativa (`sonorasync_native.dll`) consumida desde Python via `ctypes`
//! para eliminar dependencias pesadas como Numba/LLVM en tiempo de ejecución.

#![allow(clippy::missing_safety_doc)]

use karaokesync_core::dsp_sync::dtw_cpu;
use std::slice;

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
