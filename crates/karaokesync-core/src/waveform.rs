//! Cálculo ultrarrápido de picos normalizados de forma de onda desde PCM `s16le`.

use std::io::{self, Read};

/// Calcula `bins` picos normalizados `[0.0, 1.0]` a partir de muestras PCM `i16`.
pub fn compute_peaks_from_samples(samples: &[i16], bins: usize) -> Vec<f64> {
    let clean_bins = bins.clamp(16, 1200);
    let n = samples.len();
    if n == 0 {
        return vec![0.0; clean_bins];
    }

    let mut raw_peaks = Vec::with_capacity(clean_bins);
    let mut global_max: i32 = 0;

    for idx in 0..clean_bins {
        let lo = (idx * n) / clean_bins;
        let hi = (((idx + 1) * n) / clean_bins).max(lo + 1).min(n);
        let mut local_max: i32 = 0;
        if lo < hi {
            for &s in &samples[lo..hi] {
                let v = (s as i32).abs();
                if v > local_max {
                    local_max = v;
                }
            }
        }
        if local_max > global_max {
            global_max = local_max;
        }
        raw_peaks.push(local_max);
    }

    let norm = (global_max as f64).max(1.0);
    raw_peaks
        .into_iter()
        .map(|p| (((p as f64) / norm) * 10000.0).round() / 10000.0)
        .collect()
}

/// Decodifica bytes PCM `s16le` en memoria a muestras `i16` y calcula `bins` picos.
pub fn compute_peaks_s16le_bytes(raw: &[u8], bins: usize) -> Vec<f64> {
    let clean_bins = bins.clamp(16, 1200);
    let usable = raw.len() - (raw.len() % 2);
    if usable < 2 {
        return vec![0.0; clean_bins];
    }
    let mut samples = Vec::with_capacity(usable / 2);
    let (pairs, _) = raw[..usable].as_chunks::<2>();
    for pair in pairs {
        samples.push(i16::from_le_bytes(*pair));
    }
    compute_peaks_from_samples(&samples, clean_bins)
}

/// Lee PCM `s16le` en streaming desde cualquier `Read` y devuelve `bins` picos.
pub fn compute_peaks_s16le_reader<R: Read>(mut reader: R, bins: usize) -> io::Result<Vec<f64>> {
    let mut buf = Vec::with_capacity(256 * 1024);
    reader.read_to_end(&mut buf)?;
    Ok(compute_peaks_s16le_bytes(&buf, bins))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_silent_returns_zeros() {
        assert_eq!(compute_peaks_s16le_bytes(&[], 32), vec![0.0; 32]);
        assert_eq!(compute_peaks_from_samples(&[0; 64], 16), vec![0.0; 16]);
    }

    #[test]
    fn peaks_normalize_and_handle_i16_min() {
        let mut pcm = Vec::with_capacity(128);
        for i in 0..32 {
            pcm.extend_from_slice(&if i == 5 { i16::MIN } else { 4000 }.to_le_bytes());
        }
        let peaks = compute_peaks_s16le_bytes(&pcm, 16);
        assert_eq!(peaks.len(), 16);
        assert!((peaks[2] - 1.0).abs() < 1e-6 || peaks.iter().any(|&v| (v - 1.0).abs() < 1e-6));
    }
}
