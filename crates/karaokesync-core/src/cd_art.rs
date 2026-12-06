//! Renderizado puro en Rust de activos RGBA para modo portada:
//! - Fondo desenfocado (`backdrop.png`) con viñeta cinematográfica.
//! - Disco circular CD impreso con la portada y orificio central (`disc.png`)
//!   listo para rotación continua fluida en FFmpeg.
//! - Carátula acrílica transparente estilo TikTok (`jewel_case.png`) con lomo
//!   estriado izquierdo, pestañas de sujeción y reflejos especulares.
//! - Marco clásico cuadrado (`card.png`) para modo portada estándar.

use image::imageops::{resize, FilterType};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverGeometry {
    pub x: u32,
    pub y: u32,
    pub size: u32,
    pub disc_x: u32,
    pub disc_y: u32,
    pub disc_size: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedCdAssets {
    pub backdrop_png: String,
    pub disc_png: Option<String>,
    pub case_png: Option<String>,
    pub card_png: Option<String>,
    pub geometry: CoverGeometry,
}

pub const JEWEL_CASE_PNG: &[u8] = include_bytes!("../assets/jewel_case.png");
const JEWEL_CASE_HUB_CX_RATIO: f64 = 0.5020;
const JEWEL_CASE_HUB_CY_RATIO: f64 = 0.4943;
const JEWEL_CASE_DISC_DIAMETER_RATIO: f64 = 0.795;

#[derive(Debug, Error)]
pub enum CdArtError {
    #[error("error decodificando portada: {0}")]
    Decode(#[from] image::ImageError),
    #[error("error de E/S escribiendo activos PNG: {0}")]
    Io(#[from] std::io::Error),
}

pub fn resolve_cover_geometry(
    width: u32,
    height: u32,
    layout: &str,
    cover_size: &str,
    cover_position: &str,
    cover_style: &str,
) -> CoverGeometry {
    resolve_cover_geometry_custom(
        width,
        height,
        layout,
        cover_size,
        cover_position,
        cover_style,
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_cover_geometry_custom(
    width: u32,
    height: u32,
    layout: &str,
    cover_size: &str,
    cover_position: &str,
    cover_style: &str,
    cover_x_pct: Option<f64>,
    cover_y_pct: Option<f64>,
    cover_scale_pct: Option<f64>,
) -> CoverGeometry {
    let size_norm = match cover_size.trim().to_ascii_lowercase().as_str() {
        "small" | "medium" | "large" | "none" => cover_size.trim().to_ascii_lowercase(),
        _ => "medium".to_string(),
    };
    if size_norm == "none" {
        return CoverGeometry {
            x: 0,
            y: 0,
            size: 0,
            disc_x: 0,
            disc_y: 0,
            disc_size: 0,
        };
    }

    let portrait = height > width || layout.trim() == "9:16";
    let ref_dim = width.min(height).max(240);
    let frame_size = if let Some(scale_pct) = cover_scale_pct.filter(|v| v.is_finite()) {
        let scaled = ((ref_dim as f64) * (scale_pct.clamp(16.0, 92.0) / 100.0)).round() as u32;
        ((scaled.max(96)) / 2) * 2
    } else {
        let ratio = match size_norm.as_str() {
            "small" => {
                if portrait { 0.416 } else { 0.305 }
            }
            "large" => {
                if portrait { 0.819 } else { 0.722 }
            }
            _ => {
                if portrait { 0.583 } else { 0.444 }
            }
        };
        let card = (((ref_dim as f64) * ratio).round() as u32 / 2 * 2).min(height.saturating_sub(64));
        card + 16
    };

    let pos_norm = match cover_position.trim().to_ascii_lowercase().as_str() {
        "center" | "bottom" => cover_position.trim().to_ascii_lowercase(),
        _ => "top".to_string(),
    };

    let y_card = if let Some(yp) = cover_y_pct.filter(|v| v.is_finite()) {
        let cy = (height as f64) * (yp.clamp(0.0, 100.0) / 100.0);
        ((cy - (frame_size as f64) * 0.5).round() as i64)
            .clamp(0, height.saturating_sub(frame_size) as i64) as u32
    } else {
        match pos_norm.as_str() {
            "center" => (height.saturating_sub(frame_size) / 2).max(16),
            "bottom" => {
                let margin = ((height as f64) * if portrait { 0.14 } else { 0.118 }).round() as u32;
                height.saturating_sub(frame_size + margin).max(16)
            }
            _ => {
                if size_norm == "large" {
                    let top_target = ((height as f64) * if portrait { 0.102 } else { 0.061 }).round() as u32;
                    top_target.min(height.saturating_sub(frame_size + 16).max(16))
                } else if portrait {
                    ((height as f64) * 0.145).round() as u32
                } else {
                    ((height as f64) * 0.106).round() as u32
                }
            }
        }
    };

    let x_card = if let Some(xp) = cover_x_pct.filter(|v| v.is_finite()) {
        let cx = (width as f64) * (xp.clamp(0.0, 100.0) / 100.0);
        ((cx - (frame_size as f64) * 0.5).round() as i64)
            .clamp(0, width.saturating_sub(frame_size) as i64) as u32
    } else {
        width.saturating_sub(frame_size) / 2
    };

    if cover_style.trim().eq_ignore_ascii_case("cd_case") {
        // Centro calibrado exacto sobre el orificio del husillo de `assets/jewel_case.png`.
        let disc_size_even = ((((frame_size as f64) * JEWEL_CASE_DISC_DIAMETER_RATIO).round() as u32)
            / 2
            * 2)
        .max(64);
        let hub_cx = (x_card as f64) + (frame_size as f64) * JEWEL_CASE_HUB_CX_RATIO;
        let hub_cy = (y_card as f64) + (frame_size as f64) * JEWEL_CASE_HUB_CY_RATIO;
        let disc_x = ((hub_cx - (disc_size_even as f64) * 0.5).round() as i64)
            .clamp(0, width.saturating_sub(disc_size_even) as i64) as u32;
        let disc_y = ((hub_cy - (disc_size_even as f64) * 0.5).round() as i64)
            .clamp(0, height.saturating_sub(disc_size_even) as i64) as u32;
        CoverGeometry {
            x: x_card,
            y: y_card,
            size: frame_size,
            disc_x,
            disc_y,
            disc_size: disc_size_even,
        }
    } else {
        CoverGeometry {
            x: x_card,
            y: y_card,
            size: frame_size,
            disc_x: x_card,
            disc_y: y_card,
            disc_size: frame_size,
        }
    }
}

/// Desenfoque separable rápido (3 pasadas de box blur -> ~Gaussiano) sobre RGBA.
fn fast_separable_blur(img: &RgbaImage, radius: u32, brightness_mul: f32) -> RgbaImage {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 || radius == 0 {
        return img.clone();
    }
    let r = radius as usize;
    let total = w * h;
    let src_raw = img.as_raw();
    let mut cur: Vec<[f32; 3]> = Vec::with_capacity(total);
    for px in src_raw.chunks_exact(4) {
        cur.push([px[0] as f32, px[1] as f32, px[2] as f32]);
    }
    let mut tmp = vec![[0.0f32; 3]; total];

    let passes = 3usize;
    let inv_div = 1.0 / (r * 2 + 1) as f32;
    let w_max = (w - 1) as isize;
    let h_max = (h - 1) as isize;
    let r_isize = r as isize;

    for _ in 0..passes {
        // Horizontal pass
        for y in 0..h {
            let row = y * w;
            let src_row = &cur[row..row + w];
            let dst_row = &mut tmp[row..row + w];
            let mut s0 = 0.0f32;
            let mut s1 = 0.0f32;
            let mut s2 = 0.0f32;
            for k in -r_isize..=r_isize {
                let px = src_row[k.clamp(0, w_max) as usize];
                s0 += px[0];
                s1 += px[1];
                s2 += px[2];
            }
            for x in 0..w {
                dst_row[x] = [s0 * inv_div, s1 * inv_div, s2 * inv_div];
                let out_x = (x as isize - r_isize).clamp(0, w_max) as usize;
                let in_x = (x as isize + r_isize + 1).clamp(0, w_max) as usize;
                let p_out = src_row[out_x];
                let p_in = src_row[in_x];
                s0 += p_in[0] - p_out[0];
                s1 += p_in[1] - p_out[1];
                s2 += p_in[2] - p_out[2];
            }
        }
        // Vertical pass
        for x in 0..w {
            let mut s0 = 0.0f32;
            let mut s1 = 0.0f32;
            let mut s2 = 0.0f32;
            for k in -r_isize..=r_isize {
                let px = tmp[(k.clamp(0, h_max) as usize) * w + x];
                s0 += px[0];
                s1 += px[1];
                s2 += px[2];
            }
            for y in 0..h {
                let idx = y * w + x;
                cur[idx] = [s0 * inv_div, s1 * inv_div, s2 * inv_div];
                let out_y = (y as isize - r_isize).clamp(0, h_max) as usize;
                let in_y = (y as isize + r_isize + 1).clamp(0, h_max) as usize;
                let p_out = tmp[out_y * w + x];
                let p_in = tmp[in_y * w + x];
                s0 += p_in[0] - p_out[0];
                s1 += p_in[1] - p_out[1];
                s2 += p_in[2] - p_out[2];
            }
        }
    }

    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let inv_max_d2 = 1.0 / (cx * cx + cy * cy).max(1.0);
    let mut out = RgbaImage::new(w as u32, h as u32);
    let out_raw = out.as_mut();
    for y in 0..h {
        let dy = y as f32 - cy;
        let dy2 = dy * dy;
        let row = y * w;
        let row_bytes = row * 4;
        for x in 0..w {
            let dx = x as f32 - cx;
            let vig = 1.0 - 0.32 * ((dx * dx + dy2) * inv_max_d2);
            let factor = brightness_mul * vig;
            let rgb = cur[row + x];
            let off = row_bytes + x * 4;
            out_raw[off] = (rgb[0] * factor).clamp(0.0, 255.0) as u8;
            out_raw[off + 1] = (rgb[1] * factor).clamp(0.0, 255.0) as u8;
            out_raw[off + 2] = (rgb[2] * factor).clamp(0.0, 255.0) as u8;
            out_raw[off + 3] = 255;
        }
    }
    out
}

fn cover_crop_fill(src: &RgbaImage, dst_w: u32, dst_h: u32) -> RgbaImage {
    let sw = src.width().max(1) as f64;
    let sh = src.height().max(1) as f64;
    let scale = (dst_w as f64 / sw).max(dst_h as f64 / sh);
    let scaled_w = (sw * scale).ceil().max(dst_w as f64) as u32;
    let scaled_h = (sh * scale).ceil().max(dst_h as f64) as u32;
    let resized = resize(src, scaled_w, scaled_h, FilterType::Triangle);
    let ox = scaled_w.saturating_sub(dst_w) / 2;
    let oy = scaled_h.saturating_sub(dst_h) / 2;
    image::imageops::crop_imm(&resized, ox, oy, dst_w, dst_h).to_image()
}

/// Crea el disco CD circular RGBA recortando la portada, añadiendo el aro acrílico central,
/// el orificio transparente del eje y un sutil brillo óptico radial.
fn build_cd_disc_rgba(cover_src: &RgbaImage, disc_size: u32) -> RgbaImage {
    let square = cover_crop_fill(cover_src, disc_size, disc_size);
    let mut out = RgbaImage::from_pixel(disc_size, disc_size, Rgba([0, 0, 0, 0]));
    let size = disc_size as usize;
    let center = (disc_size as f32 - 1.0) * 0.5;
    let r_outer = (disc_size as f32) * 0.492;
    let r_rim = r_outer * 0.972;
    let r_hub_outer = r_outer * 0.255;
    let r_clamp_ring = r_outer * 0.195;
    let r_hole = r_outer * 0.140;

    let r_outer_bound = r_outer + 1.2;
    let r_outer_bound2 = r_outer_bound * r_outer_bound;
    let r_hole_bound = (r_hole - 1.0).max(0.0);
    let r_hole_bound2 = r_hole_bound * r_hole_bound;
    let r_outer_edge = r_outer + 0.75;
    let r_hole_edge = r_hole - 0.75;
    let inv_aa = 1.0 / 1.5f32;
    let r_hole_inner_clear = r_hole + 1.5;

    let sq_raw = square.as_raw();
    let out_raw = out.as_mut();

    for y in 0..size {
        let dy = y as f32 - center;
        let dy2 = dy * dy;
        let row_off = y * size * 4;
        for x in 0..size {
            let dx = x as f32 - center;
            let d2 = dx * dx + dy2;
            if d2 > r_outer_bound2 || d2 < r_hole_bound2 {
                continue;
            }
            let d = d2.sqrt();

            // Anti-aliasing en borde exterior e interior.
            let cov_outer = ((r_outer_edge - d).clamp(0.0, 1.5)) * inv_aa;
            let cov_hole = ((d - r_hole_edge).clamp(0.0, 1.5)) * inv_aa;
            let edge_alpha = cov_outer.min(cov_hole);
            if edge_alpha <= 0.005 {
                continue;
            }

            let off = row_off + x * 4;
            let mut r = sq_raw[off] as f32;
            let mut g = sq_raw[off + 1] as f32;
            let mut b = sq_raw[off + 2] as f32;
            let mut alpha = edge_alpha;

            // Aro plástico semitransparente alrededor del orificio central del CD.
            if d < r_hub_outer {
                let mix = if (d - r_clamp_ring).abs() < 1.5 { 0.42 } else { 0.22 };
                let inv_mix = 1.0 - mix;
                r = r * inv_mix + 215.0 * mix;
                g = g * inv_mix + 225.0 * mix;
                b = b * inv_mix + 235.0 * mix;
                if d < r_clamp_ring && d > r_hole_inner_clear {
                    alpha *= 0.42;
                }
            } else if d > r_rim {
                // Borde biselado brillante del disco óptico.
                r = (r * 0.55 + 101.25).min(255.0);
                g = (g * 0.55 + 104.40).min(255.0);
                b = (b * 0.55 + 108.90).min(255.0);
            } else {
                // Reflejo diagonal sutil de CD físico.
                let angle = dy.atan2(dx);
                let s = (angle * 2.0 + 0.8).sin();
                let s2 = s * s;
                let sheen = (s2 * s2 * s2) * 32.0;
                r = (r + sheen).min(255.0);
                g = (g + sheen).min(255.0);
                b = (b + sheen).min(255.0);
            }

            out_raw[off] = r as u8;
            out_raw[off + 1] = g as u8;
            out_raw[off + 2] = b as u8;
            out_raw[off + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

/// Decodifica y redimensiona la carátula acrílica fotorrealista embebida en tiempo
/// de compilación (`include_bytes!("../assets/jewel_case.png")`) sin depender
/// de archivos externos en tiempo de ejecución.
pub fn build_jewel_case_rgba(case_size: u32) -> Result<RgbaImage, CdArtError> {
    let embedded = image::load_from_memory(JEWEL_CASE_PNG)?.to_rgba8();
    if embedded.width() == case_size && embedded.height() == case_size {
        return Ok(embedded);
    }
    Ok(resize(&embedded, case_size, case_size, FilterType::Lanczos3))
}

/// Genera el lienzo oscuro estilo estudio (`#070b12`) con viñeta radial sutil.
fn build_dark_studio_backdrop(width: u32, height: u32) -> RgbaImage {
    let mut out = RgbaImage::new(width, height);
    let w = width as usize;
    let h = height as usize;
    let inv_w = 1.0 / width.max(1) as f32;
    let inv_h = 1.0 / height.max(1) as f32;
    let cx = width.max(1) as f32 * 0.5;
    let cy = height.max(1) as f32 * 0.42;
    let out_raw = out.as_mut();
    for y in 0..h {
        let dy = ((y as f32) - cy) * inv_h;
        let dy2 = dy * dy;
        let row_off = y * w * 4;
        for x in 0..w {
            let dx = ((x as f32) - cx) * inv_w;
            let dist = (dx * dx * 1.3 + dy2).sqrt().min(1.0);
            let glow = (1.0 - dist).powf(2.2);
            let off = row_off + x * 4;
            out_raw[off] = (7.0 + glow * 11.0).round() as u8;
            out_raw[off + 1] = (11.0 + glow * 15.0).round() as u8;
            out_raw[off + 2] = (18.0 + glow * 22.0).round() as u8;
            out_raw[off + 3] = 255;
        }
    }
    out
}

/// Marco clásico cuadrado con borde oscuro y sutil brillo exterior.
fn build_square_card_rgba(cover_src: &RgbaImage, card_size: u32) -> RgbaImage {
    let pad = 6u32;
    let inner = card_size.saturating_sub(pad * 2).max(16);
    let art = cover_crop_fill(cover_src, inner, inner);
    let mut out = RgbaImage::from_pixel(card_size, card_size, Rgba([13, 19, 32, 220]));
    image::imageops::overlay(&mut out, &art, pad as i64, pad as i64);
    out
}

pub struct CdAssetRequest<'a> {
    pub cover_bytes: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub layout: &'a str,
    pub cover_size: &'a str,
    pub cover_position: &'a str,
    pub cover_style: &'a str,
    pub backdrop_mode: &'a str,
    pub cover_x_pct: Option<f64>,
    pub cover_y_pct: Option<f64>,
    pub cover_scale_pct: Option<f64>,
    pub out_dir: &'a Path,
}

pub fn render_cover_assets_to_dir(req: &CdAssetRequest<'_>) -> Result<GeneratedCdAssets, CdArtError> {
    fs::create_dir_all(req.out_dir)?;
    let decoded = image::load_from_memory(req.cover_bytes)?.to_rgba8();
    let geom = resolve_cover_geometry_custom(
        req.width,
        req.height,
        req.layout,
        req.cover_size,
        req.cover_position,
        req.cover_style,
        req.cover_x_pct,
        req.cover_y_pct,
        req.cover_scale_pct,
    );

    let backdrop_path: PathBuf = req.out_dir.join("backdrop.png");
    if req.backdrop_mode.trim().eq_ignore_ascii_case("dark") {
        let dark_bg = build_dark_studio_backdrop(req.width, req.height);
        dark_bg.save(&backdrop_path)?;
    } else {
        // Para el fondo desenfocado escalamos primero a mitad de resolución (~4x más rápido),
        // desenfocamos en Rust puro y reescalamos suavemente al tamaño final.
        let small_w = (req.width / 2).max(160);
        let small_h = (req.height / 2).max(160);
        let bg_small = cover_crop_fill(&decoded, small_w, small_h);
        let brightness = if req.cover_size.trim().eq_ignore_ascii_case("large")
            && req.cover_position.trim().eq_ignore_ascii_case("center")
        {
            0.72f32
        } else {
            0.58f32
        };
        let blurred_small = fast_separable_blur(&bg_small, 16, brightness);
        let backdrop = resize(&blurred_small, req.width, req.height, FilterType::Triangle);
        backdrop.save(&backdrop_path)?;
    }

    if geom.size == 0 {
        return Ok(GeneratedCdAssets {
            backdrop_png: backdrop_path.display().to_string(),
            disc_png: None,
            case_png: None,
            card_png: None,
            geometry: geom,
        });
    }

    if req.cover_style.trim().eq_ignore_ascii_case("cd_case") {
        let disc = build_cd_disc_rgba(&decoded, geom.disc_size);
        let disc_path = req.out_dir.join("cd_disc.png");
        disc.save(&disc_path)?;

        let case_img = build_jewel_case_rgba(geom.size)?;
        let case_path = req.out_dir.join("jewel_case.png");
        case_img.save(&case_path)?;

        Ok(GeneratedCdAssets {
            backdrop_png: backdrop_path.display().to_string(),
            disc_png: Some(disc_path.display().to_string()),
            case_png: Some(case_path.display().to_string()),
            card_png: None,
            geometry: geom,
        })
    } else {
        let card = build_square_card_rgba(&decoded, geom.size);
        let card_path = req.out_dir.join("card_cover.png");
        card.save(&card_path)?;

        Ok(GeneratedCdAssets {
            backdrop_png: backdrop_path.display().to_string(),
            disc_png: None,
            case_png: None,
            card_png: Some(card_path.display().to_string()),
            geometry: geom,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn sample_png_bytes() -> Vec<u8> {
        let mut im = RgbaImage::new(120, 120);
        for (x, y, p) in im.enumerate_pixels_mut() {
            *p = Rgba([(x * 2) as u8, (y * 2) as u8, 180, 255]);
        }
        let mut buf = Vec::new();
        im.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    #[test]
    fn renders_cd_disc_jewel_case_and_blur_backdrop() {
        let tmp = std::env::temp_dir().join("ks_cd_art_test");
        let _ = fs::remove_dir_all(&tmp);
        let bytes = sample_png_bytes();

        let res = render_cover_assets_to_dir(&CdAssetRequest {
            cover_bytes: &bytes,
            width: 720,
            height: 1280,
            layout: "9:16",
            cover_size: "medium",
            cover_position: "top",
            cover_style: "cd_case",
            backdrop_mode: "cover",
            cover_x_pct: None,
            cover_y_pct: None,
            cover_scale_pct: None,
            out_dir: &tmp,
        })
        .unwrap();

        assert!(Path::new(&res.backdrop_png).is_file());
        let disc_p = Path::new(res.disc_png.as_deref().unwrap());
        let case_p = Path::new(res.case_png.as_deref().unwrap());
        assert!(disc_p.is_file());
        assert!(case_p.is_file());

        let disc_im = image::open(disc_p).unwrap().to_rgba8();
        // La esquina (0,0) y el centro exacto (agujero del eje) deben ser transparentes.
        assert_eq!(disc_im.get_pixel(0, 0)[3], 0);
        assert_eq!(disc_im.get_pixel(disc_im.width() / 2, disc_im.height() / 2)[3], 0);

        let case_im = image::open(case_p).unwrap().to_rgba8();
        assert_eq!(case_im.width(), res.geometry.size);
        assert_eq!(case_im.get_pixel(0, 0)[3], 0);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn renders_cd_case_with_dark_studio_and_custom_drag_coords() {
        let tmp = std::env::temp_dir().join("ks_cd_art_dark_test");
        let _ = fs::remove_dir_all(&tmp);
        let bytes = sample_png_bytes();

        let res = render_cover_assets_to_dir(&CdAssetRequest {
            cover_bytes: &bytes,
            width: 720,
            height: 1280,
            layout: "9:16",
            cover_size: "medium",
            cover_position: "center",
            cover_style: "cd_case",
            backdrop_mode: "dark",
            cover_x_pct: Some(50.0),
            cover_y_pct: Some(36.0),
            cover_scale_pct: Some(68.0),
            out_dir: &tmp,
        })
        .unwrap();

        assert!(Path::new(res.disc_png.as_deref().unwrap()).is_file());
        assert!(Path::new(res.case_png.as_deref().unwrap()).is_file());
        let bg_im = image::open(&res.backdrop_png).unwrap().to_rgba8();
        // Esquina debe mantenerse oscura (#070b12).
        assert!(bg_im.get_pixel(4, 4)[0] < 16);
        assert!(bg_im.get_pixel(4, 4)[2] < 28);
        assert_eq!(res.geometry.size, 490);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolves_proportional_geometry_for_multi_aspect_ratios() {
        for (layout, w, h) in [("1:1", 1080, 1080), ("4:5", 864, 1080), ("21:9", 1512, 648)] {
            let geom = resolve_cover_geometry(w, h, layout, "medium", "top", "cd_case");
            assert!(geom.size > 0 && geom.x + geom.size <= w && geom.y + geom.size <= h);
            assert!(geom.disc_size > 0 && geom.disc_x + geom.disc_size <= w);
        }
    }
}
