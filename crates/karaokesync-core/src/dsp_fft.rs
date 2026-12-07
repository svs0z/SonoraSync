//! Pure-Rust AVX2+FMA mixed-radix & Bluestein FFT/RFFT/IRFFT kernels with
//! bounded plan cache, thread-local scratch buffers, and scoped multi-threading
//! for MDX-Net STFT/iSTFT and spectral flatness. Zero external crate dependencies.

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

pub const MDX_N_FFT: usize = 7680;
pub const MDX_HOP: usize = 1024;
pub const MDX_DIM_F: usize = 3072;
pub const MDX_DIM_T: usize = 256;
pub const MDX_TRIM: usize = MDX_N_FFT / 2; // 3840
pub const MDX_CHUNK_SIZE: usize = MDX_HOP * (MDX_DIM_T - 1); // 261120
pub const MDX_PADDED_LEN: usize = MDX_CHUNK_SIZE + 2 * MDX_TRIM; // 268800

const MAX_CACHED_FFT_PLANS: usize = 32;

/// Runtime CPU detection for AVX2 + FMA (`OnceLock`, queried once per process).
#[inline]
pub fn cpu_has_avx2_fma() -> bool {
    static DETECTED: OnceLock<bool> = OnceLock::new();
    *DETECTED.get_or_init(|| {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            false
        }
    })
}

#[inline]
fn worker_threads(max_workers: usize) -> usize {
    static CPUS: OnceLock<usize> = OnceLock::new();
    let n = *CPUS.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(4)
    });
    n.min(max_workers).max(1)
}

#[repr(C, align(32))]
#[derive(Clone, Copy, Default)]
struct Aligned8F32([f32; 8]);

#[repr(C, align(32))]
#[derive(Clone, Copy, Default)]
struct Aligned4F64([f64; 4]);

// ============================================================================
// Factorization helpers
// ============================================================================

fn factorize_smooth(mut n: usize) -> Option<Vec<usize>> {
    if n <= 1 {
        return Some(Vec::new());
    }
    let mut factors = Vec::new();
    while n % 4 == 0 {
        factors.push(4);
        n /= 4;
    }
    while n % 2 == 0 {
        factors.push(2);
        n /= 2;
    }
    while n % 3 == 0 {
        factors.push(3);
        n /= 3;
    }
    while n % 5 == 0 {
        factors.push(5);
        n /= 5;
    }
    if n == 1 {
        Some(factors)
    } else {
        None
    }
}

/// Factorizes `n` into `{4, 2, 3, 5}` plus small odd primes `<= 37` for `f64` Stockham FFT.
fn factorize_f64(mut n: usize) -> Option<Vec<usize>> {
    if n <= 1 {
        return Some(Vec::new());
    }
    let mut factors = Vec::new();
    while n % 4 == 0 {
        factors.push(4);
        n /= 4;
    }
    while n % 2 == 0 {
        factors.push(2);
        n /= 2;
    }
    for &p in &[3usize, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37] {
        while n % p == 0 {
            factors.push(p);
            n /= p;
        }
    }
    if n == 1 {
        Some(factors)
    } else {
        None
    }
}

#[inline]
fn sin_cos_2pi(numer: u64, denom: u64) -> (f64, f64) {
    let rem = numer % denom;
    let angle = -2.0 * PI * (rem as f64) / (denom as f64);
    angle.sin_cos()
}

// ============================================================================
// 8-lane f32 Complex FFT (Stockham mixed-radix + Bluestein fallback)
// ============================================================================

struct Stage32 {
    radix: usize,
    m: usize,
    q: usize,
    tw_re: Vec<f32>,
    tw_im_fwd: Vec<f32>,
}

enum CfftKind32 {
    Trivial,
    Smooth {
        stages: Vec<Stage32>,
    },
    Bluestein {
        conv_len: usize,
        conv_plan: Arc<CfftPlan32>,
        chirp_re: Vec<f32>,
        chirp_im_fwd: Vec<f32>,
        b_fft_fwd_re: Vec<f32>,
        b_fft_fwd_im: Vec<f32>,
        b_fft_inv_re: Vec<f32>,
        b_fft_inv_im: Vec<f32>,
    },
}

struct CfftPlan32 {
    n: usize,
    kind: CfftKind32,
}

impl CfftPlan32 {
    fn new(n: usize) -> Arc<Self> {
        static CACHE: OnceLock<Mutex<VecDeque<(usize, Arc<CfftPlan32>)>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_CACHED_FFT_PLANS)));
        if let Ok(mut guard) = cache.lock() {
            if let Some(pos) = guard.iter().position(|(sz, _)| *sz == n) {
                let item = guard.remove(pos).unwrap();
                let plan = item.1.clone();
                guard.push_back(item);
                return plan;
            }
        }
        let plan = Arc::new(Self::build(n));
        if let Ok(mut guard) = cache.lock() {
            if !guard.iter().any(|(sz, _)| *sz == n) {
                if guard.len() >= MAX_CACHED_FFT_PLANS {
                    guard.pop_front();
                }
                guard.push_back((n, plan.clone()));
            }
        }
        plan
    }

    fn build(n: usize) -> Self {
        if n <= 1 {
            return Self {
                n,
                kind: CfftKind32::Trivial,
            };
        }
        if let Some(radices) = factorize_smooth(n) {
            let mut stages = Vec::with_capacity(radices.len());
            let mut m = 1usize;
            for r in radices {
                let rm = r * m;
                let q = n / rm;
                let mut tw_re = Vec::new();
                let mut tw_im_fwd = Vec::new();
                if m > 1 {
                    tw_re.resize((r - 1) * m, 1.0);
                    tw_im_fwd.resize((r - 1) * m, 0.0);
                    for p in 0..m {
                        for u in 1..r {
                            let (s, c) = sin_cos_2pi((u * p) as u64, rm as u64);
                            let idx = p * (r - 1) + (u - 1);
                            tw_re[idx] = c as f32;
                            tw_im_fwd[idx] = s as f32;
                        }
                    }
                }
                stages.push(Stage32 {
                    radix: r,
                    m,
                    q,
                    tw_re,
                    tw_im_fwd,
                });
                m = rm;
            }
            return Self {
                n,
                kind: CfftKind32::Smooth { stages },
            };
        }

        let conv_len = (2 * n - 1).next_power_of_two();
        let conv_plan = CfftPlan32::new(conv_len);
        let mut chirp_re = vec![0.0f32; n];
        let mut chirp_im_fwd = vec![0.0f32; n];
        let two_n = (2 * n) as u64;
        for k in 0..n {
            let sq = ((k as u64) * (k as u64)) % two_n;
            let angle = -PI * (sq as f64) / (n as f64);
            let (s, c) = angle.sin_cos();
            chirp_re[k] = c as f32;
            chirp_im_fwd[k] = s as f32;
        }

        let build_b_fft = |inv: bool| -> (Vec<f32>, Vec<f32>) {
            let mut bre = vec![Aligned8F32::default(); conv_len];
            let mut bim = vec![Aligned8F32::default(); conv_len];
            let mut sre = vec![Aligned8F32::default(); conv_len];
            let mut sim = vec![Aligned8F32::default(); conv_len];
            let sign = if inv { -1.0f32 } else { 1.0f32 };
            bre[0].0[0] = chirp_re[0];
            bim[0].0[0] = -sign * chirp_im_fwd[0];
            for k in 1..n {
                let re = chirp_re[k];
                let im = -sign * chirp_im_fwd[k];
                bre[k].0[0] = re;
                bim[k].0[0] = im;
                bre[conv_len - k].0[0] = re;
                bim[conv_len - k].0[0] = im;
            }
            conv_plan.run_batch8(&mut bre, &mut bim, &mut sre, &mut sim, false);
            let out_re: Vec<f32> = bre.iter().map(|v| v.0[0]).collect();
            let out_im: Vec<f32> = bim.iter().map(|v| v.0[0]).collect();
            (out_re, out_im)
        };

        let (b_fft_fwd_re, b_fft_fwd_im) = build_b_fft(false);
        let (b_fft_inv_re, b_fft_inv_im) = build_b_fft(true);

        Self {
            n,
            kind: CfftKind32::Bluestein {
                conv_len,
                conv_plan,
                chirp_re,
                chirp_im_fwd,
                b_fft_fwd_re,
                b_fft_fwd_im,
                b_fft_inv_re,
                b_fft_inv_im,
            },
        }
    }

    fn scratch_len(&self) -> usize {
        match &self.kind {
            CfftKind32::Trivial => 0,
            CfftKind32::Smooth { .. } => self.n,
            CfftKind32::Bluestein { conv_len, .. } => *conv_len * 3,
        }
    }

    fn run_batch8(
        &self,
        re: &mut [Aligned8F32],
        im: &mut [Aligned8F32],
        scratch_re: &mut [Aligned8F32],
        scratch_im: &mut [Aligned8F32],
        inverse: bool,
    ) {
        match &self.kind {
            CfftKind32::Trivial => {}
            CfftKind32::Smooth { stages } => {
                let n = self.n;
                if cpu_has_avx2_fma() {
                    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                    unsafe {
                        run_smooth_avx2_f32(
                            stages,
                            n,
                            &mut re[..n],
                            &mut im[..n],
                            &mut scratch_re[..n],
                            &mut scratch_im[..n],
                            inverse,
                        );
                        return;
                    }
                }
                run_smooth_scalar_f32(
                    stages,
                    n,
                    &mut re[..n],
                    &mut im[..n],
                    &mut scratch_re[..n],
                    &mut scratch_im[..n],
                    inverse,
                );
            }
            CfftKind32::Bluestein {
                conv_len,
                conv_plan,
                chirp_re,
                chirp_im_fwd,
                b_fft_fwd_re,
                b_fft_fwd_im,
                b_fft_inv_re,
                b_fft_inv_im,
            } => {
                let n = self.n;
                let l = *conv_len;
                let (a_re, conv_s_re) = scratch_re.split_at_mut(l);
                let (a_im, conv_s_im) = scratch_im.split_at_mut(l);
                let sign = if inverse { -1.0f32 } else { 1.0f32 };
                for k in 0..n {
                    let cr = chirp_re[k];
                    let ci = sign * chirp_im_fwd[k];
                    for lane in 0..8 {
                        let xr = re[k].0[lane];
                        let xi = im[k].0[lane];
                        a_re[k].0[lane] = xr * cr - xi * ci;
                        a_im[k].0[lane] = xr * ci + xi * cr;
                    }
                }
                for v in &mut a_re[n..l] {
                    *v = Aligned8F32::default();
                }
                for v in &mut a_im[n..l] {
                    *v = Aligned8F32::default();
                }
                conv_plan.run_batch8(a_re, a_im, conv_s_re, conv_s_im, false);
                let (bre, bim) = if inverse {
                    (b_fft_inv_re.as_slice(), b_fft_inv_im.as_slice())
                } else {
                    (b_fft_fwd_re.as_slice(), b_fft_fwd_im.as_slice())
                };
                for k in 0..l {
                    let br = bre[k];
                    let bi = bim[k];
                    for lane in 0..8 {
                        let ar = a_re[k].0[lane];
                        let ai = a_im[k].0[lane];
                        a_re[k].0[lane] = ar * br - ai * bi;
                        a_im[k].0[lane] = ar * bi + ai * br;
                    }
                }
                conv_plan.run_batch8(a_re, a_im, conv_s_re, conv_s_im, true);
                let inv_l = 1.0f32 / (l as f32);
                for k in 0..n {
                    let cr = chirp_re[k] * inv_l;
                    let ci = sign * chirp_im_fwd[k] * inv_l;
                    for lane in 0..8 {
                        let ar = a_re[k].0[lane];
                        let ai = a_im[k].0[lane];
                        re[k].0[lane] = ar * cr - ai * ci;
                        im[k].0[lane] = ar * ci + ai * cr;
                    }
                }
            }
        }
    }
}

fn run_smooth_scalar_f32(
    stages: &[Stage32],
    n: usize,
    re: &mut [Aligned8F32],
    im: &mut [Aligned8F32],
    s_re: &mut [Aligned8F32],
    s_im: &mut [Aligned8F32],
    inverse: bool,
) {
    let sign = if inverse { 1.0f32 } else { -1.0f32 };
    let tw_sign = if inverse { -1.0f32 } else { 1.0f32 };
    let mut in_buf = true;

    for st in stages {
        let (src_re, src_im, dst_re, dst_im) = if in_buf {
            (&*re, &*im, &mut *s_re, &mut *s_im)
        } else {
            (&*s_re, &*s_im, &mut *re, &mut *im)
        };
        let r = st.radix;
        let m = st.m;
        let q = st.q;
        let qm = q * m;
        let rm = r * m;

        match r {
            2 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let (twr, twi) = if m > 1 {
                            (st.tw_re[p], tw_sign * st.tw_im_fwd[p])
                        } else {
                            (1.0, 0.0)
                        };
                        for l in 0..8 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let x1r = a1r * twr - a1i * twi;
                            let x1i = a1r * twi + a1i * twr;
                            dst_re[out_base + p].0[l] = x0r + x1r;
                            dst_im[out_base + p].0[l] = x0i + x1i;
                            dst_re[out_base + m + p].0[l] = x0r - x1r;
                            dst_im[out_base + m + p].0[l] = x0i - x1i;
                        }
                    }
                }
            }
            3 => {
                let s_val = sign * 0.8660254037844386f32;
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let (tw1r, tw1i, tw2r, tw2i) = if m > 1 {
                            let b = p * 2;
                            (
                                st.tw_re[b],
                                tw_sign * st.tw_im_fwd[b],
                                st.tw_re[b + 1],
                                tw_sign * st.tw_im_fwd[b + 1],
                            )
                        } else {
                            (1.0, 0.0, 1.0, 0.0)
                        };
                        for l in 0..8 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let a2r = src_re[i2].0[l];
                            let a2i = src_im[i2].0[l];
                            let x1r = a1r * tw1r - a1i * tw1i;
                            let x1i = a1r * tw1i + a1i * tw1r;
                            let x2r = a2r * tw2r - a2i * tw2i;
                            let x2i = a2r * tw2i + a2i * tw2r;

                            let t1r = x1r + x2r;
                            let t1i = x1i + x2i;
                            let t2r = x0r - 0.5 * t1r;
                            let t2i = x0i - 0.5 * t1i;
                            let t3r = s_val * (x1r - x2r);
                            let t3i = s_val * (x1i - x2i);

                            dst_re[out_base + p].0[l] = x0r + t1r;
                            dst_im[out_base + p].0[l] = x0i + t1i;
                            dst_re[out_base + m + p].0[l] = t2r - t3i;
                            dst_im[out_base + m + p].0[l] = t2i + t3r;
                            dst_re[out_base + 2 * m + p].0[l] = t2r + t3i;
                            dst_im[out_base + 2 * m + p].0[l] = t2i - t3r;
                        }
                    }
                }
            }
            4 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let (tw1r, tw1i, tw2r, tw2i, tw3r, tw3i) = if m > 1 {
                            let b = p * 3;
                            (
                                st.tw_re[b],
                                tw_sign * st.tw_im_fwd[b],
                                st.tw_re[b + 1],
                                tw_sign * st.tw_im_fwd[b + 1],
                                st.tw_re[b + 2],
                                tw_sign * st.tw_im_fwd[b + 2],
                            )
                        } else {
                            (1.0, 0.0, 1.0, 0.0, 1.0, 0.0)
                        };
                        for l in 0..8 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let a2r = src_re[i2].0[l];
                            let a2i = src_im[i2].0[l];
                            let a3r = src_re[i3].0[l];
                            let a3i = src_im[i3].0[l];
                            let x1r = a1r * tw1r - a1i * tw1i;
                            let x1i = a1r * tw1i + a1i * tw1r;
                            let x2r = a2r * tw2r - a2i * tw2i;
                            let x2i = a2r * tw2i + a2i * tw2r;
                            let x3r = a3r * tw3r - a3i * tw3i;
                            let x3i = a3r * tw3i + a3i * tw3r;

                            let a0r = x0r + x2r;
                            let a0i = x0i + x2i;
                            let a1_r = x0r - x2r;
                            let a1_i = x0i - x2i;
                            let b0r = x1r + x3r;
                            let b0i = x1i + x3i;
                            let b1r = x1r - x3r;
                            let b1i = x1i - x3i;
                            let rotr = -sign * b1i;
                            let roti = sign * b1r;

                            dst_re[out_base + p].0[l] = a0r + b0r;
                            dst_im[out_base + p].0[l] = a0i + b0i;
                            dst_re[out_base + m + p].0[l] = a1_r + rotr;
                            dst_im[out_base + m + p].0[l] = a1_i + roti;
                            dst_re[out_base + 2 * m + p].0[l] = a0r - b0r;
                            dst_im[out_base + 2 * m + p].0[l] = a0i - b0i;
                            dst_re[out_base + 3 * m + p].0[l] = a1_r - rotr;
                            dst_im[out_base + 3 * m + p].0[l] = a1_i - roti;
                        }
                    }
                }
            }
            5 => {
                let c1 = 0.30901699437494745f32;
                let c2 = -0.8090169943749475f32;
                let s1 = sign * 0.9510565162951535f32;
                let s2 = sign * 0.5877852522924731f32;
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let i4 = i3 + qm;
                        let (tw1r, tw1i, tw2r, tw2i, tw3r, tw3i, tw4r, tw4i) = if m > 1 {
                            let b = p * 4;
                            (
                                st.tw_re[b],
                                tw_sign * st.tw_im_fwd[b],
                                st.tw_re[b + 1],
                                tw_sign * st.tw_im_fwd[b + 1],
                                st.tw_re[b + 2],
                                tw_sign * st.tw_im_fwd[b + 2],
                                st.tw_re[b + 3],
                                tw_sign * st.tw_im_fwd[b + 3],
                            )
                        } else {
                            (1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0)
                        };
                        for l in 0..8 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let a2r = src_re[i2].0[l];
                            let a2i = src_im[i2].0[l];
                            let a3r = src_re[i3].0[l];
                            let a3i = src_im[i3].0[l];
                            let a4r = src_re[i4].0[l];
                            let a4i = src_im[i4].0[l];

                            let x1r = a1r * tw1r - a1i * tw1i;
                            let x1i = a1r * tw1i + a1i * tw1r;
                            let x2r = a2r * tw2r - a2i * tw2i;
                            let x2i = a2r * tw2i + a2i * tw2r;
                            let x3r = a3r * tw3r - a3i * tw3i;
                            let x3i = a3r * tw3i + a3i * tw3r;
                            let x4r = a4r * tw4r - a4i * tw4i;
                            let x4i = a4r * tw4i + a4i * tw4r;

                            let t1r = x1r + x4r;
                            let t1i = x1i + x4i;
                            let t2r = x2r + x3r;
                            let t2i = x2i + x3i;
                            let d1r = x1r - x4r;
                            let d1i = x1i - x4i;
                            let d2r = x2r - x3r;
                            let d2i = x2i - x3i;

                            let r1r = x0r + c1 * t1r + c2 * t2r;
                            let r1i = x0i + c1 * t1i + c2 * t2i;
                            let i1r = s1 * d1r + s2 * d2r;
                            let i1i = s1 * d1i + s2 * d2i;

                            let r2r = x0r + c2 * t1r + c1 * t2r;
                            let r2i = x0i + c2 * t1i + c1 * t2i;
                            let i2r = s2 * d1r - s1 * d2r;
                            let i2i = s2 * d1i - s1 * d2i;

                            dst_re[out_base + p].0[l] = x0r + t1r + t2r;
                            dst_im[out_base + p].0[l] = x0i + t1i + t2i;
                            dst_re[out_base + m + p].0[l] = r1r - i1i;
                            dst_im[out_base + m + p].0[l] = r1i + i1r;
                            dst_re[out_base + 2 * m + p].0[l] = r2r - i2i;
                            dst_im[out_base + 2 * m + p].0[l] = r2i + i2r;
                            dst_re[out_base + 3 * m + p].0[l] = r2r + i2i;
                            dst_im[out_base + 3 * m + p].0[l] = r2i - i2r;
                            dst_re[out_base + 4 * m + p].0[l] = r1r + i1i;
                            dst_im[out_base + 4 * m + p].0[l] = r1i - i1r;
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
        in_buf = !in_buf;
    }

    if !in_buf {
        re[..n].copy_from_slice(&s_re[..n]);
        im[..n].copy_from_slice(&s_im[..n]);
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn run_smooth_avx2_f32(
    stages: &[Stage32],
    n: usize,
    re: &mut [Aligned8F32],
    im: &mut [Aligned8F32],
    s_re: &mut [Aligned8F32],
    s_im: &mut [Aligned8F32],
    inverse: bool,
) {
    #[inline(always)]
    unsafe fn ld(slice: &[Aligned8F32], idx: usize) -> __m256 {
        _mm256_load_ps(slice.as_ptr().add(idx) as *const f32)
    }
    #[inline(always)]
    unsafe fn st(slice: &mut [Aligned8F32], idx: usize, v: __m256) {
        _mm256_store_ps(slice.as_mut_ptr().add(idx) as *mut f32, v)
    }
    #[inline(always)]
    unsafe fn cmul(ar: __m256, ai: __m256, br: __m256, bi: __m256) -> (__m256, __m256) {
        let rr = _mm256_fmsub_ps(ar, br, _mm256_mul_ps(ai, bi));
        let ri = _mm256_fmadd_ps(ar, bi, _mm256_mul_ps(ai, br));
        (rr, ri)
    }

    let sign = if inverse { 1.0f32 } else { -1.0f32 };
    let tw_sign = if inverse { -1.0f32 } else { 1.0f32 };
    let mut in_buf = true;

    for st_info in stages {
        let (src_re, src_im, dst_re, dst_im) = if in_buf {
            (&*re, &*im, &mut *s_re, &mut *s_im)
        } else {
            (&*s_re, &*s_im, &mut *re, &mut *im)
        };
        let r = st_info.radix;
        let m = st_info.m;
        let q = st_info.q;
        let qm = q * m;
        let rm = r * m;

        match r {
            2 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let (x1r, x1i) = if m > 1 {
                            let twr = _mm256_set1_ps(st_info.tw_re[p]);
                            let twi = _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[p]);
                            cmul(a1r, a1i, twr, twi)
                        } else {
                            (a1r, a1i)
                        };
                        st(dst_re, out_base + p, _mm256_add_ps(x0r, x1r));
                        st(dst_im, out_base + p, _mm256_add_ps(x0i, x1i));
                        st(dst_re, out_base + m + p, _mm256_sub_ps(x0r, x1r));
                        st(dst_im, out_base + m + p, _mm256_sub_ps(x0i, x1i));
                    }
                }
            }
            3 => {
                let half_v = _mm256_set1_ps(0.5f32);
                let s_v = _mm256_set1_ps(sign * 0.8660254037844386f32);
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let a2r = ld(src_re, i2);
                        let a2i = ld(src_im, i2);
                        let (x1r, x1i, x2r, x2i) = if m > 1 {
                            let b = p * 2;
                            let (r1, i1_) = cmul(
                                a1r,
                                a1i,
                                _mm256_set1_ps(st_info.tw_re[b]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b]),
                            );
                            let (r2, i2_) = cmul(
                                a2r,
                                a2i,
                                _mm256_set1_ps(st_info.tw_re[b + 1]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b + 1]),
                            );
                            (r1, i1_, r2, i2_)
                        } else {
                            (a1r, a1i, a2r, a2i)
                        };
                        let t1r = _mm256_add_ps(x1r, x2r);
                        let t1i = _mm256_add_ps(x1i, x2i);
                        let t2r = _mm256_fnmadd_ps(half_v, t1r, x0r);
                        let t2i = _mm256_fnmadd_ps(half_v, t1i, x0i);
                        let t3r = _mm256_mul_ps(s_v, _mm256_sub_ps(x1r, x2r));
                        let t3i = _mm256_mul_ps(s_v, _mm256_sub_ps(x1i, x2i));

                        st(dst_re, out_base + p, _mm256_add_ps(x0r, t1r));
                        st(dst_im, out_base + p, _mm256_add_ps(x0i, t1i));
                        st(dst_re, out_base + m + p, _mm256_sub_ps(t2r, t3i));
                        st(dst_im, out_base + m + p, _mm256_add_ps(t2i, t3r));
                        st(dst_re, out_base + 2 * m + p, _mm256_add_ps(t2r, t3i));
                        st(dst_im, out_base + 2 * m + p, _mm256_sub_ps(t2i, t3r));
                    }
                }
            }
            4 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let a2r = ld(src_re, i2);
                        let a2i = ld(src_im, i2);
                        let a3r = ld(src_re, i3);
                        let a3i = ld(src_im, i3);
                        let (x1r, x1i, x2r, x2i, x3r, x3i) = if m > 1 {
                            let b = p * 3;
                            let (r1, i1_) = cmul(
                                a1r,
                                a1i,
                                _mm256_set1_ps(st_info.tw_re[b]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b]),
                            );
                            let (r2, i2_) = cmul(
                                a2r,
                                a2i,
                                _mm256_set1_ps(st_info.tw_re[b + 1]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b + 1]),
                            );
                            let (r3, i3_) = cmul(
                                a3r,
                                a3i,
                                _mm256_set1_ps(st_info.tw_re[b + 2]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b + 2]),
                            );
                            (r1, i1_, r2, i2_, r3, i3_)
                        } else {
                            (a1r, a1i, a2r, a2i, a3r, a3i)
                        };
                        let a0r = _mm256_add_ps(x0r, x2r);
                        let a0i = _mm256_add_ps(x0i, x2i);
                        let a1_r = _mm256_sub_ps(x0r, x2r);
                        let a1_i = _mm256_sub_ps(x0i, x2i);
                        let b0r = _mm256_add_ps(x1r, x3r);
                        let b0i = _mm256_add_ps(x1i, x3i);
                        let b1r = _mm256_sub_ps(x1r, x3r);
                        let b1i = _mm256_sub_ps(x1i, x3i);
                        let (y1r, y1i, y3r, y3i) = if inverse {
                            (
                                _mm256_sub_ps(a1_r, b1i),
                                _mm256_add_ps(a1_i, b1r),
                                _mm256_add_ps(a1_r, b1i),
                                _mm256_sub_ps(a1_i, b1r),
                            )
                        } else {
                            (
                                _mm256_add_ps(a1_r, b1i),
                                _mm256_sub_ps(a1_i, b1r),
                                _mm256_sub_ps(a1_r, b1i),
                                _mm256_add_ps(a1_i, b1r),
                            )
                        };
                        st(dst_re, out_base + p, _mm256_add_ps(a0r, b0r));
                        st(dst_im, out_base + p, _mm256_add_ps(a0i, b0i));
                        st(dst_re, out_base + m + p, y1r);
                        st(dst_im, out_base + m + p, y1i);
                        st(dst_re, out_base + 2 * m + p, _mm256_sub_ps(a0r, b0r));
                        st(dst_im, out_base + 2 * m + p, _mm256_sub_ps(a0i, b0i));
                        st(dst_re, out_base + 3 * m + p, y3r);
                        st(dst_im, out_base + 3 * m + p, y3i);
                    }
                }
            }
            5 => {
                let c1 = _mm256_set1_ps(0.30901699437494745f32);
                let c2 = _mm256_set1_ps(-0.8090169943749475f32);
                let s1 = _mm256_set1_ps(sign * 0.9510565162951535f32);
                let s2 = _mm256_set1_ps(sign * 0.5877852522924731f32);
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let i4 = i3 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let a2r = ld(src_re, i2);
                        let a2i = ld(src_im, i2);
                        let a3r = ld(src_re, i3);
                        let a3i = ld(src_im, i3);
                        let a4r = ld(src_re, i4);
                        let a4i = ld(src_im, i4);
                        let (x1r, x1i, x2r, x2i, x3r, x3i, x4r, x4i) = if m > 1 {
                            let b = p * 4;
                            let (r1, i1_) = cmul(
                                a1r,
                                a1i,
                                _mm256_set1_ps(st_info.tw_re[b]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b]),
                            );
                            let (r2, i2_) = cmul(
                                a2r,
                                a2i,
                                _mm256_set1_ps(st_info.tw_re[b + 1]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b + 1]),
                            );
                            let (r3, i3_) = cmul(
                                a3r,
                                a3i,
                                _mm256_set1_ps(st_info.tw_re[b + 2]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b + 2]),
                            );
                            let (r4, i4_) = cmul(
                                a4r,
                                a4i,
                                _mm256_set1_ps(st_info.tw_re[b + 3]),
                                _mm256_set1_ps(tw_sign * st_info.tw_im_fwd[b + 3]),
                            );
                            (r1, i1_, r2, i2_, r3, i3_, r4, i4_)
                        } else {
                            (a1r, a1i, a2r, a2i, a3r, a3i, a4r, a4i)
                        };
                        let t1r = _mm256_add_ps(x1r, x4r);
                        let t1i = _mm256_add_ps(x1i, x4i);
                        let t2r = _mm256_add_ps(x2r, x3r);
                        let t2i = _mm256_add_ps(x2i, x3i);
                        let d1r = _mm256_sub_ps(x1r, x4r);
                        let d1i = _mm256_sub_ps(x1i, x4i);
                        let d2r = _mm256_sub_ps(x2r, x3r);
                        let d2i = _mm256_sub_ps(x2i, x3i);

                        let r1r = _mm256_fmadd_ps(c2, t2r, _mm256_fmadd_ps(c1, t1r, x0r));
                        let r1i = _mm256_fmadd_ps(c2, t2i, _mm256_fmadd_ps(c1, t1i, x0i));
                        let i1r = _mm256_fmadd_ps(s2, d2r, _mm256_mul_ps(s1, d1r));
                        let i1i = _mm256_fmadd_ps(s2, d2i, _mm256_mul_ps(s1, d1i));

                        let r2r = _mm256_fmadd_ps(c1, t2r, _mm256_fmadd_ps(c2, t1r, x0r));
                        let r2i = _mm256_fmadd_ps(c1, t2i, _mm256_fmadd_ps(c2, t1i, x0i));
                        let i2r = _mm256_fmsub_ps(s2, d1r, _mm256_mul_ps(s1, d2r));
                        let i2i = _mm256_fmsub_ps(s2, d1i, _mm256_mul_ps(s1, d2i));

                        st(dst_re, out_base + p, _mm256_add_ps(x0r, _mm256_add_ps(t1r, t2r)));
                        st(dst_im, out_base + p, _mm256_add_ps(x0i, _mm256_add_ps(t1i, t2i)));
                        st(dst_re, out_base + m + p, _mm256_sub_ps(r1r, i1i));
                        st(dst_im, out_base + m + p, _mm256_add_ps(r1i, i1r));
                        st(dst_re, out_base + 2 * m + p, _mm256_sub_ps(r2r, i2i));
                        st(dst_im, out_base + 2 * m + p, _mm256_add_ps(r2i, i2r));
                        st(dst_re, out_base + 3 * m + p, _mm256_add_ps(r2r, i2i));
                        st(dst_im, out_base + 3 * m + p, _mm256_sub_ps(r2i, i2r));
                        st(dst_re, out_base + 4 * m + p, _mm256_add_ps(r1r, i1i));
                        st(dst_im, out_base + 4 * m + p, _mm256_sub_ps(r1i, i1r));
                    }
                }
            }
            _ => unreachable!(),
        }
        in_buf = !in_buf;
    }

    if !in_buf {
        re[..n].copy_from_slice(&s_re[..n]);
        im[..n].copy_from_slice(&s_im[..n]);
    }
}

// ============================================================================
// 4-lane f64 Complex FFT (Stockham mixed-radix + AVX2 Bluestein fallback)
// ============================================================================

struct Stage64 {
    radix: usize,
    m: usize,
    q: usize,
    tw_re: Vec<f64>,
    tw_im_fwd: Vec<f64>,
    /// For general odd prime radix `p = 2*h + 1`: `cos(2pi*k*u/p)` and `sin(2pi*k*u/p)`
    /// laid out `[k-1][u-1]` for `k in 1..=h`, `u in 1..=h`.
    prime_cos: Vec<f64>,
    prime_sin: Vec<f64>,
}

enum CfftKind64 {
    Trivial,
    Smooth {
        stages: Vec<Stage64>,
    },
    Bluestein {
        conv_len: usize,
        conv_plan: Arc<CfftPlan64>,
        chirp_re: Vec<f64>,
        chirp_im_fwd: Vec<f64>,
        b_fft_fwd_re: Vec<f64>,
        b_fft_fwd_im: Vec<f64>,
        b_fft_inv_re: Vec<f64>,
        b_fft_inv_im: Vec<f64>,
    },
}

struct CfftPlan64 {
    n: usize,
    kind: CfftKind64,
}

impl CfftPlan64 {
    fn new(n: usize) -> Arc<Self> {
        static CACHE: OnceLock<Mutex<VecDeque<(usize, Arc<CfftPlan64>)>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_CACHED_FFT_PLANS)));
        if let Ok(mut guard) = cache.lock() {
            if let Some(pos) = guard.iter().position(|(sz, _)| *sz == n) {
                let item = guard.remove(pos).unwrap();
                let plan = item.1.clone();
                guard.push_back(item);
                return plan;
            }
        }
        let plan = Arc::new(Self::build(n));
        if let Ok(mut guard) = cache.lock() {
            if !guard.iter().any(|(sz, _)| *sz == n) {
                if guard.len() >= MAX_CACHED_FFT_PLANS {
                    guard.pop_front();
                }
                guard.push_back((n, plan.clone()));
            }
        }
        plan
    }

    fn build(n: usize) -> Self {
        if n <= 1 {
            return Self {
                n,
                kind: CfftKind64::Trivial,
            };
        }
        if let Some(radices) = factorize_f64(n) {
            let mut stages = Vec::with_capacity(radices.len());
            let mut m = 1usize;
            for r in radices {
                let rm = r * m;
                let q = n / rm;
                let mut tw_re = Vec::new();
                let mut tw_im_fwd = Vec::new();
                if m > 1 {
                    tw_re.resize((r - 1) * m, 1.0);
                    tw_im_fwd.resize((r - 1) * m, 0.0);
                    for p in 0..m {
                        for u in 1..r {
                            let (s, c) = sin_cos_2pi((u * p) as u64, rm as u64);
                            let idx = p * (r - 1) + (u - 1);
                            tw_re[idx] = c;
                            tw_im_fwd[idx] = s;
                        }
                    }
                }
                let mut prime_cos = Vec::new();
                let mut prime_sin = Vec::new();
                if r > 5 {
                    let h = (r - 1) / 2;
                    prime_cos.reserve(h * h);
                    prime_sin.reserve(h * h);
                    for k in 1..=h {
                        for u in 1..=h {
                            let ang = 2.0 * PI * ((k * u % r) as f64) / (r as f64);
                            let (s, c) = ang.sin_cos();
                            prime_cos.push(c);
                            prime_sin.push(s);
                        }
                    }
                }
                stages.push(Stage64 {
                    radix: r,
                    m,
                    q,
                    tw_re,
                    tw_im_fwd,
                    prime_cos,
                    prime_sin,
                });
                m = rm;
            }
            return Self {
                n,
                kind: CfftKind64::Smooth { stages },
            };
        }

        let conv_len = (2 * n - 1).next_power_of_two();
        let conv_plan = CfftPlan64::new(conv_len);
        let mut chirp_re = vec![0.0f64; n];
        let mut chirp_im_fwd = vec![0.0f64; n];
        let two_n = (2 * n) as u64;
        for k in 0..n {
            let sq = ((k as u64) * (k as u64)) % two_n;
            let angle = -PI * (sq as f64) / (n as f64);
            let (s, c) = angle.sin_cos();
            chirp_re[k] = c;
            chirp_im_fwd[k] = s;
        }

        let build_b_fft = |inv: bool| -> (Vec<f64>, Vec<f64>) {
            let mut bre = vec![Aligned4F64::default(); conv_len];
            let mut bim = vec![Aligned4F64::default(); conv_len];
            let mut sre = vec![Aligned4F64::default(); conv_len];
            let mut sim = vec![Aligned4F64::default(); conv_len];
            let sign = if inv { -1.0f64 } else { 1.0f64 };
            bre[0].0[0] = chirp_re[0];
            bim[0].0[0] = -sign * chirp_im_fwd[0];
            for k in 1..n {
                let re = chirp_re[k];
                let im = -sign * chirp_im_fwd[k];
                bre[k].0[0] = re;
                bim[k].0[0] = im;
                bre[conv_len - k].0[0] = re;
                bim[conv_len - k].0[0] = im;
            }
            conv_plan.run_batch4(&mut bre, &mut bim, &mut sre, &mut sim, false);
            let out_re: Vec<f64> = bre.iter().map(|v| v.0[0]).collect();
            let out_im: Vec<f64> = bim.iter().map(|v| v.0[0]).collect();
            (out_re, out_im)
        };

        let (b_fft_fwd_re, b_fft_fwd_im) = build_b_fft(false);
        let (b_fft_inv_re, b_fft_inv_im) = build_b_fft(true);

        Self {
            n,
            kind: CfftKind64::Bluestein {
                conv_len,
                conv_plan,
                chirp_re,
                chirp_im_fwd,
                b_fft_fwd_re,
                b_fft_fwd_im,
                b_fft_inv_re,
                b_fft_inv_im,
            },
        }
    }

    fn scratch_len(&self) -> usize {
        match &self.kind {
            CfftKind64::Trivial => 0,
            CfftKind64::Smooth { .. } => self.n,
            CfftKind64::Bluestein { conv_len, .. } => *conv_len * 3,
        }
    }

    fn run_batch4(
        &self,
        re: &mut [Aligned4F64],
        im: &mut [Aligned4F64],
        scratch_re: &mut [Aligned4F64],
        scratch_im: &mut [Aligned4F64],
        inverse: bool,
    ) {
        match &self.kind {
            CfftKind64::Trivial => {}
            CfftKind64::Smooth { stages } => {
                let n = self.n;
                if cpu_has_avx2_fma() {
                    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                    unsafe {
                        run_smooth_avx2_f64(
                            stages,
                            n,
                            &mut re[..n],
                            &mut im[..n],
                            &mut scratch_re[..n],
                            &mut scratch_im[..n],
                            inverse,
                        );
                        return;
                    }
                }
                run_smooth_scalar_f64(
                    stages,
                    n,
                    &mut re[..n],
                    &mut im[..n],
                    &mut scratch_re[..n],
                    &mut scratch_im[..n],
                    inverse,
                );
            }
            CfftKind64::Bluestein {
                conv_len,
                conv_plan,
                chirp_re,
                chirp_im_fwd,
                b_fft_fwd_re,
                b_fft_fwd_im,
                b_fft_inv_re,
                b_fft_inv_im,
            } => {
                let n = self.n;
                let l = *conv_len;
                let (a_re, conv_s_re) = scratch_re.split_at_mut(l);
                let (a_im, conv_s_im) = scratch_im.split_at_mut(l);
                let (bre, bim) = if inverse {
                    (b_fft_inv_re.as_slice(), b_fft_inv_im.as_slice())
                } else {
                    (b_fft_fwd_re.as_slice(), b_fft_fwd_im.as_slice())
                };
                if cpu_has_avx2_fma() {
                    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                    unsafe {
                        bluestein_pre_avx2_f64(
                            n,
                            l,
                            re,
                            im,
                            a_re,
                            a_im,
                            chirp_re,
                            chirp_im_fwd,
                            inverse,
                        );
                        conv_plan.run_batch4(a_re, a_im, conv_s_re, conv_s_im, false);
                        bluestein_mul_avx2_f64(l, a_re, a_im, bre, bim);
                        conv_plan.run_batch4(a_re, a_im, conv_s_re, conv_s_im, true);
                        bluestein_post_avx2_f64(
                            n,
                            l,
                            a_re,
                            a_im,
                            re,
                            im,
                            chirp_re,
                            chirp_im_fwd,
                            inverse,
                        );
                        return;
                    }
                }
                let sign = if inverse { -1.0f64 } else { 1.0f64 };
                for k in 0..n {
                    let cr = chirp_re[k];
                    let ci = sign * chirp_im_fwd[k];
                    for lane in 0..4 {
                        let xr = re[k].0[lane];
                        let xi = im[k].0[lane];
                        a_re[k].0[lane] = xr * cr - xi * ci;
                        a_im[k].0[lane] = xr * ci + xi * cr;
                    }
                }
                a_re[n..l].fill(Aligned4F64::default());
                a_im[n..l].fill(Aligned4F64::default());
                conv_plan.run_batch4(a_re, a_im, conv_s_re, conv_s_im, false);
                for k in 0..l {
                    let br = bre[k];
                    let bi = bim[k];
                    for lane in 0..4 {
                        let ar = a_re[k].0[lane];
                        let ai = a_im[k].0[lane];
                        a_re[k].0[lane] = ar * br - ai * bi;
                        a_im[k].0[lane] = ar * bi + ai * br;
                    }
                }
                conv_plan.run_batch4(a_re, a_im, conv_s_re, conv_s_im, true);
                let inv_l = 1.0f64 / (l as f64);
                for k in 0..n {
                    let cr = chirp_re[k] * inv_l;
                    let ci = sign * chirp_im_fwd[k] * inv_l;
                    for lane in 0..4 {
                        let ar = a_re[k].0[lane];
                        let ai = a_im[k].0[lane];
                        re[k].0[lane] = ar * cr - ai * ci;
                        im[k].0[lane] = ar * ci + ai * cr;
                    }
                }
            }
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn bluestein_pre_avx2_f64(
    n: usize,
    l: usize,
    re: &[Aligned4F64],
    im: &[Aligned4F64],
    a_re: &mut [Aligned4F64],
    a_im: &mut [Aligned4F64],
    chirp_re: &[f64],
    chirp_im_fwd: &[f64],
    inverse: bool,
) {
    let sign = if inverse { -1.0f64 } else { 1.0f64 };
    let sign_v = _mm256_set1_pd(sign);
    for k in 0..n {
        let xr = _mm256_load_pd(re.as_ptr().add(k) as *const f64);
        let xi = _mm256_load_pd(im.as_ptr().add(k) as *const f64);
        let cr = _mm256_set1_pd(chirp_re[k]);
        let ci = _mm256_mul_pd(sign_v, _mm256_set1_pd(chirp_im_fwd[k]));
        let rr = _mm256_fmsub_pd(xr, cr, _mm256_mul_pd(xi, ci));
        let ri = _mm256_fmadd_pd(xr, ci, _mm256_mul_pd(xi, cr));
        _mm256_store_pd(a_re.as_mut_ptr().add(k) as *mut f64, rr);
        _mm256_store_pd(a_im.as_mut_ptr().add(k) as *mut f64, ri);
    }
    let z = _mm256_setzero_pd();
    for k in n..l {
        _mm256_store_pd(a_re.as_mut_ptr().add(k) as *mut f64, z);
        _mm256_store_pd(a_im.as_mut_ptr().add(k) as *mut f64, z);
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn bluestein_mul_avx2_f64(
    l: usize,
    a_re: &mut [Aligned4F64],
    a_im: &mut [Aligned4F64],
    bre: &[f64],
    bim: &[f64],
) {
    for k in 0..l {
        let ar = _mm256_load_pd(a_re.as_ptr().add(k) as *const f64);
        let ai = _mm256_load_pd(a_im.as_ptr().add(k) as *const f64);
        let br = _mm256_set1_pd(bre[k]);
        let bi = _mm256_set1_pd(bim[k]);
        let rr = _mm256_fmsub_pd(ar, br, _mm256_mul_pd(ai, bi));
        let ri = _mm256_fmadd_pd(ar, bi, _mm256_mul_pd(ai, br));
        _mm256_store_pd(a_re.as_mut_ptr().add(k) as *mut f64, rr);
        _mm256_store_pd(a_im.as_mut_ptr().add(k) as *mut f64, ri);
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn bluestein_post_avx2_f64(
    n: usize,
    l: usize,
    a_re: &[Aligned4F64],
    a_im: &[Aligned4F64],
    re: &mut [Aligned4F64],
    im: &mut [Aligned4F64],
    chirp_re: &[f64],
    chirp_im_fwd: &[f64],
    inverse: bool,
) {
    let inv_l = 1.0f64 / (l as f64);
    let sign_inv_l = (if inverse { -1.0f64 } else { 1.0f64 }) * inv_l;
    let v_inv_l = _mm256_set1_pd(inv_l);
    let v_sign_inv_l = _mm256_set1_pd(sign_inv_l);
    for k in 0..n {
        let ar = _mm256_load_pd(a_re.as_ptr().add(k) as *const f64);
        let ai = _mm256_load_pd(a_im.as_ptr().add(k) as *const f64);
        let cr = _mm256_mul_pd(v_inv_l, _mm256_set1_pd(chirp_re[k]));
        let ci = _mm256_mul_pd(v_sign_inv_l, _mm256_set1_pd(chirp_im_fwd[k]));
        let rr = _mm256_fmsub_pd(ar, cr, _mm256_mul_pd(ai, ci));
        let ri = _mm256_fmadd_pd(ar, ci, _mm256_mul_pd(ai, cr));
        _mm256_store_pd(re.as_mut_ptr().add(k) as *mut f64, rr);
        _mm256_store_pd(im.as_mut_ptr().add(k) as *mut f64, ri);
    }
}

fn run_smooth_scalar_f64(
    stages: &[Stage64],
    n: usize,
    re: &mut [Aligned4F64],
    im: &mut [Aligned4F64],
    s_re: &mut [Aligned4F64],
    s_im: &mut [Aligned4F64],
    inverse: bool,
) {
    let sign = if inverse { 1.0f64 } else { -1.0f64 };
    let tw_sign = if inverse { -1.0f64 } else { 1.0f64 };
    let mut in_buf = true;

    for st in stages {
        let (src_re, src_im, dst_re, dst_im) = if in_buf {
            (&*re, &*im, &mut *s_re, &mut *s_im)
        } else {
            (&*s_re, &*s_im, &mut *re, &mut *im)
        };
        let r = st.radix;
        let m = st.m;
        let q = st.q;
        let qm = q * m;
        let rm = r * m;

        match r {
            2 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let (twr, twi) = if m > 1 {
                            (st.tw_re[p], tw_sign * st.tw_im_fwd[p])
                        } else {
                            (1.0, 0.0)
                        };
                        for l in 0..4 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let x1r = a1r * twr - a1i * twi;
                            let x1i = a1r * twi + a1i * twr;
                            dst_re[out_base + p].0[l] = x0r + x1r;
                            dst_im[out_base + p].0[l] = x0i + x1i;
                            dst_re[out_base + m + p].0[l] = x0r - x1r;
                            dst_im[out_base + m + p].0[l] = x0i - x1i;
                        }
                    }
                }
            }
            3 => {
                let s_val = sign * 0.86602540378443864676372317075294f64;
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let (tw1r, tw1i, tw2r, tw2i) = if m > 1 {
                            let b = p * 2;
                            (
                                st.tw_re[b],
                                tw_sign * st.tw_im_fwd[b],
                                st.tw_re[b + 1],
                                tw_sign * st.tw_im_fwd[b + 1],
                            )
                        } else {
                            (1.0, 0.0, 1.0, 0.0)
                        };
                        for l in 0..4 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let a2r = src_re[i2].0[l];
                            let a2i = src_im[i2].0[l];
                            let x1r = a1r * tw1r - a1i * tw1i;
                            let x1i = a1r * tw1i + a1i * tw1r;
                            let x2r = a2r * tw2r - a2i * tw2i;
                            let x2i = a2r * tw2i + a2i * tw2r;

                            let t1r = x1r + x2r;
                            let t1i = x1i + x2i;
                            let t2r = x0r - 0.5 * t1r;
                            let t2i = x0i - 0.5 * t1i;
                            let t3r = s_val * (x1r - x2r);
                            let t3i = s_val * (x1i - x2i);

                            dst_re[out_base + p].0[l] = x0r + t1r;
                            dst_im[out_base + p].0[l] = x0i + t1i;
                            dst_re[out_base + m + p].0[l] = t2r - t3i;
                            dst_im[out_base + m + p].0[l] = t2i + t3r;
                            dst_re[out_base + 2 * m + p].0[l] = t2r + t3i;
                            dst_im[out_base + 2 * m + p].0[l] = t2i - t3r;
                        }
                    }
                }
            }
            4 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let (tw1r, tw1i, tw2r, tw2i, tw3r, tw3i) = if m > 1 {
                            let b = p * 3;
                            (
                                st.tw_re[b],
                                tw_sign * st.tw_im_fwd[b],
                                st.tw_re[b + 1],
                                tw_sign * st.tw_im_fwd[b + 1],
                                st.tw_re[b + 2],
                                tw_sign * st.tw_im_fwd[b + 2],
                            )
                        } else {
                            (1.0, 0.0, 1.0, 0.0, 1.0, 0.0)
                        };
                        for l in 0..4 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let a2r = src_re[i2].0[l];
                            let a2i = src_im[i2].0[l];
                            let a3r = src_re[i3].0[l];
                            let a3i = src_im[i3].0[l];
                            let x1r = a1r * tw1r - a1i * tw1i;
                            let x1i = a1r * tw1i + a1i * tw1r;
                            let x2r = a2r * tw2r - a2i * tw2i;
                            let x2i = a2r * tw2i + a2i * tw2r;
                            let x3r = a3r * tw3r - a3i * tw3i;
                            let x3i = a3r * tw3i + a3i * tw3r;

                            let a0r = x0r + x2r;
                            let a0i = x0i + x2i;
                            let a1_r = x0r - x2r;
                            let a1_i = x0i - x2i;
                            let b0r = x1r + x3r;
                            let b0i = x1i + x3i;
                            let b1r = x1r - x3r;
                            let b1i = x1i - x3i;
                            let rotr = -sign * b1i;
                            let roti = sign * b1r;

                            dst_re[out_base + p].0[l] = a0r + b0r;
                            dst_im[out_base + p].0[l] = a0i + b0i;
                            dst_re[out_base + m + p].0[l] = a1_r + rotr;
                            dst_im[out_base + m + p].0[l] = a1_i + roti;
                            dst_re[out_base + 2 * m + p].0[l] = a0r - b0r;
                            dst_im[out_base + 2 * m + p].0[l] = a0i - b0i;
                            dst_re[out_base + 3 * m + p].0[l] = a1_r - rotr;
                            dst_im[out_base + 3 * m + p].0[l] = a1_i - roti;
                        }
                    }
                }
            }
            5 => {
                let c1 = 0.30901699437494742410229341718282f64;
                let c2 = -0.80901699437494742410229341718282f64;
                let s1 = sign * 0.95105651629515357211643933337938f64;
                let s2 = sign * 0.58778525229247312916870595463907f64;
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let i4 = i3 + qm;
                        let (tw1r, tw1i, tw2r, tw2i, tw3r, tw3i, tw4r, tw4i) = if m > 1 {
                            let b = p * 4;
                            (
                                st.tw_re[b],
                                tw_sign * st.tw_im_fwd[b],
                                st.tw_re[b + 1],
                                tw_sign * st.tw_im_fwd[b + 1],
                                st.tw_re[b + 2],
                                tw_sign * st.tw_im_fwd[b + 2],
                                st.tw_re[b + 3],
                                tw_sign * st.tw_im_fwd[b + 3],
                            )
                        } else {
                            (1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0)
                        };
                        for l in 0..4 {
                            let x0r = src_re[i0].0[l];
                            let x0i = src_im[i0].0[l];
                            let a1r = src_re[i1].0[l];
                            let a1i = src_im[i1].0[l];
                            let a2r = src_re[i2].0[l];
                            let a2i = src_im[i2].0[l];
                            let a3r = src_re[i3].0[l];
                            let a3i = src_im[i3].0[l];
                            let a4r = src_re[i4].0[l];
                            let a4i = src_im[i4].0[l];

                            let x1r = a1r * tw1r - a1i * tw1i;
                            let x1i = a1r * tw1i + a1i * tw1r;
                            let x2r = a2r * tw2r - a2i * tw2i;
                            let x2i = a2r * tw2i + a2i * tw2r;
                            let x3r = a3r * tw3r - a3i * tw3i;
                            let x3i = a3r * tw3i + a3i * tw3r;
                            let x4r = a4r * tw4r - a4i * tw4i;
                            let x4i = a4r * tw4i + a4i * tw4r;

                            let t1r = x1r + x4r;
                            let t1i = x1i + x4i;
                            let t2r = x2r + x3r;
                            let t2i = x2i + x3i;
                            let d1r = x1r - x4r;
                            let d1i = x1i - x4i;
                            let d2r = x2r - x3r;
                            let d2i = x2i - x3i;

                            let r1r = x0r + c1 * t1r + c2 * t2r;
                            let r1i = x0i + c1 * t1i + c2 * t2i;
                            let i1r = s1 * d1r + s2 * d2r;
                            let i1i = s1 * d1i + s2 * d2i;

                            let r2r = x0r + c2 * t1r + c1 * t2r;
                            let r2i = x0i + c2 * t1i + c1 * t2i;
                            let i2r = s2 * d1r - s1 * d2r;
                            let i2i = s2 * d1i - s1 * d2i;

                            dst_re[out_base + p].0[l] = x0r + t1r + t2r;
                            dst_im[out_base + p].0[l] = x0i + t1i + t2i;
                            dst_re[out_base + m + p].0[l] = r1r - i1i;
                            dst_im[out_base + m + p].0[l] = r1i + i1r;
                            dst_re[out_base + 2 * m + p].0[l] = r2r - i2i;
                            dst_im[out_base + 2 * m + p].0[l] = r2i + i2r;
                            dst_re[out_base + 3 * m + p].0[l] = r2r + i2i;
                            dst_im[out_base + 3 * m + p].0[l] = r2i - i2r;
                            dst_re[out_base + 4 * m + p].0[l] = r1r + i1i;
                            dst_im[out_base + 4 * m + p].0[l] = r1i - i1r;
                        }
                    }
                }
            }
            _ => {
                let h = (r - 1) / 2;
                let mut tr = [0.0f64; 18];
                let mut ti = [0.0f64; 18];
                let mut dr = [0.0f64; 18];
                let mut di = [0.0f64; 18];
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let tw_off = p * (r - 1);
                        for l in 0..4 {
                            let x0r = src_re[in_base + p].0[l];
                            let x0i = src_im[in_base + p].0[l];
                            let mut sum_tr = x0r;
                            let mut sum_ti = x0i;
                            for u in 1..=h {
                                let ia = in_base + u * qm + p;
                                let ib = in_base + (r - u) * qm + p;
                                let (ar, ai) = if m > 1 {
                                    let twr = st.tw_re[tw_off + u - 1];
                                    let twi = tw_sign * st.tw_im_fwd[tw_off + u - 1];
                                    let xr = src_re[ia].0[l];
                                    let xi = src_im[ia].0[l];
                                    (xr * twr - xi * twi, xr * twi + xi * twr)
                                } else {
                                    (src_re[ia].0[l], src_im[ia].0[l])
                                };
                                let (br, bi) = if m > 1 {
                                    let twr = st.tw_re[tw_off + (r - u) - 1];
                                    let twi = tw_sign * st.tw_im_fwd[tw_off + (r - u) - 1];
                                    let xr = src_re[ib].0[l];
                                    let xi = src_im[ib].0[l];
                                    (xr * twr - xi * twi, xr * twi + xi * twr)
                                } else {
                                    (src_re[ib].0[l], src_im[ib].0[l])
                                };
                                tr[u - 1] = ar + br;
                                ti[u - 1] = ai + bi;
                                dr[u - 1] = ar - br;
                                di[u - 1] = ai - bi;
                                sum_tr += tr[u - 1];
                                sum_ti += ti[u - 1];
                            }
                            dst_re[out_base + p].0[l] = sum_tr;
                            dst_im[out_base + p].0[l] = sum_ti;
                            for k in 1..=h {
                                let row = (k - 1) * h;
                                let mut rr = x0r;
                                let mut ri = x0i;
                                let mut ir = 0.0f64;
                                let mut ii = 0.0f64;
                                for u in 0..h {
                                    let c = st.prime_cos[row + u];
                                    let s = sign * st.prime_sin[row + u];
                                    rr += c * tr[u];
                                    ri += c * ti[u];
                                    ir += s * dr[u];
                                    ii += s * di[u];
                                }
                                dst_re[out_base + k * m + p].0[l] = rr - ii;
                                dst_im[out_base + k * m + p].0[l] = ri + ir;
                                dst_re[out_base + (r - k) * m + p].0[l] = rr + ii;
                                dst_im[out_base + (r - k) * m + p].0[l] = ri - ir;
                            }
                        }
                    }
                }
            }
        }
        in_buf = !in_buf;
    }

    if !in_buf {
        re[..n].copy_from_slice(&s_re[..n]);
        im[..n].copy_from_slice(&s_im[..n]);
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn run_smooth_avx2_f64(
    stages: &[Stage64],
    n: usize,
    re: &mut [Aligned4F64],
    im: &mut [Aligned4F64],
    s_re: &mut [Aligned4F64],
    s_im: &mut [Aligned4F64],
    inverse: bool,
) {
    #[inline(always)]
    unsafe fn ld(slice: &[Aligned4F64], idx: usize) -> __m256d {
        _mm256_load_pd(slice.as_ptr().add(idx) as *const f64)
    }
    #[inline(always)]
    unsafe fn st(slice: &mut [Aligned4F64], idx: usize, v: __m256d) {
        _mm256_store_pd(slice.as_mut_ptr().add(idx) as *mut f64, v)
    }
    #[inline(always)]
    unsafe fn cmul(ar: __m256d, ai: __m256d, br: __m256d, bi: __m256d) -> (__m256d, __m256d) {
        let rr = _mm256_fmsub_pd(ar, br, _mm256_mul_pd(ai, bi));
        let ri = _mm256_fmadd_pd(ar, bi, _mm256_mul_pd(ai, br));
        (rr, ri)
    }

    let sign = if inverse { 1.0f64 } else { -1.0f64 };
    let tw_sign = if inverse { -1.0f64 } else { 1.0f64 };
    let mut in_buf = true;

    for st_info in stages {
        let (src_re, src_im, dst_re, dst_im) = if in_buf {
            (&*re, &*im, &mut *s_re, &mut *s_im)
        } else {
            (&*s_re, &*s_im, &mut *re, &mut *im)
        };
        let r = st_info.radix;
        let m = st_info.m;
        let q = st_info.q;
        let qm = q * m;
        let rm = r * m;

        match r {
            2 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let (x1r, x1i) = if m > 1 {
                            cmul(
                                a1r,
                                a1i,
                                _mm256_set1_pd(st_info.tw_re[p]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[p]),
                            )
                        } else {
                            (a1r, a1i)
                        };
                        st(dst_re, out_base + p, _mm256_add_pd(x0r, x1r));
                        st(dst_im, out_base + p, _mm256_add_pd(x0i, x1i));
                        st(dst_re, out_base + m + p, _mm256_sub_pd(x0r, x1r));
                        st(dst_im, out_base + m + p, _mm256_sub_pd(x0i, x1i));
                    }
                }
            }
            3 => {
                let half_v = _mm256_set1_pd(0.5);
                let s_v = _mm256_set1_pd(sign * 0.86602540378443864676372317075294);
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let a2r = ld(src_re, i2);
                        let a2i = ld(src_im, i2);
                        let (x1r, x1i, x2r, x2i) = if m > 1 {
                            let b = p * 2;
                            let (r1, i1_) = cmul(
                                a1r,
                                a1i,
                                _mm256_set1_pd(st_info.tw_re[b]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b]),
                            );
                            let (r2, i2_) = cmul(
                                a2r,
                                a2i,
                                _mm256_set1_pd(st_info.tw_re[b + 1]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b + 1]),
                            );
                            (r1, i1_, r2, i2_)
                        } else {
                            (a1r, a1i, a2r, a2i)
                        };
                        let t1r = _mm256_add_pd(x1r, x2r);
                        let t1i = _mm256_add_pd(x1i, x2i);
                        let t2r = _mm256_fnmadd_pd(half_v, t1r, x0r);
                        let t2i = _mm256_fnmadd_pd(half_v, t1i, x0i);
                        let t3r = _mm256_mul_pd(s_v, _mm256_sub_pd(x1r, x2r));
                        let t3i = _mm256_mul_pd(s_v, _mm256_sub_pd(x1i, x2i));

                        st(dst_re, out_base + p, _mm256_add_pd(x0r, t1r));
                        st(dst_im, out_base + p, _mm256_add_pd(x0i, t1i));
                        st(dst_re, out_base + m + p, _mm256_sub_pd(t2r, t3i));
                        st(dst_im, out_base + m + p, _mm256_add_pd(t2i, t3r));
                        st(dst_re, out_base + 2 * m + p, _mm256_add_pd(t2r, t3i));
                        st(dst_im, out_base + 2 * m + p, _mm256_sub_pd(t2i, t3r));
                    }
                }
            }
            4 => {
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let a2r = ld(src_re, i2);
                        let a2i = ld(src_im, i2);
                        let a3r = ld(src_re, i3);
                        let a3i = ld(src_im, i3);
                        let (x1r, x1i, x2r, x2i, x3r, x3i) = if m > 1 {
                            let b = p * 3;
                            let (r1, i1_) = cmul(
                                a1r,
                                a1i,
                                _mm256_set1_pd(st_info.tw_re[b]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b]),
                            );
                            let (r2, i2_) = cmul(
                                a2r,
                                a2i,
                                _mm256_set1_pd(st_info.tw_re[b + 1]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b + 1]),
                            );
                            let (r3, i3_) = cmul(
                                a3r,
                                a3i,
                                _mm256_set1_pd(st_info.tw_re[b + 2]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b + 2]),
                            );
                            (r1, i1_, r2, i2_, r3, i3_)
                        } else {
                            (a1r, a1i, a2r, a2i, a3r, a3i)
                        };
                        let a0r = _mm256_add_pd(x0r, x2r);
                        let a0i = _mm256_add_pd(x0i, x2i);
                        let a1_r = _mm256_sub_pd(x0r, x2r);
                        let a1_i = _mm256_sub_pd(x0i, x2i);
                        let b0r = _mm256_add_pd(x1r, x3r);
                        let b0i = _mm256_add_pd(x1i, x3i);
                        let b1r = _mm256_sub_pd(x1r, x3r);
                        let b1i = _mm256_sub_pd(x1i, x3i);
                        let (y1r, y1i, y3r, y3i) = if inverse {
                            (
                                _mm256_sub_pd(a1_r, b1i),
                                _mm256_add_pd(a1_i, b1r),
                                _mm256_add_pd(a1_r, b1i),
                                _mm256_sub_pd(a1_i, b1r),
                            )
                        } else {
                            (
                                _mm256_add_pd(a1_r, b1i),
                                _mm256_sub_pd(a1_i, b1r),
                                _mm256_sub_pd(a1_r, b1i),
                                _mm256_add_pd(a1_i, b1r),
                            )
                        };
                        st(dst_re, out_base + p, _mm256_add_pd(a0r, b0r));
                        st(dst_im, out_base + p, _mm256_add_pd(a0i, b0i));
                        st(dst_re, out_base + m + p, y1r);
                        st(dst_im, out_base + m + p, y1i);
                        st(dst_re, out_base + 2 * m + p, _mm256_sub_pd(a0r, b0r));
                        st(dst_im, out_base + 2 * m + p, _mm256_sub_pd(a0i, b0i));
                        st(dst_re, out_base + 3 * m + p, y3r);
                        st(dst_im, out_base + 3 * m + p, y3i);
                    }
                }
            }
            5 => {
                let c1 = _mm256_set1_pd(0.30901699437494742410229341718282);
                let c2 = _mm256_set1_pd(-0.80901699437494742410229341718282);
                let s1 = _mm256_set1_pd(sign * 0.95105651629515357211643933337938);
                let s2 = _mm256_set1_pd(sign * 0.58778525229247312916870595463907);
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let i0 = in_base + p;
                        let i1 = i0 + qm;
                        let i2 = i1 + qm;
                        let i3 = i2 + qm;
                        let i4 = i3 + qm;
                        let x0r = ld(src_re, i0);
                        let x0i = ld(src_im, i0);
                        let a1r = ld(src_re, i1);
                        let a1i = ld(src_im, i1);
                        let a2r = ld(src_re, i2);
                        let a2i = ld(src_im, i2);
                        let a3r = ld(src_re, i3);
                        let a3i = ld(src_im, i3);
                        let a4r = ld(src_re, i4);
                        let a4i = ld(src_im, i4);
                        let (x1r, x1i, x2r, x2i, x3r, x3i, x4r, x4i) = if m > 1 {
                            let b = p * 4;
                            let (r1, i1_) = cmul(
                                a1r,
                                a1i,
                                _mm256_set1_pd(st_info.tw_re[b]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b]),
                            );
                            let (r2, i2_) = cmul(
                                a2r,
                                a2i,
                                _mm256_set1_pd(st_info.tw_re[b + 1]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b + 1]),
                            );
                            let (r3, i3_) = cmul(
                                a3r,
                                a3i,
                                _mm256_set1_pd(st_info.tw_re[b + 2]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b + 2]),
                            );
                            let (r4, i4_) = cmul(
                                a4r,
                                a4i,
                                _mm256_set1_pd(st_info.tw_re[b + 3]),
                                _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b + 3]),
                            );
                            (r1, i1_, r2, i2_, r3, i3_, r4, i4_)
                        } else {
                            (a1r, a1i, a2r, a2i, a3r, a3i, a4r, a4i)
                        };
                        let t1r = _mm256_add_pd(x1r, x4r);
                        let t1i = _mm256_add_pd(x1i, x4i);
                        let t2r = _mm256_add_pd(x2r, x3r);
                        let t2i = _mm256_add_pd(x2i, x3i);
                        let d1r = _mm256_sub_pd(x1r, x4r);
                        let d1i = _mm256_sub_pd(x1i, x4i);
                        let d2r = _mm256_sub_pd(x2r, x3r);
                        let d2i = _mm256_sub_pd(x2i, x3i);

                        let r1r = _mm256_fmadd_pd(c2, t2r, _mm256_fmadd_pd(c1, t1r, x0r));
                        let r1i = _mm256_fmadd_pd(c2, t2i, _mm256_fmadd_pd(c1, t1i, x0i));
                        let i1r = _mm256_fmadd_pd(s2, d2r, _mm256_mul_pd(s1, d1r));
                        let i1i = _mm256_fmadd_pd(s2, d2i, _mm256_mul_pd(s1, d1i));

                        let r2r = _mm256_fmadd_pd(c1, t2r, _mm256_fmadd_pd(c2, t1r, x0r));
                        let r2i = _mm256_fmadd_pd(c1, t2i, _mm256_fmadd_pd(c2, t1i, x0i));
                        let i2r = _mm256_fmsub_pd(s2, d1r, _mm256_mul_pd(s1, d2r));
                        let i2i = _mm256_fmsub_pd(s2, d1i, _mm256_mul_pd(s1, d2i));

                        st(dst_re, out_base + p, _mm256_add_pd(x0r, _mm256_add_pd(t1r, t2r)));
                        st(dst_im, out_base + p, _mm256_add_pd(x0i, _mm256_add_pd(t1i, t2i)));
                        st(dst_re, out_base + m + p, _mm256_sub_pd(r1r, i1i));
                        st(dst_im, out_base + m + p, _mm256_add_pd(r1i, i1r));
                        st(dst_re, out_base + 2 * m + p, _mm256_sub_pd(r2r, i2i));
                        st(dst_im, out_base + 2 * m + p, _mm256_add_pd(r2i, i2r));
                        st(dst_re, out_base + 3 * m + p, _mm256_add_pd(r2r, i2i));
                        st(dst_im, out_base + 3 * m + p, _mm256_sub_pd(r2i, i2r));
                        st(dst_re, out_base + 4 * m + p, _mm256_add_pd(r1r, i1i));
                        st(dst_im, out_base + 4 * m + p, _mm256_sub_pd(r1i, i1r));
                    }
                }
            }
            _ => {
                let h = (r - 1) / 2;
                let z = _mm256_setzero_pd();
                let mut tr = [z; 18];
                let mut ti = [z; 18];
                let mut dr = [z; 18];
                let mut di = [z; 18];
                let sign_v = _mm256_set1_pd(sign);
                for j in 0..q {
                    let in_base = j * m;
                    let out_base = j * rm;
                    for p in 0..m {
                        let tw_off = p * (r - 1);
                        let x0r = ld(src_re, in_base + p);
                        let x0i = ld(src_im, in_base + p);
                        let mut sum_tr = x0r;
                        let mut sum_ti = x0i;
                        for u in 1..=h {
                            let ia = in_base + u * qm + p;
                            let ib = in_base + (r - u) * qm + p;
                            let (ar, ai) = if m > 1 {
                                let b = tw_off + u - 1;
                                cmul(
                                    ld(src_re, ia),
                                    ld(src_im, ia),
                                    _mm256_set1_pd(st_info.tw_re[b]),
                                    _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b]),
                                )
                            } else {
                                (ld(src_re, ia), ld(src_im, ia))
                            };
                            let (br, bi) = if m > 1 {
                                let b = tw_off + (r - u) - 1;
                                cmul(
                                    ld(src_re, ib),
                                    ld(src_im, ib),
                                    _mm256_set1_pd(st_info.tw_re[b]),
                                    _mm256_set1_pd(tw_sign * st_info.tw_im_fwd[b]),
                                )
                            } else {
                                (ld(src_re, ib), ld(src_im, ib))
                            };
                            let t_r = _mm256_add_pd(ar, br);
                            let t_i = _mm256_add_pd(ai, bi);
                            tr[u - 1] = t_r;
                            ti[u - 1] = t_i;
                            dr[u - 1] = _mm256_sub_pd(ar, br);
                            di[u - 1] = _mm256_sub_pd(ai, bi);
                            sum_tr = _mm256_add_pd(sum_tr, t_r);
                            sum_ti = _mm256_add_pd(sum_ti, t_i);
                        }
                        st(dst_re, out_base + p, sum_tr);
                        st(dst_im, out_base + p, sum_ti);
                        for k in 1..=h {
                            let row = (k - 1) * h;
                            let mut rr = x0r;
                            let mut ri = x0i;
                            let mut ir = z;
                            let mut ii = z;
                            for u in 0..h {
                                let c = _mm256_set1_pd(st_info.prime_cos[row + u]);
                                let s = _mm256_mul_pd(sign_v, _mm256_set1_pd(st_info.prime_sin[row + u]));
                                rr = _mm256_fmadd_pd(c, tr[u], rr);
                                ri = _mm256_fmadd_pd(c, ti[u], ri);
                                ir = _mm256_fmadd_pd(s, dr[u], ir);
                                ii = _mm256_fmadd_pd(s, di[u], ii);
                            }
                            st(dst_re, out_base + k * m + p, _mm256_sub_pd(rr, ii));
                            st(dst_im, out_base + k * m + p, _mm256_add_pd(ri, ir));
                            st(dst_re, out_base + (r - k) * m + p, _mm256_add_pd(rr, ii));
                            st(dst_im, out_base + (r - k) * m + p, _mm256_sub_pd(ri, ir));
                        }
                    }
                }
            }
        }
        in_buf = !in_buf;
    }

    if !in_buf {
        re[..n].copy_from_slice(&s_re[..n]);
        im[..n].copy_from_slice(&s_im[..n]);
    }
}

// ============================================================================
// AVX2+FMA helpers: 8x8 f32 transpose and high-precision f64 ln()
// ============================================================================

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn transpose_8x8_ps(r: [__m256; 8]) -> [__m256; 8] {
    let t0 = _mm256_unpacklo_ps(r[0], r[1]);
    let t1 = _mm256_unpackhi_ps(r[0], r[1]);
    let t2 = _mm256_unpacklo_ps(r[2], r[3]);
    let t3 = _mm256_unpackhi_ps(r[2], r[3]);
    let t4 = _mm256_unpacklo_ps(r[4], r[5]);
    let t5 = _mm256_unpackhi_ps(r[4], r[5]);
    let t6 = _mm256_unpacklo_ps(r[6], r[7]);
    let t7 = _mm256_unpackhi_ps(r[6], r[7]);

    let tt0 = _mm256_shuffle_ps(t0, t2, 0x44);
    let tt1 = _mm256_shuffle_ps(t0, t2, 0xEE);
    let tt2 = _mm256_shuffle_ps(t1, t3, 0x44);
    let tt3 = _mm256_shuffle_ps(t1, t3, 0xEE);
    let tt4 = _mm256_shuffle_ps(t4, t6, 0x44);
    let tt5 = _mm256_shuffle_ps(t4, t6, 0xEE);
    let tt6 = _mm256_shuffle_ps(t5, t7, 0x44);
    let tt7 = _mm256_shuffle_ps(t5, t7, 0xEE);

    [
        _mm256_permute2f128_ps(tt0, tt4, 0x20),
        _mm256_permute2f128_ps(tt1, tt5, 0x20),
        _mm256_permute2f128_ps(tt2, tt6, 0x20),
        _mm256_permute2f128_ps(tt3, tt7, 0x20),
        _mm256_permute2f128_ps(tt0, tt4, 0x31),
        _mm256_permute2f128_ps(tt1, tt5, 0x31),
        _mm256_permute2f128_ps(tt2, tt6, 0x31),
        _mm256_permute2f128_ps(tt3, tt7, 0x31),
    ]
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn avx2_ln_pd(x: __m256d) -> __m256d {
    let xi = _mm256_castpd_si256(x);
    let exp_bits = _mm256_srli_epi64(xi, 52);
    let magic = _mm256_or_si256(exp_bits, _mm256_set1_epi64x(0x4330_0000_0000_0000));
    let mut e = _mm256_sub_pd(
        _mm256_castsi256_pd(magic),
        _mm256_set1_pd(4503599627370496.0 + 1023.0),
    );

    let mant_mask = _mm256_set1_epi64x(0x000F_FFFF_FFFF_FFFFu64 as i64);
    let one_bits = _mm256_set1_epi64x(0x3FF0_0000_0000_0000u64 as i64);
    let mut m = _mm256_castsi256_pd(_mm256_or_si256(_mm256_and_si256(xi, mant_mask), one_bits));

    let sqrt2 = _mm256_set1_pd(std::f64::consts::SQRT_2);
    let mask = _mm256_cmp_pd(m, sqrt2, _CMP_GT_OQ);
    m = _mm256_blendv_pd(m, _mm256_mul_pd(m, _mm256_set1_pd(0.5)), mask);
    e = _mm256_blendv_pd(e, _mm256_add_pd(e, _mm256_set1_pd(1.0)), mask);

    let one = _mm256_set1_pd(1.0);
    let u = _mm256_div_pd(_mm256_sub_pd(m, one), _mm256_add_pd(m, one));
    let u2 = _mm256_mul_pd(u, u);

    let mut p = _mm256_set1_pd(1.0 / 15.0);
    p = _mm256_fmadd_pd(p, u2, _mm256_set1_pd(1.0 / 13.0));
    p = _mm256_fmadd_pd(p, u2, _mm256_set1_pd(1.0 / 11.0));
    p = _mm256_fmadd_pd(p, u2, _mm256_set1_pd(1.0 / 9.0));
    p = _mm256_fmadd_pd(p, u2, _mm256_set1_pd(1.0 / 7.0));
    p = _mm256_fmadd_pd(p, u2, _mm256_set1_pd(1.0 / 5.0));
    p = _mm256_fmadd_pd(p, u2, _mm256_set1_pd(1.0 / 3.0));
    p = _mm256_fmadd_pd(p, u2, one);

    let ln_m = _mm256_mul_pd(_mm256_add_pd(u, u), p);
    _mm256_fmadd_pd(e, _mm256_set1_pd(std::f64::consts::LN_2), ln_m)
}

// ============================================================================
// MDX-Net Plans (Hann periodic window + COLA + RFFT/IRFFT 7680)
// ============================================================================

struct MdxTables {
    hann_even: Vec<f32>,
    hann_odd: Vec<f32>,
    cola_inv: Vec<f32>,
    cfft_half: Arc<CfftPlan32>, // M = 3840
    unpack_re: Vec<f32>,
    unpack_im: Vec<f32>,
}

fn mdx_tables() -> &'static MdxTables {
    static TABLES: OnceLock<MdxTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut hann = Vec::with_capacity(MDX_N_FFT);
        for n in 0..MDX_N_FFT {
            let w = 0.5 * (1.0 - (2.0 * PI * (n as f64) / (MDX_N_FFT as f64)).cos());
            hann.push(w as f32);
        }
        let half = MDX_N_FFT / 2; // 3840
        let mut hann_even = Vec::with_capacity(half);
        let mut hann_odd = Vec::with_capacity(half);
        for k in 0..half {
            hann_even.push(hann[2 * k]);
            hann_odd.push(hann[2 * k + 1]);
        }
        let mut cola_sum = vec![0.0f32; MDX_PADDED_LEN];
        for t in 0..MDX_DIM_T {
            let s = t * MDX_HOP;
            for j in 0..MDX_N_FFT {
                let w = hann[j];
                cola_sum[s + j] += w * w;
            }
        }
        let cola_inv: Vec<f32> = cola_sum
            .into_iter()
            .map(|v| if v > 1e-8 { 1.0 / v } else { 1.0 })
            .collect();

        let cfft_half = CfftPlan32::new(half);
        let mut unpack_re = Vec::with_capacity(half / 2 + 1);
        let mut unpack_im = Vec::with_capacity(half / 2 + 1);
        for k in 0..=half / 2 {
            let theta = PI * (k as f64) / (half as f64);
            let (s, c) = theta.sin_cos();
            unpack_re.push((-s) as f32);
            unpack_im.push((-c) as f32);
        }
        MdxTables {
            hann_even,
            hann_odd,
            cola_inv,
            cfft_half,
            unpack_re,
            unpack_im,
        }
    })
}

struct MdxWorkerScratch {
    re: Vec<Aligned8F32>,
    im: Vec<Aligned8F32>,
    s_re: Vec<Aligned8F32>,
    s_im: Vec<Aligned8F32>,
    /// Tile scratch `[MDX_DIM_F * 64]` or `[64 * MDX_DIM_F]` for cache-friendly transpose
    tile_re: Vec<f32>,
    tile_im: Vec<f32>,
}

impl MdxWorkerScratch {
    fn new(half: usize, s_len: usize) -> Self {
        Self {
            re: vec![Aligned8F32::default(); half],
            im: vec![Aligned8F32::default(); half],
            s_re: vec![Aligned8F32::default(); s_len],
            s_im: vec![Aligned8F32::default(); s_len],
            tile_re: vec![0.0f32; 64 * MDX_DIM_F],
            tile_im: vec![0.0f32; 64 * MDX_DIM_F],
        }
    }
}

struct MdxCallScratch {
    padded: Vec<f32>,
    workers: Vec<MdxWorkerScratch>,
    ola_bufs: Vec<Vec<f32>>,
    spec_tr: Vec<f32>,
}

thread_local! {
    static MDX_CALL_SCRATCH: RefCell<Option<MdxCallScratch>> = const { RefCell::new(None) };
}

fn with_mdx_scratch<R>(n_workers: usize, f: impl FnOnce(&mut MdxCallScratch) -> R) -> R {
    let tbl = mdx_tables();
    let half = MDX_N_FFT / 2;
    let s_len = tbl.cfft_half.scratch_len();
    MDX_CALL_SCRATCH.with(|cell| {
        let mut opt = cell.borrow_mut();
        let sc = opt.get_or_insert_with(|| MdxCallScratch {
            padded: vec![0.0f32; 2 * MDX_PADDED_LEN],
            workers: Vec::new(),
            ola_bufs: Vec::new(),
            spec_tr: vec![0.0f32; 4 * MDX_DIM_T * MDX_DIM_F],
        });
        while sc.workers.len() < n_workers {
            sc.workers.push(MdxWorkerScratch::new(half, s_len));
        }
        while sc.ola_bufs.len() < n_workers {
            sc.ola_bufs.push(vec![0.0f32; MDX_PADDED_LEN]);
        }
        f(sc)
    })
}

/// Computes MDX-Net STFT matching `mdx_separator.stft_mdx`:
/// - `chunk`: contiguous `(2, 261120)` row-major `f32`
/// - `out`: contiguous `(1, 4, 3072, 256)` row-major `f32`
pub fn mdx_stft_f32(chunk: &[f32], out: &mut [f32]) -> Result<(), &'static str> {
    if chunk.len() != 2 * MDX_CHUNK_SIZE {
        return Err("mdx_stft_f32: expected 2 * 261120 input samples");
    }
    if out.len() != 4 * MDX_DIM_F * MDX_DIM_T {
        return Err("mdx_stft_f32: expected 4 * 3072 * 256 output floats");
    }

    let tbl = mdx_tables();
    let half = MDX_N_FFT / 2; // 3840
    let plane_stride = MDX_DIM_F * MDX_DIM_T;
    // 2 channels * 4 blocks of 64 frames = 8 tasks; use up to 4 threads
    let n_workers = worker_threads(4);

    with_mdx_scratch(n_workers, |sc| {
        for ch in 0..2 {
            let src = &chunk[ch * MDX_CHUNK_SIZE..(ch + 1) * MDX_CHUNK_SIZE];
            let pad = &mut sc.padded[ch * MDX_PADDED_LEN..(ch + 1) * MDX_PADDED_LEN];
            for k in 0..MDX_TRIM {
                pad[k] = src[MDX_TRIM - k];
            }
            pad[MDX_TRIM..MDX_TRIM + MDX_CHUNK_SIZE].copy_from_slice(src);
            for k in 0..MDX_TRIM {
                pad[MDX_TRIM + MDX_CHUNK_SIZE + k] = src[MDX_CHUNK_SIZE - 2 - k];
            }
        }

        let padded_ref = &sc.padded[..];
        let spec_tr = &mut sc.spec_tr[..];
        let tr_plane_stride = MDX_DIM_T * MDX_DIM_F;
        // Split spec_tr into 4 planes: L_re, L_im, R_re, R_im, each (256, 3072)
        let (tr_l, tr_r) = spec_tr.split_at_mut(2 * tr_plane_stride);
        let (tr_l_re, tr_l_im) = tr_l.split_at_mut(tr_plane_stride);
        let (tr_r_re, tr_r_im) = tr_r.split_at_mut(tr_plane_stride);

        // Process 2 channels x 4 segments of 64 frames = 8 segments across workers
        // Actually split workers across 2 channels (or 4 workers: 64 frames/worker per channel)
        let use_avx2 = cpu_has_avx2_fma();
        for ch in 0..2 {
            let pad = &padded_ref[ch * MDX_PADDED_LEN..(ch + 1) * MDX_PADDED_LEN];
            let (dst_tr_re, dst_tr_im) = if ch == 0 {
                (&mut *tr_l_re, &mut *tr_l_im)
            } else {
                (&mut *tr_r_re, &mut *tr_r_im)
            };

            let frames_per_w = (MDX_DIM_T / n_workers / 8).max(1) * 8;
            std::thread::scope(|scope| {
                let mut re_rest = dst_tr_re;
                let mut im_rest = dst_tr_im;
                let mut t_start = 0usize;
                for (w_idx, ws) in sc.workers[..n_workers].iter_mut().enumerate() {
                    let t_count = if w_idx + 1 == n_workers {
                        MDX_DIM_T - t_start
                    } else {
                        frames_per_w.min(MDX_DIM_T - t_start)
                    };
                    let (w_re, next_re) = re_rest.split_at_mut(t_count * MDX_DIM_F);
                    let (w_im, next_im) = im_rest.split_at_mut(t_count * MDX_DIM_F);
                    re_rest = next_re;
                    im_rest = next_im;
                    let ts = t_start;
                    t_start += t_count;
                    scope.spawn(move || {
                        stft_worker(tbl, pad, ts, t_count, half, ws, w_re, w_im, use_avx2);
                    });
                }
            });
        }

        // Cache-friendly transpose of each plane (256, 3072) -> out (3072, 256)
        let (out_l, out_r) = out.split_at_mut(2 * plane_stride);
        let (out_l_re, out_l_im) = out_l.split_at_mut(plane_stride);
        let (out_r_re, out_r_im) = out_r.split_at_mut(plane_stride);
        std::thread::scope(|scope| {
            scope.spawn(|| transpose_256_3072_to_3072_256(tr_l_re, out_l_re, use_avx2));
            scope.spawn(|| transpose_256_3072_to_3072_256(tr_l_im, out_l_im, use_avx2));
            scope.spawn(|| transpose_256_3072_to_3072_256(tr_r_re, out_r_re, use_avx2));
            transpose_256_3072_to_3072_256(tr_r_im, out_r_im, use_avx2);
        });
    });

    Ok(())
}

fn stft_worker(
    tbl: &MdxTables,
    pad: &[f32],
    t_start: usize,
    t_count: usize,
    half: usize,
    ws: &mut MdxWorkerScratch,
    out_tr_re: &mut [f32], // [t_count, MDX_DIM_F]
    out_tr_im: &mut [f32], // [t_count, MDX_DIM_F]
    use_avx2: bool,
) {
    let n_batches = t_count / 8;
    for b in 0..n_batches {
        let t0 = t_start + b * 8;
        if use_avx2 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            unsafe {
                stft_pack_avx2(tbl, pad, t0, half, &mut ws.re, &mut ws.im);
            }
        } else {
            for k in 0..half {
                let w_e = tbl.hann_even[k];
                let w_o = tbl.hann_odd[k];
                let mut r8 = [0.0f32; 8];
                let mut i8 = [0.0f32; 8];
                for lane in 0..8 {
                    let s_idx = (t0 + lane) * MDX_HOP + 2 * k;
                    r8[lane] = pad[s_idx] * w_e;
                    i8[lane] = pad[s_idx + 1] * w_o;
                }
                ws.re[k] = Aligned8F32(r8);
                ws.im[k] = Aligned8F32(i8);
            }
        }

        tbl.cfft_half
            .run_batch8(&mut ws.re, &mut ws.im, &mut ws.s_re, &mut ws.s_im, false);

        // Unpack into ws.tile_re/im [MDX_DIM_F, 8] -> wait: writing [8, MDX_DIM_F] directly
        // is contiguous per frame, OR write [MDX_DIM_F, 8] (only 98 KB, L2-resident!) and
        // 8x8 transpose into out_tr_re/im [8, MDX_DIM_F]!
        // Actually writing 8 rows sequentially via 8x8 transpose of [MDX_DIM_F, 8] -> [8, MDX_DIM_F]
        // means BOTH unpack AND out_tr writes are 100% vector!
        let dst_re = &mut out_tr_re[b * 8 * MDX_DIM_F..(b + 1) * 8 * MDX_DIM_F];
        let dst_im = &mut out_tr_im[b * 8 * MDX_DIM_F..(b + 1) * 8 * MDX_DIM_F];
        let tile_re = &mut ws.tile_re[..MDX_DIM_F * 8];
        let tile_im = &mut ws.tile_im[..MDX_DIM_F * 8];

        if use_avx2 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            unsafe {
                stft_unpack_avx2(tbl, half, &ws.re, &ws.im, tile_re, tile_im);
                transpose_k8_to_8k_avx2(tile_re, dst_re, MDX_DIM_F);
                transpose_k8_to_8k_avx2(tile_im, dst_im, MDX_DIM_F);
            }
        } else {
            for lane in 0..8 {
                let b_off = lane * MDX_DIM_F;
                dst_re[b_off] = ws.re[0].0[lane] + ws.im[0].0[lane];
                dst_im[b_off] = 0.0;
            }
            for k in 1..=(half / 2) {
                let mk = half - k;
                let twr = tbl.unpack_re[k];
                let twi = tbl.unpack_im[k];
                for lane in 0..8 {
                    let ar = ws.re[k].0[lane];
                    let ai = ws.im[k].0[lane];
                    let br = ws.re[mk].0[lane];
                    let bi = -ws.im[mk].0[lane];
                    let pr = 0.5 * (ar + br);
                    let pi_ = 0.5 * (ai + bi);
                    let qr = 0.5 * (ar - br);
                    let qi = 0.5 * (ai - bi);
                    let tr = qr * twr - qi * twi;
                    let ti = qr * twi + qi * twr;
                    let b_off = lane * MDX_DIM_F;
                    dst_re[b_off + k] = pr + tr;
                    dst_im[b_off + k] = pi_ + ti;
                    if mk < MDX_DIM_F && mk != k {
                        dst_re[b_off + mk] = pr - tr;
                        dst_im[b_off + mk] = -(pi_ - ti);
                    }
                }
            }
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn stft_pack_avx2(
    tbl: &MdxTables,
    pad: &[f32],
    t0: usize,
    half: usize,
    re: &mut [Aligned8F32],
    im: &mut [Aligned8F32],
) {
    let p_ptr = pad.as_ptr();
    let f0 = p_ptr.add(t0 * MDX_HOP);
    let f1 = p_ptr.add((t0 + 1) * MDX_HOP);
    let f2 = p_ptr.add((t0 + 2) * MDX_HOP);
    let f3 = p_ptr.add((t0 + 3) * MDX_HOP);
    let f4 = p_ptr.add((t0 + 4) * MDX_HOP);
    let f5 = p_ptr.add((t0 + 5) * MDX_HOP);
    let f6 = p_ptr.add((t0 + 6) * MDX_HOP);
    let f7 = p_ptr.add((t0 + 7) * MDX_HOP);

    // 4 complex points (8 floats) per step -> 3840 / 4 = 960 iterations
    let mut k = 0usize;
    while k < half {
        let j = k * 2;
        let r = [
            _mm256_loadu_ps(f0.add(j)),
            _mm256_loadu_ps(f1.add(j)),
            _mm256_loadu_ps(f2.add(j)),
            _mm256_loadu_ps(f3.add(j)),
            _mm256_loadu_ps(f4.add(j)),
            _mm256_loadu_ps(f5.add(j)),
            _mm256_loadu_ps(f6.add(j)),
            _mm256_loadu_ps(f7.add(j)),
        ];
        let tr = transpose_8x8_ps(r);
        for d in 0..4 {
            let we = _mm256_set1_ps(tbl.hann_even[k + d]);
            let wo = _mm256_set1_ps(tbl.hann_odd[k + d]);
            _mm256_store_ps(
                re.as_mut_ptr().add(k + d) as *mut f32,
                _mm256_mul_ps(tr[2 * d], we),
            );
            _mm256_store_ps(
                im.as_mut_ptr().add(k + d) as *mut f32,
                _mm256_mul_ps(tr[2 * d + 1], wo),
            );
        }
        k += 4;
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn stft_unpack_avx2(
    tbl: &MdxTables,
    half: usize,
    re: &[Aligned8F32],
    im: &[Aligned8F32],
    tile_re: &mut [f32], // [MDX_DIM_F * 8]
    tile_im: &mut [f32], // [MDX_DIM_F * 8]
) {
    let half_v = _mm256_set1_ps(0.5f32);
    let zero = _mm256_setzero_ps();
    let z0r = _mm256_load_ps(re.as_ptr() as *const f32);
    let z0i = _mm256_load_ps(im.as_ptr() as *const f32);
    _mm256_storeu_ps(tile_re.as_mut_ptr(), _mm256_add_ps(z0r, z0i));
    _mm256_storeu_ps(tile_im.as_mut_ptr(), zero);

    for k in 1..=(half / 2) {
        let mk = half - k;
        let twr = _mm256_set1_ps(tbl.unpack_re[k]);
        let twi = _mm256_set1_ps(tbl.unpack_im[k]);
        let ar = _mm256_load_ps(re.as_ptr().add(k) as *const f32);
        let ai = _mm256_load_ps(im.as_ptr().add(k) as *const f32);
        let br = _mm256_load_ps(re.as_ptr().add(mk) as *const f32);
        let bi = _mm256_sub_ps(zero, _mm256_load_ps(im.as_ptr().add(mk) as *const f32));
        let pr = _mm256_mul_ps(half_v, _mm256_add_ps(ar, br));
        let pi_ = _mm256_mul_ps(half_v, _mm256_add_ps(ai, bi));
        let qr = _mm256_mul_ps(half_v, _mm256_sub_ps(ar, br));
        let qi = _mm256_mul_ps(half_v, _mm256_sub_ps(ai, bi));
        let tr = _mm256_fmsub_ps(qr, twr, _mm256_mul_ps(qi, twi));
        let ti = _mm256_fmadd_ps(qr, twi, _mm256_mul_ps(qi, twr));
        _mm256_storeu_ps(tile_re.as_mut_ptr().add(k * 8), _mm256_add_ps(pr, tr));
        _mm256_storeu_ps(tile_im.as_mut_ptr().add(k * 8), _mm256_add_ps(pi_, ti));
        if mk < MDX_DIM_F && mk != k {
            _mm256_storeu_ps(tile_re.as_mut_ptr().add(mk * 8), _mm256_sub_ps(pr, tr));
            _mm256_storeu_ps(tile_im.as_mut_ptr().add(mk * 8), _mm256_sub_ps(ti, pi_));
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn transpose_k8_to_8k_avx2(src: &[f32], dst: &mut [f32], k_len: usize) {
    // src is [k_len, 8], dst is [8, k_len] (k_len = 3072, multiple of 8)
    let sp = src.as_ptr();
    let dp = dst.as_mut_ptr();
    let mut k = 0usize;
    while k + 8 <= k_len {
        let r = [
            _mm256_loadu_ps(sp.add(k * 8)),
            _mm256_loadu_ps(sp.add((k + 1) * 8)),
            _mm256_loadu_ps(sp.add((k + 2) * 8)),
            _mm256_loadu_ps(sp.add((k + 3) * 8)),
            _mm256_loadu_ps(sp.add((k + 4) * 8)),
            _mm256_loadu_ps(sp.add((k + 5) * 8)),
            _mm256_loadu_ps(sp.add((k + 6) * 8)),
            _mm256_loadu_ps(sp.add((k + 7) * 8)),
        ];
        let tr = transpose_8x8_ps(r);
        for lane in 0..8 {
            _mm256_storeu_ps(dp.add(lane * k_len + k), tr[lane]);
        }
        k += 8;
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn transpose_256_3072_to_3072_256_avx2(src: &[f32], dst: &mut [f32]) {
    let sp = src.as_ptr();
    let dp = dst.as_mut_ptr();
    let mut t = 0usize;
    while t < MDX_DIM_T {
        let mut f = 0usize;
        while f < MDX_DIM_F {
            let r = [
                _mm256_loadu_ps(sp.add(t * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 1) * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 2) * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 3) * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 4) * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 5) * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 6) * MDX_DIM_F + f)),
                _mm256_loadu_ps(sp.add((t + 7) * MDX_DIM_F + f)),
            ];
            let tr = transpose_8x8_ps(r);
            for row in 0..8 {
                _mm256_storeu_ps(dp.add((f + row) * MDX_DIM_T + t), tr[row]);
            }
            f += 8;
        }
        t += 8;
    }
}

fn transpose_256_3072_to_3072_256(src: &[f32], dst: &mut [f32], use_avx2: bool) {
    if use_avx2 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        unsafe {
            transpose_256_3072_to_3072_256_avx2(src, dst);
            return;
        }
    }
    for t in 0..MDX_DIM_T {
        for f in 0..MDX_DIM_F {
            dst[f * MDX_DIM_T + t] = src[t * MDX_DIM_F + f];
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn transpose_3072_256_to_256_3072_avx2(src: &[f32], dst: &mut [f32]) {
    let sp = src.as_ptr();
    let dp = dst.as_mut_ptr();
    let mut f = 0usize;
    while f < MDX_DIM_F {
        let mut t = 0usize;
        while t < MDX_DIM_T {
            let r = [
                _mm256_loadu_ps(sp.add(f * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 1) * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 2) * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 3) * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 4) * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 5) * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 6) * MDX_DIM_T + t)),
                _mm256_loadu_ps(sp.add((f + 7) * MDX_DIM_T + t)),
            ];
            let tr = transpose_8x8_ps(r);
            for row in 0..8 {
                _mm256_storeu_ps(dp.add((t + row) * MDX_DIM_F + f), tr[row]);
            }
            t += 8;
        }
        f += 8;
    }
}

fn transpose_3072_256_to_256_3072(src: &[f32], dst: &mut [f32], use_avx2: bool) {
    if use_avx2 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        unsafe {
            transpose_3072_256_to_256_3072_avx2(src, dst);
            return;
        }
    }
    for f in 0..MDX_DIM_F {
        for t in 0..MDX_DIM_T {
            dst[t * MDX_DIM_F + f] = src[f * MDX_DIM_T + t];
        }
    }
}

/// Computes MDX-Net iSTFT matching `mdx_separator.istft_mdx`:
/// - `spec`: contiguous `(1, 4, 3072, 256)` row-major `f32`
/// - `out`: contiguous `(2, 261120)` row-major `f32`
pub fn mdx_istft_f32(spec: &[f32], out: &mut [f32]) -> Result<(), &'static str> {
    if spec.len() != 4 * MDX_DIM_F * MDX_DIM_T {
        return Err("mdx_istft_f32: expected 4 * 3072 * 256 input floats");
    }
    if out.len() != 2 * MDX_CHUNK_SIZE {
        return Err("mdx_istft_f32: expected 2 * 261120 output samples");
    }

    let tbl = mdx_tables();
    let half = MDX_N_FFT / 2; // 3840
    let plane_stride = MDX_DIM_F * MDX_DIM_T;
    let n_workers = worker_threads(4);
    let use_avx2 = cpu_has_avx2_fma();

    with_mdx_scratch(n_workers, |sc| {
        let spec_tr = &mut sc.spec_tr[..];
        let (tr_l, tr_r) = spec_tr.split_at_mut(2 * plane_stride);
        let (tr_l_re, tr_l_im) = tr_l.split_at_mut(plane_stride);
        let (tr_r_re, tr_r_im) = tr_r.split_at_mut(plane_stride);

        let (in_l, in_r) = spec.split_at(2 * plane_stride);
        let (in_l_re, in_l_im) = in_l.split_at(plane_stride);
        let (in_r_re, in_r_im) = in_r.split_at(plane_stride);

        std::thread::scope(|scope| {
            scope.spawn(|| transpose_3072_256_to_256_3072(in_l_re, tr_l_re, use_avx2));
            scope.spawn(|| transpose_3072_256_to_256_3072(in_l_im, tr_l_im, use_avx2));
            scope.spawn(|| transpose_3072_256_to_256_3072(in_r_re, tr_r_re, use_avx2));
            transpose_3072_256_to_256_3072(in_r_im, tr_r_im, use_avx2);
        });

        for ch in 0..2 {
            let (src_tr_re, src_tr_im) = if ch == 0 {
                (&*tr_l_re, &*tr_l_im)
            } else {
                (&*tr_r_re, &*tr_r_im)
            };

            let frames_per_w = (MDX_DIM_T / n_workers / 8).max(1) * 8;
            std::thread::scope(|scope| {
                let mut t_start = 0usize;
                for (w_idx, (ws, buf)) in sc.workers[..n_workers]
                    .iter_mut()
                    .zip(sc.ola_bufs[..n_workers].iter_mut())
                    .enumerate()
                {
                    let t_count = if w_idx + 1 == n_workers {
                        MDX_DIM_T - t_start
                    } else {
                        frames_per_w.min(MDX_DIM_T - t_start)
                    };
                    let ts = t_start;
                    t_start += t_count;
                    scope.spawn(move || {
                        istft_worker(
                            tbl,
                            src_tr_re,
                            src_tr_im,
                            ts,
                            t_count,
                            half,
                            ws,
                            buf,
                            use_avx2,
                        );
                    });
                }
            });

            let out_ch = &mut out[ch * MDX_CHUNK_SIZE..(ch + 1) * MDX_CHUNK_SIZE];
            let ola_slice = &sc.ola_bufs[..n_workers];
            for i in 0..MDX_CHUNK_SIZE {
                let idx = MDX_TRIM + i;
                let mut sum = 0.0f32;
                for b in ola_slice {
                    sum += b[idx];
                }
                out_ch[i] = sum * tbl.cola_inv[idx];
            }
        }
    });

    Ok(())
}

fn istft_worker(
    tbl: &MdxTables,
    src_tr_re: &[f32],
    src_tr_im: &[f32],
    t_start: usize,
    t_count: usize,
    half: usize,
    ws: &mut MdxWorkerScratch,
    buf: &mut [f32],
    use_avx2: bool,
) {
    buf.fill(0.0);
    let inv_half = 1.0f32 / (half as f32);
    let n_batches = t_count / 8;

    for b in 0..n_batches {
        let t0 = t_start + b * 8;
        let b_re = &src_tr_re[t0 * MDX_DIM_F..(t0 + 8) * MDX_DIM_F];
        let b_im = &src_tr_im[t0 * MDX_DIM_F..(t0 + 8) * MDX_DIM_F];
        let tile_re = &mut ws.tile_re[..MDX_DIM_F * 8];
        let tile_im = &mut ws.tile_im[..MDX_DIM_F * 8];

        if use_avx2 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            unsafe {
                transpose_8k_to_k8_avx2(b_re, tile_re, MDX_DIM_F);
                transpose_8k_to_k8_avx2(b_im, tile_im, MDX_DIM_F);
                istft_pack_avx2(tbl, half, tile_re, tile_im, &mut ws.re, &mut ws.im);
            }
        } else {
            for lane in 0..8 {
                let x0r = b_re[lane * MDX_DIM_F];
                ws.re[0].0[lane] = 0.5 * x0r;
                ws.im[0].0[lane] = 0.5 * x0r;
            }
            for k in 1..=(half / 2) {
                let mk = half - k;
                let twr = tbl.unpack_re[k];
                let twi = -tbl.unpack_im[k];
                if mk < MDX_DIM_F {
                    for lane in 0..8 {
                        let base = lane * MDX_DIM_F;
                        let xkr = b_re[base + k];
                        let xki = b_im[base + k];
                        let xmkr = b_re[base + mk];
                        let xmki = -b_im[base + mk];
                        let er = 0.5 * (xkr + xmkr);
                        let ei = 0.5 * (xki + xmki);
                        let tr = 0.5 * (xkr - xmkr);
                        let ti = 0.5 * (xki - xmki);
                        let qr = tr * twr - ti * twi;
                        let qi = tr * twi + ti * twr;
                        ws.re[k].0[lane] = er + qr;
                        ws.im[k].0[lane] = ei + qi;
                        if mk != k {
                            ws.re[mk].0[lane] = er - qr;
                            ws.im[mk].0[lane] = -(ei - qi);
                        }
                    }
                } else {
                    for lane in 0..8 {
                        let base = lane * MDX_DIM_F;
                        let xkr = b_re[base + k];
                        let xki = b_im[base + k];
                        let er = 0.5 * xkr;
                        let ei = 0.5 * xki;
                        let qr = er * twr - ei * twi;
                        let qi = er * twi + ei * twr;
                        ws.re[k].0[lane] = er + qr;
                        ws.im[k].0[lane] = ei + qi;
                        ws.re[mk].0[lane] = er - qr;
                        ws.im[mk].0[lane] = -(ei - qi);
                    }
                }
            }
        }

        tbl.cfft_half
            .run_batch8(&mut ws.re, &mut ws.im, &mut ws.s_re, &mut ws.s_im, true);

        if use_avx2 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            unsafe {
                istft_ola_avx2(tbl, buf, t0, half, inv_half, &ws.re, &ws.im);
            }
        } else {
            for k in 0..half {
                let w_e = tbl.hann_even[k] * inv_half;
                let w_o = tbl.hann_odd[k] * inv_half;
                let r8 = ws.re[k].0;
                let i8 = ws.im[k].0;
                for lane in 0..8 {
                    let s_idx = (t0 + lane) * MDX_HOP + 2 * k;
                    buf[s_idx] += r8[lane] * w_e;
                    buf[s_idx + 1] += i8[lane] * w_o;
                }
            }
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn transpose_8k_to_k8_avx2(src: &[f32], dst: &mut [f32], k_len: usize) {
    let sp = src.as_ptr();
    let dp = dst.as_mut_ptr();
    let mut k = 0usize;
    while k + 8 <= k_len {
        let r = [
            _mm256_loadu_ps(sp.add(k)),
            _mm256_loadu_ps(sp.add(k_len + k)),
            _mm256_loadu_ps(sp.add(2 * k_len + k)),
            _mm256_loadu_ps(sp.add(3 * k_len + k)),
            _mm256_loadu_ps(sp.add(4 * k_len + k)),
            _mm256_loadu_ps(sp.add(5 * k_len + k)),
            _mm256_loadu_ps(sp.add(6 * k_len + k)),
            _mm256_loadu_ps(sp.add(7 * k_len + k)),
        ];
        let tr = transpose_8x8_ps(r);
        for row in 0..8 {
            _mm256_storeu_ps(dp.add((k + row) * 8), tr[row]);
        }
        k += 8;
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn istft_pack_avx2(
    tbl: &MdxTables,
    half: usize,
    tile_re: &[f32],
    tile_im: &[f32],
    re: &mut [Aligned8F32],
    im: &mut [Aligned8F32],
) {
    let half_v = _mm256_set1_ps(0.5f32);
    let zero = _mm256_setzero_ps();
    let x0r = _mm256_mul_ps(half_v, _mm256_loadu_ps(tile_re.as_ptr()));
    _mm256_store_ps(re.as_mut_ptr() as *mut f32, x0r);
    _mm256_store_ps(im.as_mut_ptr() as *mut f32, x0r);

    for k in 1..=(half / 2) {
        let mk = half - k;
        let twr = _mm256_set1_ps(tbl.unpack_re[k]);
        let twi = _mm256_set1_ps(-tbl.unpack_im[k]);
        let xkr = _mm256_loadu_ps(tile_re.as_ptr().add(k * 8));
        let xki = _mm256_loadu_ps(tile_im.as_ptr().add(k * 8));
        if mk < MDX_DIM_F {
            let xmkr = _mm256_loadu_ps(tile_re.as_ptr().add(mk * 8));
            let xmki = _mm256_sub_ps(zero, _mm256_loadu_ps(tile_im.as_ptr().add(mk * 8)));
            let er = _mm256_mul_ps(half_v, _mm256_add_ps(xkr, xmkr));
            let ei = _mm256_mul_ps(half_v, _mm256_add_ps(xki, xmki));
            let tr = _mm256_mul_ps(half_v, _mm256_sub_ps(xkr, xmkr));
            let ti = _mm256_mul_ps(half_v, _mm256_sub_ps(xki, xmki));
            let qr = _mm256_fmsub_ps(tr, twr, _mm256_mul_ps(ti, twi));
            let qi = _mm256_fmadd_ps(tr, twi, _mm256_mul_ps(ti, twr));
            _mm256_store_ps(re.as_mut_ptr().add(k) as *mut f32, _mm256_add_ps(er, qr));
            _mm256_store_ps(im.as_mut_ptr().add(k) as *mut f32, _mm256_add_ps(ei, qi));
            if mk != k {
                _mm256_store_ps(re.as_mut_ptr().add(mk) as *mut f32, _mm256_sub_ps(er, qr));
                _mm256_store_ps(im.as_mut_ptr().add(mk) as *mut f32, _mm256_sub_ps(qi, ei));
            }
        } else {
            let er = _mm256_mul_ps(half_v, xkr);
            let ei = _mm256_mul_ps(half_v, xki);
            let qr = _mm256_fmsub_ps(er, twr, _mm256_mul_ps(ei, twi));
            let qi = _mm256_fmadd_ps(er, twi, _mm256_mul_ps(ei, twr));
            _mm256_store_ps(re.as_mut_ptr().add(k) as *mut f32, _mm256_add_ps(er, qr));
            _mm256_store_ps(im.as_mut_ptr().add(k) as *mut f32, _mm256_add_ps(ei, qi));
            _mm256_store_ps(re.as_mut_ptr().add(mk) as *mut f32, _mm256_sub_ps(er, qr));
            _mm256_store_ps(im.as_mut_ptr().add(mk) as *mut f32, _mm256_sub_ps(qi, ei));
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn istft_ola_avx2(
    tbl: &MdxTables,
    buf: &mut [f32],
    t0: usize,
    half: usize,
    inv_half: f32,
    re: &[Aligned8F32],
    im: &[Aligned8F32],
) {
    let inv_v = _mm256_set1_ps(inv_half);
    let bp = buf.as_mut_ptr();
    let p0 = bp.add(t0 * MDX_HOP);
    let p1 = bp.add((t0 + 1) * MDX_HOP);
    let p2 = bp.add((t0 + 2) * MDX_HOP);
    let p3 = bp.add((t0 + 3) * MDX_HOP);
    let p4 = bp.add((t0 + 4) * MDX_HOP);
    let p5 = bp.add((t0 + 5) * MDX_HOP);
    let p6 = bp.add((t0 + 6) * MDX_HOP);
    let p7 = bp.add((t0 + 7) * MDX_HOP);

    // 4 complex points (8 floats) per step -> re[k..k+4], im[k..k+4]
    let mut k = 0usize;
    while k < half {
        let mut inter = [_mm256_setzero_ps(); 8];
        for d in 0..4 {
            let we = _mm256_mul_ps(inv_v, _mm256_set1_ps(tbl.hann_even[k + d]));
            let wo = _mm256_mul_ps(inv_v, _mm256_set1_ps(tbl.hann_odd[k + d]));
            inter[2 * d] = _mm256_mul_ps(_mm256_load_ps(re.as_ptr().add(k + d) as *const f32), we);
            inter[2 * d + 1] =
                _mm256_mul_ps(_mm256_load_ps(im.as_ptr().add(k + d) as *const f32), wo);
        }
        // Transpose [8_samples, 8_frames] -> [8_frames, 8_samples]
        let tr = transpose_8x8_ps(inter);
        let j = k * 2;
        _mm256_storeu_ps(p0.add(j), _mm256_add_ps(_mm256_loadu_ps(p0.add(j)), tr[0]));
        _mm256_storeu_ps(p1.add(j), _mm256_add_ps(_mm256_loadu_ps(p1.add(j)), tr[1]));
        _mm256_storeu_ps(p2.add(j), _mm256_add_ps(_mm256_loadu_ps(p2.add(j)), tr[2]));
        _mm256_storeu_ps(p3.add(j), _mm256_add_ps(_mm256_loadu_ps(p3.add(j)), tr[3]));
        _mm256_storeu_ps(p4.add(j), _mm256_add_ps(_mm256_loadu_ps(p4.add(j)), tr[4]));
        _mm256_storeu_ps(p5.add(j), _mm256_add_ps(_mm256_loadu_ps(p5.add(j)), tr[5]));
        _mm256_storeu_ps(p6.add(j), _mm256_add_ps(_mm256_loadu_ps(p6.add(j)), tr[6]));
        _mm256_storeu_ps(p7.add(j), _mm256_add_ps(_mm256_loadu_ps(p7.add(j)), tr[7]));
        k += 4;
    }
}

// ============================================================================
// Spectral Flatness (arbitrary n_fft, AVX2+FMA + scoped multi-threading)
// ============================================================================

struct FlatnessPlan {
    n_fft: usize,
    is_even: bool,
    half: usize,
    cfft: Arc<CfftPlan64>,
    hann_f32: Vec<f32>,
    unpack_re: Vec<f64>,
    unpack_im: Vec<f64>,
}

impl FlatnessPlan {
    fn get(n_fft: usize) -> Arc<Self> {
        static CACHE: OnceLock<Mutex<VecDeque<(usize, Arc<FlatnessPlan>)>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_CACHED_FFT_PLANS)));
        if let Ok(mut guard) = cache.lock() {
            if let Some(pos) = guard.iter().position(|(sz, _)| *sz == n_fft) {
                let item = guard.remove(pos).unwrap();
                let plan = item.1.clone();
                guard.push_back(item);
                return plan;
            }
        }
        let plan = Arc::new(Self::build(n_fft));
        if let Ok(mut guard) = cache.lock() {
            if !guard.iter().any(|(sz, _)| *sz == n_fft) {
                if guard.len() >= MAX_CACHED_FFT_PLANS {
                    guard.pop_front();
                }
                guard.push_back((n_fft, plan.clone()));
            }
        }
        plan
    }

    fn build(n_fft: usize) -> Self {
        let n_fft = n_fft.max(1);
        let mut hann_f32 = Vec::with_capacity(n_fft);
        if n_fft == 1 {
            hann_f32.push(1.0f32);
        } else {
            let denom = (n_fft - 1) as f64;
            for i in 0..n_fft {
                let w = 0.5 - 0.5 * (2.0 * PI * (i as f64) / denom).cos();
                hann_f32.push(w as f32);
            }
        }

        let is_even = n_fft % 2 == 0;
        let half = if is_even { n_fft / 2 } else { n_fft };
        let cfft = CfftPlan64::new(half);
        let mut unpack_re = Vec::new();
        let mut unpack_im = Vec::new();
        if is_even {
            unpack_re.reserve(half / 2 + 1);
            unpack_im.reserve(half / 2 + 1);
            for k in 0..=half / 2 {
                let theta = PI * (k as f64) / (half as f64);
                let (s, c) = theta.sin_cos();
                unpack_re.push(-s);
                unpack_im.push(-c);
            }
        }

        Self {
            n_fft,
            is_even,
            half,
            cfft,
            hann_f32,
            unpack_re,
            unpack_im,
        }
    }
}

/// Computes Wiener spectral flatness per frame matching `audio_io.frame_spectral_flatness`.
pub fn frame_spectral_flatness_f32(
    samples: &[f32],
    sample_rate: u32,
    frame_ms: f64,
    hop_ms: f64,
    fft_size: usize,
    fft_ms: f64,
) -> Vec<f64> {
    let sr = sample_rate.max(1) as f64;
    let eff_hop_ms = if hop_ms > 0.0 { hop_ms } else { frame_ms };
    let frame_length = ((sr * frame_ms / 1000.0).round_ties_even() as usize).max(1);
    let hop_length = ((sr * eff_hop_ms / 1000.0).round_ties_even() as usize).max(1);
    let n_fft = if fft_size > 0 {
        fft_size
    } else {
        frame_length.max((sr * fft_ms / 1000.0).round_ties_even() as usize)
    };

    if samples.len() < frame_length {
        return vec![0.0];
    }
    let n_frames = (samples.len() - frame_length) / hop_length + 1;
    if n_frames == 0 {
        return vec![0.0];
    }

    let plan = FlatnessPlan::get(n_fft);
    let mut out = vec![0.0f64; n_frames];
    let use_avx2 = cpu_has_avx2_fma();

    if n_frames < 512 {
        flatness_worker(&plan, samples, hop_length, 0, &mut out, use_avx2);
        return out;
    }

    let n_workers = worker_threads(12).min(n_frames / 128).max(1);
    let frames_per_w = ((n_frames + n_workers - 1) / n_workers + 3) / 4 * 4;

    std::thread::scope(|scope| {
        let mut rest = out.as_mut_slice();
        let mut f_start = 0usize;
        for w in 0..n_workers {
            if rest.is_empty() {
                break;
            }
            let cnt = if w + 1 == n_workers {
                rest.len()
            } else {
                frames_per_w.min(rest.len())
            };
            let (chunk_out, next) = rest.split_at_mut(cnt);
            rest = next;
            let fs = f_start;
            f_start += cnt;
            let plan_ref = &plan;
            scope.spawn(move || {
                flatness_worker(plan_ref, samples, hop_length, fs, chunk_out, use_avx2);
            });
        }
    });

    out
}

fn flatness_worker(
    plan: &FlatnessPlan,
    samples: &[f32],
    hop_length: usize,
    frame_offset: usize,
    out_slice: &mut [f64],
    use_avx2: bool,
) {
    let n_fft = plan.n_fft;
    let n_bins = n_fft / 2 + 1;
    let n_bins_f64 = n_bins as f64;
    let inv_nfft_f64 = 1.0f64 / (n_fft as f64);

    let mut re = vec![Aligned4F64::default(); plan.half];
    let mut im = vec![Aligned4F64::default(); plan.half];
    let s_len = plan.cfft.scratch_len();
    let mut s_re = vec![Aligned4F64::default(); s_len];
    let mut s_im = vec![Aligned4F64::default(); s_len];

    let n_local = out_slice.len();
    let n_batches = (n_local + 3) / 4;

    for batch in 0..n_batches {
        let lf0 = batch * 4;
        let gf0 = frame_offset + lf0;
        let count = (n_local - lf0).min(4);
        let mut log_sum = Aligned4F64::default();
        let mut arith_sum = Aligned4F64::default();
        let mut energy_sum = [0.0f64; 4];

        if plan.is_even {
            let half = plan.half;
            let s0 = gf0 * hop_length;
            let s1 = (gf0 + 1) * hop_length;
            let s2 = (gf0 + 2) * hop_length;
            let s3 = (gf0 + 3) * hop_length;
            let fast_full = count == 4 && s3 + n_fft <= samples.len();

            if fast_full {
                for k in 0..half {
                    let j_e = 2 * k;
                    let j_o = j_e + 1;
                    let w_e = plan.hann_f32[j_e];
                    let w_o = plan.hann_f32[j_o];
                    let v0e = (samples[s0 + j_e] * w_e) as f64;
                    let v1e = (samples[s1 + j_e] * w_e) as f64;
                    let v2e = (samples[s2 + j_e] * w_e) as f64;
                    let v3e = (samples[s3 + j_e] * w_e) as f64;
                    let v0o = (samples[s0 + j_o] * w_o) as f64;
                    let v1o = (samples[s1 + j_o] * w_o) as f64;
                    let v2o = (samples[s2 + j_o] * w_o) as f64;
                    let v3o = (samples[s3 + j_o] * w_o) as f64;
                    energy_sum[0] += v0e * v0e + v0o * v0o;
                    energy_sum[1] += v1e * v1e + v1o * v1o;
                    energy_sum[2] += v2e * v2e + v2o * v2o;
                    energy_sum[3] += v3e * v3e + v3o * v3o;
                    re[k] = Aligned4F64([v0e, v1e, v2e, v3e]);
                    im[k] = Aligned4F64([v0o, v1o, v2o, v3o]);
                }
            } else {
                for k in 0..half {
                    let j_e = 2 * k;
                    let j_o = j_e + 1;
                    let w_e = plan.hann_f32[j_e];
                    let w_o = plan.hann_f32[j_o];
                    let mut r4 = [0.0f64; 4];
                    let mut i4 = [0.0f64; 4];
                    for lane in 0..count {
                        let start = (gf0 + lane) * hop_length;
                        let ve = if start + j_e < samples.len() {
                            (samples[start + j_e] * w_e) as f64
                        } else {
                            0.0
                        };
                        let vo = if start + j_o < samples.len() {
                            (samples[start + j_o] * w_o) as f64
                        } else {
                            0.0
                        };
                        energy_sum[lane] += ve * ve + vo * vo;
                        r4[lane] = ve;
                        i4[lane] = vo;
                    }
                    re[k] = Aligned4F64(r4);
                    im[k] = Aligned4F64(i4);
                }
            }

            plan.cfft
                .run_batch4(&mut re, &mut im, &mut s_re, &mut s_im, false);

            if use_avx2 {
                #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                unsafe {
                    flatness_accum_even_avx2(
                        plan,
                        &re,
                        &im,
                        &mut log_sum,
                        &mut arith_sum,
                    );
                }
            } else {
                flatness_accum_even_scalar(plan, &re, &im, &mut log_sum.0, &mut arith_sum.0);
            }
        } else {
            for j in 0..n_fft {
                let w = plan.hann_f32[j];
                let mut r4 = [0.0f64; 4];
                for lane in 0..count {
                    let start = (gf0 + lane) * hop_length;
                    let v = if start + j < samples.len() {
                        (samples[start + j] * w) as f64
                    } else {
                        0.0
                    };
                    energy_sum[lane] += v * v;
                    r4[lane] = v;
                }
                re[j] = Aligned4F64(r4);
                im[j] = Aligned4F64::default();
            }

            plan.cfft
                .run_batch4(&mut re, &mut im, &mut s_re, &mut s_im, false);

            for k in 0..n_bins {
                for lane in 0..count {
                    let rv = re[k].0[lane];
                    let iv = im[k].0[lane];
                    let p = (rv * rv + iv * iv).max(1e-12_f64);
                    log_sum.0[lane] += p.ln();
                    arith_sum.0[lane] += p;
                }
            }
        }

        for lane in 0..count {
            let energy = energy_sum[lane] * inv_nfft_f64;
            if energy > 1e-12_f64 {
                let geom = (log_sum.0[lane] / n_bins_f64).exp();
                let arith = (arith_sum.0[lane] / n_bins_f64).max(1e-12_f64);
                out_slice[lf0 + lane] = (geom / arith).clamp(0.0, 1.0);
            } else {
                out_slice[lf0 + lane] = 0.0;
            }
        }
    }
}

fn flatness_accum_even_scalar(
    plan: &FlatnessPlan,
    re: &[Aligned4F64],
    im: &[Aligned4F64],
    log_sum: &mut [f64; 4],
    arith_sum: &mut [f64; 4],
) {
    let half = plan.half;
    #[inline(always)]
    fn acc(rv: f64, iv: f64, ls: &mut f64, as_: &mut f64) {
        let p = (rv * rv + iv * iv).max(1e-12_f64);
        *ls += p.ln();
        *as_ += p;
    }
    for lane in 0..4 {
        let z0r = re[0].0[lane];
        let z0i = im[0].0[lane];
        acc(z0r + z0i, 0.0, &mut log_sum[lane], &mut arith_sum[lane]);
        acc(z0r - z0i, 0.0, &mut log_sum[lane], &mut arith_sum[lane]);
    }
    for k in 1..=(half / 2) {
        let mk = half - k;
        let twr = plan.unpack_re[k];
        let twi = plan.unpack_im[k];
        for lane in 0..4 {
            let ar = re[k].0[lane];
            let ai = im[k].0[lane];
            let br = re[mk].0[lane];
            let bi = -im[mk].0[lane];
            let pr = 0.5 * (ar + br);
            let pi_ = 0.5 * (ai + bi);
            let qr = 0.5 * (ar - br);
            let qi = 0.5 * (ai - bi);
            let tr = qr * twr - qi * twi;
            let ti = qr * twi + qi * twr;
            acc(pr + tr, pi_ + ti, &mut log_sum[lane], &mut arith_sum[lane]);
            if mk != k {
                acc(pr - tr, -(pi_ - ti), &mut log_sum[lane], &mut arith_sum[lane]);
            }
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn flatness_accum_even_avx2(
    plan: &FlatnessPlan,
    re: &[Aligned4F64],
    im: &[Aligned4F64],
    log_sum_out: &mut Aligned4F64,
    arith_sum_out: &mut Aligned4F64,
) {
    let half = plan.half;
    let half_v = _mm256_set1_pd(0.5);
    let min_p = _mm256_set1_pd(1e-12);
    let zero = _mm256_setzero_pd();

    let z0r = _mm256_load_pd(re.as_ptr() as *const f64);
    let z0i = _mm256_load_pd(im.as_ptr() as *const f64);
    let dc = _mm256_add_pd(z0r, z0i);
    let nyq = _mm256_sub_pd(z0r, z0i);
    let p_dc = _mm256_max_pd(_mm256_mul_pd(dc, dc), min_p);
    let p_nyq = _mm256_max_pd(_mm256_mul_pd(nyq, nyq), min_p);
    let mut arith_sum = _mm256_add_pd(p_dc, p_nyq);
    let mut log_sum = _mm256_add_pd(avx2_ln_pd(p_dc), avx2_ln_pd(p_nyq));

    for k in 1..=(half / 2) {
        let mk = half - k;
        let twr = _mm256_set1_pd(plan.unpack_re[k]);
        let twi = _mm256_set1_pd(plan.unpack_im[k]);
        let ar = _mm256_load_pd(re.as_ptr().add(k) as *const f64);
        let ai = _mm256_load_pd(im.as_ptr().add(k) as *const f64);
        let br = _mm256_load_pd(re.as_ptr().add(mk) as *const f64);
        let bi = _mm256_sub_pd(zero, _mm256_load_pd(im.as_ptr().add(mk) as *const f64));
        let pr = _mm256_mul_pd(half_v, _mm256_add_pd(ar, br));
        let pi_ = _mm256_mul_pd(half_v, _mm256_add_pd(ai, bi));
        let qr = _mm256_mul_pd(half_v, _mm256_sub_pd(ar, br));
        let qi = _mm256_mul_ps_pd_compat(half_v, _mm256_sub_pd(ai, bi));
        let tr = _mm256_fmsub_pd(qr, twr, _mm256_mul_pd(qi, twi));
        let ti = _mm256_fmadd_pd(qr, twi, _mm256_mul_pd(qi, twr));

        let xkr = _mm256_add_pd(pr, tr);
        let xki = _mm256_add_pd(pi_, ti);
        let pk = _mm256_max_pd(_mm256_fmadd_pd(xkr, xkr, _mm256_mul_pd(xki, xki)), min_p);
        arith_sum = _mm256_add_pd(arith_sum, pk);
        log_sum = _mm256_add_pd(log_sum, avx2_ln_pd(pk));

        if mk != k {
            let xmkr = _mm256_sub_pd(pr, tr);
            let xmki = _mm256_sub_pd(ti, pi_);
            let pmk = _mm256_max_pd(
                _mm256_fmadd_pd(xmkr, xmkr, _mm256_mul_pd(xmki, xmki)),
                min_p,
            );
            arith_sum = _mm256_add_pd(arith_sum, pmk);
            log_sum = _mm256_add_pd(log_sum, avx2_ln_pd(pmk));
        }
    }

    _mm256_store_pd(log_sum_out.0.as_mut_ptr(), log_sum);
    _mm256_store_pd(arith_sum_out.0.as_mut_ptr(), arith_sum);
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn _mm256_mul_ps_pd_compat(a: __m256d, b: __m256d) -> __m256d {
    _mm256_mul_pd(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_dft(x_re: &[f64], x_im: &[f64], inverse: bool) -> (Vec<f64>, Vec<f64>) {
        let n = x_re.len();
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut o_re = vec![0.0; n];
        let mut o_im = vec![0.0; n];
        for k in 0..n {
            let mut sr = 0.0;
            let mut si = 0.0;
            for j in 0..n {
                let ang = sign * 2.0 * PI * ((k * j) as f64) / (n as f64);
                let (s, c) = ang.sin_cos();
                sr += x_re[j] * c - x_im[j] * s;
                si += x_re[j] * s + x_im[j] * c;
            }
            o_re[k] = sr;
            o_im[k] = si;
        }
        (o_re, o_im)
    }

    #[test]
    fn cfft32_matches_naive_for_smooth_and_bluestein_sizes() {
        for &n in &[1, 2, 3, 4, 5, 15, 64, 120, 400, 551] {
            let plan = CfftPlan32::new(n);
            let mut re = vec![Aligned8F32::default(); n];
            let mut im = vec![Aligned8F32::default(); n];
            let mut xr = vec![0.0; n];
            let mut xi = vec![0.0; n];
            for k in 0..n {
                xr[k] = ((k as f64) * 0.37).sin();
                xi[k] = ((k as f64) * 0.19).cos();
                for lane in 0..8 {
                    re[k].0[lane] = xr[k] as f32 * (1.0 + 0.1 * lane as f32);
                    im[k].0[lane] = xi[k] as f32 * (1.0 + 0.1 * lane as f32);
                }
            }
            let (exp_re, exp_im) = naive_dft(&xr, &xi, false);
            let mut sre = vec![Aligned8F32::default(); plan.scratch_len()];
            let mut sim = vec![Aligned8F32::default(); plan.scratch_len()];
            plan.run_batch8(&mut re, &mut im, &mut sre, &mut sim, false);
            for k in 0..n {
                assert!(
                    (re[k].0[0] as f64 - exp_re[k]).abs() < 1e-3,
                    "n={n} k={k} re mismatch: {} vs {}",
                    re[k].0[0],
                    exp_re[k]
                );
                assert!(
                    (im[k].0[0] as f64 - exp_im[k]).abs() < 1e-3,
                    "n={n} k={k} im mismatch: {} vs {}",
                    im[k].0[0],
                    exp_im[k]
                );
            }
        }
    }

    #[test]
    fn cfft64_matches_naive_for_smooth_and_bluestein_sizes() {
        for &n in &[1, 2, 3, 4, 5, 15, 120, 256, 551, 600] {
            let plan = CfftPlan64::new(n);
            let mut re = vec![Aligned4F64::default(); n];
            let mut im = vec![Aligned4F64::default(); n];
            let mut xr = vec![0.0; n];
            let mut xi = vec![0.0; n];
            for k in 0..n {
                xr[k] = ((k as f64) * 0.37).sin();
                xi[k] = ((k as f64) * 0.19).cos();
                for lane in 0..4 {
                    re[k].0[lane] = xr[k];
                    im[k].0[lane] = xi[k];
                }
            }
            let (exp_re, exp_im) = naive_dft(&xr, &xi, false);
            let mut sre = vec![Aligned4F64::default(); plan.scratch_len()];
            let mut sim = vec![Aligned4F64::default(); plan.scratch_len()];
            plan.run_batch4(&mut re, &mut im, &mut sre, &mut sim, false);
            for k in 0..n {
                assert!(
                    (re[k].0[0] - exp_re[k]).abs() < 1e-10,
                    "n={n} k={k} re mismatch: {} vs {}",
                    re[k].0[0],
                    exp_re[k]
                );
                assert!(
                    (im[k].0[0] - exp_im[k]).abs() < 1e-10,
                    "n={n} k={k} im mismatch: {} vs {}",
                    im[k].0[0],
                    exp_im[k]
                );
            }
            plan.run_batch4(&mut re, &mut im, &mut sre, &mut sim, true);
            for k in 0..n {
                assert!((re[k].0[0] / (n as f64) - xr[k]).abs() < 1e-10);
                assert!((im[k].0[0] / (n as f64) - xi[k]).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn avx2_ln_pd_matches_std_ln() {
        if !cpu_has_avx2_fma() {
            return;
        }
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            #[target_feature(enable = "avx2,fma")]
            unsafe fn run_ln4(chunk: &[f64]) -> [f64; 4] {
                let v = _mm256_loadu_pd(chunk.as_ptr());
                let res = avx2_ln_pd(v);
                let mut out = [0.0f64; 4];
                _mm256_storeu_pd(out.as_mut_ptr(), res);
                out
            }

            let vals = [1e-12_f64, 0.1234567, 1.0, 1.4142135, 2.5, 42.0, 1e6, 1e12];
            for chunk in vals.chunks_exact(4) {
                let out = unsafe { run_ln4(chunk) };
                for (i, &inp) in chunk.iter().enumerate() {
                    let expected = inp.ln();
                    assert!(
                        (out[i] - expected).abs() < 1e-12,
                        "ln({inp}) got {} expected {expected}",
                        out[i]
                    );
                }
            }
        }
    }

    #[test]
    fn mdx_stft_istft_round_trip_bandlimited_signal() {
        let mut chunk = vec![0.0f32; 2 * MDX_CHUNK_SIZE];
        let two_pi = 2.0 * std::f64::consts::PI;
        let n_fft_f = MDX_N_FFT as f64;
        for i in 0..MDX_CHUNK_SIZE {
            let idx = i as f64;
            let s0 = 0.3 * (two_pi * 80.0 * idx / n_fft_f).sin()
                + 0.15 * (two_pi * 300.0 * idx / n_fft_f).cos();
            let s1 = 0.25 * (two_pi * 160.0 * idx / n_fft_f).sin();
            chunk[i] = s0 as f32;
            chunk[MDX_CHUNK_SIZE + i] = s1 as f32;
        }
        let mut spec = vec![0.0f32; 4 * MDX_DIM_F * MDX_DIM_T];
        mdx_stft_f32(&chunk, &mut spec).unwrap();
        let mut recon = vec![0.0f32; 2 * MDX_CHUNK_SIZE];
        mdx_istft_f32(&spec, &mut recon).unwrap();

        let mut sq = 0.0f64;
        let mut count = 0usize;
        for ch in 0..2 {
            for i in MDX_TRIM..(MDX_CHUNK_SIZE - MDX_TRIM) {
                let d = (chunk[ch * MDX_CHUNK_SIZE + i] - recon[ch * MDX_CHUNK_SIZE + i]) as f64;
                sq += d * d;
                count += 1;
            }
        }
        let rms = (sq / (count as f64)).sqrt();
        assert!(rms < 1e-5, "mdx round-trip RMS too high: {rms}");
    }

    #[test]
    fn spectral_flatness_handles_silence_and_tonal_and_noise() {
        let sr = 44100u32;
        let silence = vec![0.0f32; sr as usize];
        let flat_sil = frame_spectral_flatness_f32(&silence, sr, 10.0, 10.0, 0, 25.0);
        assert_eq!(flat_sil.len(), 100);
        assert!(flat_sil.iter().all(|&v| v == 0.0));

        let mut sine = vec![0.0f32; sr as usize];
        for (i, v) in sine.iter_mut().enumerate() {
            *v = 0.4 * (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sr as f32)).sin();
        }
        let flat_sine = frame_spectral_flatness_f32(&sine, sr, 10.0, 10.0, 0, 25.0);
        assert!(
            flat_sine[10] < 1e-4,
            "expected low flatness for pure sine, got {}",
            flat_sine[10]
        );

        let mut state = 0x1234_5678_9abc_def0u64;
        let mut noise = vec![0.0f32; sr as usize];
        for v in &mut noise {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *v = (((state >> 40) as f32) / 8388608.0 - 1.0) * 0.2;
        }
        let flat_noise = frame_spectral_flatness_f32(&noise, sr, 10.0, 10.0, 0, 25.0);
        assert!(
            flat_noise[10] > 0.4,
            "expected high flatness for noise, got {}",
            flat_noise[10]
        );
    }
}
