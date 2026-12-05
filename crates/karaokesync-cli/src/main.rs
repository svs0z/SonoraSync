//! Binario auxiliar rápido en Rust (`karaokesync-rs.exe`):
//! - `render-cd-assets`: genera fondo desenfocado, CD circular y carátula acrílica transparente.
//! - `waveform-stdin`: calcula picos normalizados de PCM `s16le` en streaming.
//! - `build-ass`: genera y recorta `.ass` desde JSON en stdin.
//! - `info`: informa versión y capacidades nativas.

use karaokesync_core::cd_art::{render_cover_assets_to_dir, CdAssetRequest, JEWEL_CASE_PNG};
use karaokesync_core::dsp_sync::{
    last_energy_ms_f32le_reader, postprocess_vad_probs, read_f32le_all,
    refine_lrc_with_vocal_pcm, scan_energy_probs_f32, VadPostParams,
};
use karaokesync_core::manifest::{
    parse_manifest_json, public_key_hex_from_seed, sign_manifest_with_seed,
    verify_manifest_signature, OFFICIAL_MANIFEST_PUBKEY_ID,
};
use karaokesync_core::subtitles::{build_ass, clip_lines_to_window, AssStyleOptions, LyricLine};
use karaokesync_core::waveform::compute_peaks_s16le_reader;
use serde::Deserialize;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, BufReader, Read};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Deserialize)]
struct AssRequest {
    lines: Vec<LyricLine>,
    #[serde(default)]
    options: AssStyleOptions,
    #[serde(default)]
    metadata: HashMap<String, String>,
    #[serde(default)]
    clip_start_ms: Option<i64>,
    #[serde(default)]
    clip_end_ms: Option<i64>,
    output_ass: PathBuf,
}

#[derive(Deserialize)]
struct VadPostRequest {
    probs: Vec<f64>,
    hop_ms: f64,
    frame_ms: f64,
    duration_ms: i64,
    #[serde(default)]
    params: VadPostParams,
}

#[derive(Deserialize)]
struct RefineLrcRequest {
    lines: Vec<LyricLine>,
    pcm_f32le_path: PathBuf,
    sample_rate: u32,
    #[serde(default = "default_hop_ms")]
    hop_ms: i64,
}

fn default_hop_ms() -> i64 {
    25
}

fn flag_val(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn cmd_render_cd_assets(args: &[String]) -> Result<String, String> {
    let cover_path = flag_val(args, "--cover").ok_or("falta --cover")?;
    let out_dir = flag_val(args, "--out-dir").ok_or("falta --out-dir")?;
    let width: u32 = flag_val(args, "--width")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1280);
    let height: u32 = flag_val(args, "--height")
        .and_then(|s| s.parse().ok())
        .unwrap_or(720);
    let layout = flag_val(args, "--layout").unwrap_or_else(|| "16:9".to_string());
    let cover_size = flag_val(args, "--cover-size").unwrap_or_else(|| "medium".to_string());
    let cover_pos = flag_val(args, "--cover-pos").unwrap_or_else(|| "top".to_string());
    let cover_style = flag_val(args, "--cover-style").unwrap_or_else(|| "cd_case".to_string());
    let backdrop_mode = flag_val(args, "--backdrop-mode").unwrap_or_else(|| "cover".to_string());
    let cover_x_pct = flag_val(args, "--cover-x-pct").and_then(|s| s.parse::<f64>().ok());
    let cover_y_pct = flag_val(args, "--cover-y-pct").and_then(|s| s.parse::<f64>().ok());
    let cover_scale_pct = flag_val(args, "--cover-scale-pct").and_then(|s| s.parse::<f64>().ok());

    let bytes = fs::read(&cover_path).map_err(|e| format!("no se pudo leer {cover_path}: {e}"))?;
    let generated = render_cover_assets_to_dir(&CdAssetRequest {
        cover_bytes: &bytes,
        width,
        height,
        layout: &layout,
        cover_size: &cover_size,
        cover_position: &cover_pos,
        cover_style: &cover_style,
        backdrop_mode: &backdrop_mode,
        cover_x_pct,
        cover_y_pct,
        cover_scale_pct,
        out_dir: PathBuf::from(out_dir).as_path(),
    })
    .map_err(|e| e.to_string())?;

    serde_json::to_string(&generated).map_err(|e| e.to_string())
}

fn cmd_energy_last(args: &[String]) -> Result<String, String> {
    let sr: u32 = flag_val(args, "--sr")
        .and_then(|s| s.parse().ok())
        .unwrap_or(16000);
    let floor_db: f64 = flag_val(args, "--floor-db")
        .and_then(|s| s.parse().ok())
        .unwrap_or(-45.0);
    let win_ms: f64 = flag_val(args, "--win-ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(500.0);

    let last_ms = last_energy_ms_f32le_reader(io::stdin().lock(), sr, floor_db, win_ms)
        .map_err(|e| format!("error leyendo f32le stdin: {e}"))?;
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "last_ms": last_ms,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_energy_probs(args: &[String]) -> Result<String, String> {
    let sr: u32 = flag_val(args, "--sr")
        .and_then(|s| s.parse().ok())
        .unwrap_or(16000);
    let hop_ms: f64 = flag_val(args, "--hop-ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10.0);
    let win_ms: f64 = flag_val(args, "--win-ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(32.0);
    let threshold_db: f64 = flag_val(args, "--threshold-db")
        .and_then(|s| s.parse().ok())
        .unwrap_or(-42.0);
    let hysteresis_db: f64 = flag_val(args, "--hysteresis-db")
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);

    let samples = read_f32le_all(io::stdin().lock())
        .map_err(|e| format!("error leyendo f32le stdin: {e}"))?;
    let probs = scan_energy_probs_f32(&samples, sr, hop_ms, win_ms, threshold_db, hysteresis_db);
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "probs": probs,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_vad_postprocess() -> Result<String, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|e| format!("error leyendo JSON por stdin: {e}"))?;
    let req: VadPostRequest =
        serde_json::from_str(&raw).map_err(|e| format!("JSON inválido: {e}"))?;
    let out = postprocess_vad_probs(
        &req.probs,
        req.hop_ms,
        req.frame_ms,
        req.duration_ms,
        &req.params,
    );
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "result": out,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_refine_lrc() -> Result<String, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|e| format!("error leyendo JSON por stdin: {e}"))?;
    let req: RefineLrcRequest =
        serde_json::from_str(&raw).map_err(|e| format!("JSON inválido: {e}"))?;
    let file = fs::File::open(&req.pcm_f32le_path)
        .map_err(|e| format!("error abriendo PCM {:?}: {e}", req.pcm_f32le_path))?;
    let samples = read_f32le_all(BufReader::new(file))
        .map_err(|e| format!("error leyendo PCM: {e}"))?;
    let out = refine_lrc_with_vocal_pcm(req.lines, &samples, req.sample_rate, req.hop_ms);
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "lines": out.lines,
        "refined_count": out.refined_count,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_keygen_manifest(args: &[String]) -> Result<String, String> {
    let out_path = flag_val(args, "--out").ok_or("falta --out <key_file>")?;
    let p = PathBuf::from(&out_path);
    let seed_hex = if p.is_file() {
        fs::read_to_string(&p)
            .map_err(|e| format!("no se pudo leer {out_path}: {e}"))?
            .trim()
            .to_string()
    } else {
        return Err(format!("archivo semilla no encontrado en {out_path}"));
    };
    let pubkey_hex = public_key_hex_from_seed(&seed_hex).map_err(|e| e.to_string())?;
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "key_file": out_path,
        "key_id": OFFICIAL_MANIFEST_PUBKEY_ID,
        "pubkey_hex": pubkey_hex,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_sign_manifest(args: &[String]) -> Result<String, String> {
    let manifest_path = flag_val(args, "--manifest").ok_or("falta --manifest <latest.json>")?;
    let key_path = flag_val(args, "--key-file").ok_or("falta --key-file <seed.key>")?;
    let raw_manifest = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("no se pudo leer {manifest_path}: {e}"))?;
    let seed_hex = fs::read_to_string(&key_path)
        .map_err(|e| format!("no se pudo leer {key_path}: {e}"))?;
    let mut manifest = parse_manifest_json(&raw_manifest).map_err(|e| e.to_string())?;
    manifest.signature_key_id = Some(OFFICIAL_MANIFEST_PUBKEY_ID.to_string());
    let sig = sign_manifest_with_seed(&manifest, &seed_hex).map_err(|e| e.to_string())?;
    manifest.signature = Some(sig.clone());
    let pubkey_hex = public_key_hex_from_seed(&seed_hex).map_err(|e| e.to_string())?;
    verify_manifest_signature(&manifest, &pubkey_hex, true).map_err(|e| e.to_string())?;
    let encoded = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(&manifest_path, format!("{encoded}\n"))
        .map_err(|e| format!("no se pudo escribir {manifest_path}: {e}"))?;
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "manifest": manifest_path,
        "key_id": OFFICIAL_MANIFEST_PUBKEY_ID,
        "pubkey_hex": pubkey_hex,
        "signature": sig,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_jewel_case_png(args: &[String]) -> Result<String, String> {
    let out_path = flag_val(args, "--out").ok_or("falta --out")?;
    let p = PathBuf::from(&out_path);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&p, JEWEL_CASE_PNG).map_err(|e| format!("error escribiendo jewel_case.png: {e}"))?;
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "path": out_path,
        "bytes": JEWEL_CASE_PNG.len(),
    }))
    .map_err(|e| e.to_string())
}

fn cmd_waveform_stdin(args: &[String]) -> Result<String, String> {
    let bins: usize = flag_val(args, "--bins")
        .and_then(|s| s.parse().ok())
        .unwrap_or(400)
        .clamp(16, 1200);
    let peaks = compute_peaks_s16le_reader(io::stdin().lock(), bins)
        .map_err(|e| format!("error leyendo stdin PCM: {e}"))?;
    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "bins": peaks.len(),
        "peaks": peaks,
    }))
    .map_err(|e| e.to_string())
}

fn cmd_build_ass() -> Result<String, String> {
    let mut raw = String::new();
    io::stdin()
        .read_to_string(&mut raw)
        .map_err(|e| format!("error leyendo JSON por stdin: {e}"))?;
    let req: AssRequest =
        serde_json::from_str(&raw).map_err(|e| format!("JSON inválido: {e}"))?;

    let final_lines = match (req.clip_start_ms, req.clip_end_ms) {
        (Some(cs), ce) if cs > 0 || ce.is_some() => clip_lines_to_window(&req.lines, cs, ce),
        _ => req.lines,
    };

    let ass = build_ass(&final_lines, &req.options, &req.metadata);
    if let Some(parent) = req.output_ass.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(ass.replace('\n', "\r\n").as_bytes());
    fs::write(&req.output_ass, bytes).map_err(|e| format!("error escribiendo ASS: {e}"))?;

    serde_json::to_string(&serde_json::json!({
        "ok": true,
        "line_count": final_lines.len(),
        "output_ass": req.output_ass,
    }))
    .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let sub = args.first().map(String::as_str).unwrap_or("info");
    let rest = if args.len() > 1 { &args[1..] } else { &[] };

    let res = match sub {
        "render-cd-assets" => cmd_render_cd_assets(rest),
        "waveform-stdin" => cmd_waveform_stdin(rest),
        "build-ass" => cmd_build_ass(),
        "energy-last" => cmd_energy_last(rest),
        "energy-probs" => cmd_energy_probs(rest),
        "vad-postprocess" => cmd_vad_postprocess(),
        "refine-lrc" => cmd_refine_lrc(),
        "jewel-case-png" => cmd_jewel_case_png(rest),
        "keygen-manifest" => cmd_keygen_manifest(rest),
        "sign-manifest" => cmd_sign_manifest(rest),
        "info" | "--version" => Ok(serde_json::json!({
            "name": "sonorasync-rs",
            "version": karaokesync_core::APP_VERSION,
            "capabilities": [
                "render-cd-assets",
                "waveform-stdin",
                "build-ass",
                "energy-last",
                "energy-probs",
                "vad-postprocess",
                "refine-lrc",
                "jewel-case-png"
            ],
        })
        .to_string()),
        other => Err(format!("subcomando desconocido: {other}")),
    };

    match res {
        Ok(json_out) => {
            println!("{json_out}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("sonorasync-rs error: {err}");
            ExitCode::FAILURE
        }
    }
}
