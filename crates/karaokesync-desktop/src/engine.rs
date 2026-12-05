//! Gestor del motor IA Python local (`KaraokeSyncEngine.exe`):
//! - Localización (portable, personalizada o `%LOCALAPPDATA%\KaraokeSync\engine`).
//! - Instalación atómica desde `.zip` local o descarga HTTPS verificada con SHA-256.
//! - Arranque sin ventana negra (`CREATE_NO_WINDOW`) en puerto libre de `127.0.0.1`
//!   y protección con Windows Job Object (`ChildJobGuard`) para cero procesos huérfanos.

use crate::winhttp::{download_https_fast, fetch_https_text};
use karaokesync_core::integrity::{lookup_sha256sum, sha256_file_streaming, verify_file_sha256};
use karaokesync_core::manifest::{
    ensure_online, find_dependents, parse_manifest_json, resolve_install_order,
    validate_https_download_url, verify_manifest_signature, ComponentSpec, LatestManifest,
    OFFICIAL_MANIFEST_PUBKEY_HEX,
};
use karaokesync_core::paths::{
    available_disk_space_bytes, dir_size_bytes, is_valid_filesystem_path, AppPaths, ENGINE_EXE_NAME,
};
use karaokesync_core::win_process::{ChildJobGuard, CREATE_NO_WINDOW};
use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize)]
pub struct EngineStatus {
    pub app_version: String,
    pub engine_installed: bool,
    pub engine_path: Option<String>,
    pub engine_version: Option<String>,
    pub engine_dir: String,
    pub offline_mode: bool,
    pub keep_offline_zip: bool,
    pub running: bool,
    pub studio_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransferProgress {
    pub phase: String,
    pub message: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub engine_version: String,
    pub update_available: bool,
    pub engine_size_bytes: u64,
    pub setup_size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComponentStatus {
    pub id: String,
    pub name: String,
    pub description: String,
    pub installed: bool,
    pub system_detected: bool,
    pub version: Option<String>,
    pub required: bool,
    pub disk_bytes: u64,
    pub download_size_bytes: Option<u64>,
    pub capabilities: Vec<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageSummary {
    pub core_bytes: u64,
    pub engine_bytes: u64,
    pub video_tools_bytes: u64,
    pub downloads_bytes: u64,
    pub temp_cache_bytes: u64,
    pub model_caches_bytes: u64,
    pub free_disk_bytes: Option<u64>,
    pub components: Vec<ComponentStatus>,
}

struct RunningEngine {
    child: Child,
    _job_guard: Option<ChildJobGuard>,
    port: u16,
    studio_url: String,
}

pub struct EngineManager {
    running: Mutex<Option<RunningEngine>>,
}

impl Default for EngineManager {
    fn default() -> Self {
        Self {
            running: Mutex::new(None),
        }
    }
}

impl EngineManager {
    pub fn status(&self) -> EngineStatus {
        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        let resolved = paths.resolve_engine_executable(&cfg);

        let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let mut is_running = false;
        let mut studio_url = None;
        if let Some(ref mut eng) = *guard {
            if let Ok(None) = eng.child.try_wait() {
                is_running = true;
                studio_url = Some(eng.studio_url.clone());
            } else {
                *guard = None;
            }
        }

        EngineStatus {
            app_version: karaokesync_core::APP_VERSION.to_string(),
            engine_installed: resolved.is_some(),
            engine_path: resolved.map(|p| p.display().to_string()),
            engine_version: cfg.installed_engine_version,
            engine_dir: paths.engine_dir().display().to_string(),
            offline_mode: cfg.offline_mode,
            keep_offline_zip: cfg.keep_offline_zip,
            running: is_running,
            studio_url,
        }
    }

    pub fn set_offline_mode(&self, offline: bool) -> Result<EngineStatus, String> {
        let paths = AppPaths::detect();
        let mut cfg = paths.load_config();
        cfg.offline_mode = offline;
        paths
            .save_config(&cfg)
            .map_err(|e| format!("No se pudo guardar config.json: {e}"))?;
        Ok(self.status())
    }

    pub fn set_keep_offline_zip(&self, keep: bool) -> Result<EngineStatus, String> {
        let paths = AppPaths::detect();
        let mut cfg = paths.load_config();
        cfg.keep_offline_zip = keep;
        paths
            .save_config(&cfg)
            .map_err(|e| format!("No se pudo guardar config.json: {e}"))?;
        Ok(self.status())
    }

    pub fn start_studio(&self) -> Result<String, String> {
        {
            let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ref mut eng) = *guard {
                if let Ok(None) = eng.child.try_wait() {
                    return Ok(eng.studio_url.clone());
                }
                *guard = None;
            }
        }

        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        let engine_exe = paths.resolve_engine_executable(&cfg).ok_or_else(|| {
            "El motor IA local aún no está instalado. Instálalo primero.".to_string()
        })?;

        let port = pick_free_local_port().map_err(|e| format!("Sin puerto TCP libre: {e}"))?;
        let port_str = port.to_string();

        let mut cmd = Command::new(&engine_exe);
        cmd.args(["--studio", "--no-browser", "--studio-port", &port_str])
            .env("SONORASYNC_ENGINE_HOST", "tauri")
            .env("KARAOKESYNC_ENGINE_HOST", "tauri")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let desktop_rs = paths.exe_dir.join("sonorasync-rs.exe");
        if desktop_rs.is_file() {
            cmd.env("SONORASYNC_RS", &desktop_rs);
        }
        let models_dir = paths.models_cache_dir();
        let hf_dir = models_dir.join("huggingface");
        let _ = fs::create_dir_all(models_dir.join("torch"));
        let _ = fs::create_dir_all(hf_dir.join("hub"));
        let _ = fs::create_dir_all(models_dir.join("whisper"));
        cmd.env("SONORASYNC_MODELS_DIR", &models_dir)
            .env("TORCH_HOME", models_dir.join("torch"))
            .env("HF_HOME", &hf_dir)
            .env("HUGGINGFACE_HUB_CACHE", hf_dir.join("hub"))
            .env("XDG_CACHE_HOME", &models_dir);

        let vt_dir = paths.video_tools_dir();
        if vt_dir.is_dir() {
            cmd.env("SONORASYNC_VIDEO_TOOLS_DIR", &vt_dir);
            let vt_ffmpeg = vt_dir.join("ffmpeg.exe");
            if vt_ffmpeg.is_file() {
                cmd.env("KARAOKESYNC_FFMPEG", &vt_ffmpeg);
            }
            let vt_ffprobe = vt_dir.join("ffprobe.exe");
            if vt_ffprobe.is_file() {
                cmd.env("KARAOKESYNC_FFPROBE", &vt_ffprobe);
            }
        }

        if let Some(parent) = engine_exe.parent() {
            cmd.current_dir(parent);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("No se pudo iniciar {}: {e}", engine_exe.display()))?;

        let job_guard = ChildJobGuard::attach(&child).ok();

        let ready_deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < ready_deadline {
            if let Ok(Some(exit_status)) = child.try_wait() {
                return Err(format!(
                    "El motor IA terminó inesperadamente durante el arranque (código: {exit_status})."
                ));
            }
            if probe_studio_estado(port) {
                let studio_url = format!("http://127.0.0.1:{port}/?native=tauri");
                let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
                *guard = Some(RunningEngine {
                    child,
                    _job_guard: job_guard,
                    port,
                    studio_url: studio_url.clone(),
                });
                return Ok(studio_url);
            }
            std::thread::sleep(Duration::from_millis(180));
        }

        let _ = child.kill();
        let _ = child.wait();
        Err("Tiempo de espera agotado iniciando el servidor local del motor IA (45 s).".to_string())
    }

    pub fn stop_engine(&self) {
        let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut eng) = guard.take() else {
            return;
        };

        send_shutdown_post(eng.port);

        let wait_until = Instant::now() + Duration::from_millis(1600);
        while Instant::now() < wait_until {
            if let Ok(Some(_)) = eng.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let _ = eng.child.kill();
        let _ = eng.child.wait();
    }

    pub fn install_from_local_zip(
        &self,
        zip_path_str: &str,
        expected_sha256: Option<&str>,
        allow_unverified: bool,
        app: &AppHandle,
    ) -> Result<EngineStatus, String> {
        if !is_valid_filesystem_path(zip_path_str) {
            return Err("Ruta de paquete .zip no válida.".to_string());
        }
        let zip_path = Path::new(zip_path_str);
        if !zip_path.is_file() {
            return Err(format!("No existe el archivo: {}", zip_path.display()));
        }

        self.stop_engine();

        // Si el usuario aporta un hash explícito o hay un SHA256SUMS.txt adyacente,
        // verificamos integridad antes de extraer nada. Si no hay referencia confiable,
        // exigimos confirmación explícita en lugar de descartar la huella calculada.
        let adjacent_hash = find_adjacent_sha256(zip_path);
        let effective_hash = expected_sha256
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or(adjacent_hash);

        if let Some(ref hash) = effective_hash {
            emit_progress(app, "verify", "Verificando integridad SHA-256...", 0, None, 15.0);
            verify_file_sha256(zip_path, hash)
                .map_err(|e| format!("Verificación SHA-256 fallida: {e}"))?;
        } else {
            emit_progress(app, "verify", "Calculando huella SHA-256 del paquete...", 0, None, 10.0);
            let computed = sha256_file_streaming(zip_path)
                .map_err(|e| format!("Error leyendo paquete .zip: {e}"))?;
            if !allow_unverified {
                return Err(format!(
                    "UNVERIFIED_LOCAL_ZIP:{computed}|No se encontró SHA256SUMS.txt ni hash esperado. Huella SHA-256 calculada: {computed}. Confirma si confías en este paquete offline."
                ));
            }
            let prefix = &computed[..computed.len().min(12)];
            emit_progress(
                app,
                "verify",
                &format!("Paquete local sin firma aceptado bajo confirmación (SHA-256: {prefix}...)"),
                0,
                None,
                18.0,
            );
        }

        let paths = AppPaths::detect();
        extract_engine_zip_atomically(zip_path, &paths.engine_dir(), app)?;

        let mut cfg = paths.load_config();
        cfg.installed_engine_version = Some(karaokesync_core::APP_VERSION.to_string());
        cfg.installed_components.insert(
            "ai-engine".to_string(),
            karaokesync_core::APP_VERSION.to_string(),
        );
        paths
            .save_config(&cfg)
            .map_err(|e| format!("Motor instalado pero no se pudo guardar config: {e}"))?;

        emit_progress(app, "done", "Motor IA listo para usar.", 100, Some(100), 100.0);
        Ok(self.status())
    }

    pub fn check_updates(&self, manifest_url_override: Option<&str>) -> Result<UpdateCheckResult, String> {
        let manifest = fetch_verified_manifest(manifest_url_override)?;
        let current = karaokesync_core::APP_VERSION.to_string();
        let update_available = manifest.version.trim().trim_start_matches('v') != current;
        Ok(UpdateCheckResult {
            current_version: current,
            latest_version: manifest.version,
            engine_version: manifest.engine_version,
            update_available,
            engine_size_bytes: manifest.engine_archive.size_bytes,
            setup_size_bytes: manifest.desktop_setup.size_bytes,
        })
    }

    pub fn download_and_install_engine(
        &self,
        manifest_url_override: Option<&str>,
        app: &AppHandle,
    ) -> Result<EngineStatus, String> {
        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        ensure_online(cfg.offline_mode).map_err(|e| e.to_string())?;

        emit_progress(
            app,
            "manifest",
            "Consultando manifiesto oficial de release...",
            0,
            None,
            2.0,
        );
        let manifest = fetch_verified_manifest(manifest_url_override)?;
        self.install_engine_from_manifest(&manifest, app)?;
        Ok(self.status())
    }

    fn install_engine_from_manifest(
        &self,
        manifest: &LatestManifest,
        app: &AppHandle,
    ) -> Result<(), String> {
        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        let asset = &manifest.engine_archive;
        validate_https_download_url(&asset.url).map_err(|e| e.to_string())?;

        let dl_dir = paths.downloads_dir();
        fs::create_dir_all(&dl_dir).map_err(|e| format!("No se pudo crear {dl_dir:?}: {e}"))?;
        let part_zip = dl_dir.join(format!("{}.part", asset.name));
        let final_zip = dl_dir.join(&asset.name);

        let dl_started = Instant::now();
        let last_ui = Mutex::new(Instant::now() - Duration::from_secs(1));
        let dl_res = download_https_fast(&asset.url, &part_zip, cfg.offline_mode, |dl, tot| {
            let mut should_emit = tot.is_some_and(|t| dl >= t);
            if !should_emit {
                if let Ok(mut prev) = last_ui.try_lock() {
                    if prev.elapsed() >= Duration::from_millis(120) {
                        *prev = Instant::now();
                        should_emit = true;
                    }
                }
            }
            if !should_emit {
                return;
            }
            let pct = match tot {
                Some(t) if t > 0 => ((dl as f64 / t as f64) * 75.0).min(75.0),
                _ => 25.0,
            };
            let elapsed_s = dl_started.elapsed().as_secs_f64().max(0.25);
            let mb = dl as f64 / (1024.0 * 1024.0);
            let speed_mbs = mb / elapsed_s;
            let msg = match tot {
                Some(t) if t > 0 => {
                    let tot_mb = t as f64 / (1024.0 * 1024.0);
                    let rem_mb = ((t.saturating_sub(dl)) as f64) / (1024.0 * 1024.0);
                    if speed_mbs > 0.05 && t > dl {
                        let eta_s = (rem_mb / speed_mbs).round() as u64;
                        format!(
                            "Descargando motor IA: {mb:.1} / {tot_mb:.1} MB · {speed_mbs:.1} MB/s · ~{eta_s}s"
                        )
                    } else {
                        format!("Descargando motor IA: {mb:.1} / {tot_mb:.1} MB · {speed_mbs:.1} MB/s")
                    }
                }
                _ => format!("Descargando motor IA: {mb:.1} MB · {speed_mbs:.1} MB/s"),
            };
            emit_progress(app, "download", &msg, dl, tot, pct);
        });

        if let Err(err) = dl_res {
            let _ = fs::remove_file(&part_zip);
            return Err(format!("Error descargando el motor IA: {err}"));
        }

        emit_progress(
            app,
            "verify",
            "Verificando integridad SHA-256 en tiempo constante...",
            0,
            None,
            78.0,
        );
        if let Err(err) = verify_file_sha256(&part_zip, &asset.sha256) {
            let _ = fs::remove_file(&part_zip);
            return Err(format!(
                "Archivo descargado rechazado y eliminado por seguridad ({err})"
            ));
        }

        let _ = fs::remove_file(&final_zip);
        fs::rename(&part_zip, &final_zip)
            .map_err(|e| format!("Error moviendo archivo descargado: {e}"))?;

        self.stop_engine();
        extract_engine_zip_atomically(&final_zip, &paths.engine_dir(), app)?;
        if !cfg.keep_offline_zip {
            let _ = fs::remove_file(&final_zip);
        }

        let mut updated_cfg = paths.load_config();
        updated_cfg.installed_engine_version = Some(manifest.engine_version.clone());
        updated_cfg
            .installed_components
            .insert("ai-engine".to_string(), manifest.engine_version.clone());
        paths
            .save_config(&updated_cfg)
            .map_err(|e| format!("Error guardando configuración: {e}"))?;

        emit_progress(app, "done", "Motor IA instalado y verificado.", 100, Some(100), 100.0);
        Ok(())
    }

    pub fn storage_summary(&self) -> StorageSummary {
        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        let resolved_engine = paths.resolve_engine_executable(&cfg);
        let engine_dir = resolved_engine
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| paths.engine_dir());

        let core_bytes = dir_size_bytes(&paths.exe_dir);
        let engine_bytes = if resolved_engine.is_some() {
            dir_size_bytes(&engine_dir)
        } else {
            0
        };

        let vt_dir = paths.video_tools_dir();
        let vt_ffmpeg = vt_dir.join("ffmpeg.exe");
        let legacy_ffmpeg = engine_dir.join("_internal").join("ffmpeg").join("ffmpeg.exe");
        let sys_ffmpeg = detect_system_ffmpeg();
        let vt_installed = vt_ffmpeg.is_file();
        let vt_system = !vt_installed && (legacy_ffmpeg.is_file() || sys_ffmpeg.is_some());
        let video_tools_bytes = if vt_installed { dir_size_bytes(&vt_dir) } else { 0 };

        let downloads_bytes = dir_size_bytes(&paths.downloads_dir());
        let mut temp_cache_bytes: u64 = 0;
        if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
            temp_cache_bytes = temp_cache_bytes.saturating_add(dir_size_bytes(
                &PathBuf::from(local_app).join("SonoraSync").join("cache"),
            ));
        }
        for tmp_dir in AppPaths::temp_cache_dirs() {
            temp_cache_bytes = temp_cache_bytes.saturating_add(dir_size_bytes(&tmp_dir));
        }

        let mut model_caches_bytes: u64 = 0;
        for mc_dir in paths.model_cache_dirs() {
            model_caches_bytes = model_caches_bytes.saturating_add(dir_size_bytes(&mc_dir));
        }

        let free_disk_bytes = available_disk_space_bytes(&paths.local_data_dir);

        let core_comp = ComponentStatus {
            id: "core".to_string(),
            name: "SonoraSync Core".to_string(),
            description: "Aplicación nativa Tauri + DSP, DTW, waveform, editor y subtítulos .lrc/.srt/.ass".to_string(),
            installed: true,
            system_detected: true,
            version: Some(karaokesync_core::APP_VERSION.to_string()),
            required: true,
            disk_bytes: core_bytes,
            download_size_bytes: Some(5_217_662),
            capabilities: vec![
                "studio_ui".to_string(),
                "dsp_sync".to_string(),
                "subtitles".to_string(),
                "lrclib".to_string(),
            ],
            path: Some(paths.exe_dir.display().to_string()),
        };

        let ai_comp = ComponentStatus {
            id: "ai-engine".to_string(),
            name: "Motor IA (Transcripción, Alineación & Demucs)".to_string(),
            description: "Motor local con Silero VAD ONNX, Whisper/stable-ts + DTW Rust y separación vocal Demucs".to_string(),
            installed: resolved_engine.is_some(),
            system_detected: resolved_engine.is_some(),
            version: cfg
                .installed_components
                .get("ai-engine")
                .cloned()
                .or_else(|| cfg.installed_engine_version.clone()),
            required: false,
            disk_bytes: engine_bytes,
            download_size_bytes: None,
            capabilities: vec![
                "ai_alignment".to_string(),
                "silero_vad".to_string(),
                "vocal_separation".to_string(),
            ],
            path: resolved_engine.map(|p| p.display().to_string()),
        };

        let vt_path = if vt_installed {
            Some(vt_dir.display().to_string())
        } else if legacy_ffmpeg.is_file() {
            Some(legacy_ffmpeg.display().to_string())
        } else {
            sys_ffmpeg.map(|p| p.display().to_string())
        };
        let video_comp = ComponentStatus {
            id: "video-tools".to_string(),
            name: "Video Studio Pack (FFmpeg)".to_string(),
            description: "Codificación MP4 karaoke (16:9, 9:16, 1:1, 4:5), extracción de audio y vídeo".to_string(),
            installed: vt_installed,
            system_detected: vt_system,
            version: cfg.installed_components.get("video-tools").cloned(),
            required: false,
            disk_bytes: video_tools_bytes,
            download_size_bytes: None,
            capabilities: vec!["mp4_export".to_string(), "video_decode".to_string()],
            path: vt_path,
        };

        StorageSummary {
            core_bytes,
            engine_bytes,
            video_tools_bytes,
            downloads_bytes,
            temp_cache_bytes,
            model_caches_bytes,
            free_disk_bytes,
            components: vec![core_comp, ai_comp, video_comp],
        }
    }

    pub fn install_component(
        &self,
        component_id: &str,
        manifest_url_override: Option<&str>,
        app: &AppHandle,
    ) -> Result<StorageSummary, String> {
        let cid = component_id.trim().to_ascii_lowercase();
        if cid == "core" {
            return Err("SonoraSync Core ya está instalado como aplicación base.".to_string());
        }

        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        ensure_online(cfg.offline_mode).map_err(|e| e.to_string())?;

        emit_progress(
            app,
            "manifest",
            &format!("Consultando y verificando manifiesto para '{cid}'..."),
            0,
            None,
            2.0,
        );
        let manifest = fetch_verified_manifest(manifest_url_override)?;
        let install_plan = resolve_install_order(&manifest, &cid).map_err(|e| e.to_string())?;

        for spec in install_plan {
            let cur_id = spec.id.trim().to_ascii_lowercase();
            let is_target = cur_id == cid;
            if cur_id == "ai-engine" {
                let engine_present = paths.resolve_engine_executable(&paths.load_config()).is_some();
                if is_target || !engine_present {
                    self.install_engine_from_manifest(&manifest, app)?;
                }
                continue;
            }
            let dep_dir = paths.component_dir(&cur_id)?;
            let already_installed = if cur_id == "video-tools" {
                dep_dir.join("ffmpeg.exe").is_file()
            } else {
                dep_dir.is_dir() && dir_size_bytes(&dep_dir) > 0
            };
            if is_target || !already_installed {
                self.install_single_component_spec(&spec, app)?;
            }
        }
        Ok(self.storage_summary())
    }

    fn install_single_component_spec(
        &self,
        spec: &ComponentSpec,
        app: &AppHandle,
    ) -> Result<(), String> {
        let cid = spec.id.trim().to_ascii_lowercase();
        let paths = AppPaths::detect();
        let dest_dir = paths.component_dir(&cid)?;
        let cfg = paths.load_config();

        validate_https_download_url(&spec.url).map_err(|e| e.to_string())?;

        let min_needed = spec
            .min_disk_space
            .max(spec.size_bytes.saturating_add(spec.installed_size_bytes));
        if min_needed > 0 {
            if let Some(free) = available_disk_space_bytes(&dest_dir) {
                if free < min_needed {
                    return Err(format!(
                        "Espacio insuficiente en disco para '{cid}': se requieren ~{} MB libres y solo hay {} MB disponibles.",
                        min_needed / (1024 * 1024),
                        free / (1024 * 1024)
                    ));
                }
            }
        }

        let dl_dir = paths.downloads_dir();
        fs::create_dir_all(&dl_dir).map_err(|e| format!("No se pudo crear {dl_dir:?}: {e}"))?;
        let filename = format!("component_{cid}_{}.zip", spec.version);
        let part_zip = dl_dir.join(format!("{filename}.part"));
        let final_zip = dl_dir.join(&filename);

        let dl_started = Instant::now();
        let last_ui = Mutex::new(Instant::now() - Duration::from_secs(1));
        download_https_fast(&spec.url, &part_zip, cfg.offline_mode, |dl, tot| {
            let mut should_emit = tot.is_some_and(|t| dl >= t);
            if !should_emit {
                if let Ok(mut prev) = last_ui.try_lock() {
                    if prev.elapsed() >= Duration::from_millis(120) {
                        *prev = Instant::now();
                        should_emit = true;
                    }
                }
            }
            if !should_emit {
                return;
            }
            let pct = match tot {
                Some(t) if t > 0 => ((dl as f64 / t as f64) * 75.0).min(75.0),
                _ => 25.0,
            };
            let mb = dl as f64 / (1024.0 * 1024.0);
            let speed = mb / dl_started.elapsed().as_secs_f64().max(0.25);
            let msg = match tot {
                Some(t) if t > 0 => format!(
                    "Descargando '{cid}': {mb:.1} / {:.1} MB · {speed:.1} MB/s",
                    t as f64 / (1024.0 * 1024.0)
                ),
                _ => format!("Descargando '{cid}': {mb:.1} MB"),
            };
            emit_progress(app, "download", &msg, dl, tot, pct);
        })
        .map_err(|e| {
            let _ = fs::remove_file(&part_zip);
            format!("Error descargando '{cid}': {e}")
        })?;

        emit_progress(
            app,
            "verify",
            &format!("Verificando SHA-256 de '{cid}'..."),
            78,
            Some(100),
            78.0,
        );
        if let Err(err) = verify_file_sha256(&part_zip, &spec.sha256) {
            let _ = fs::remove_file(&part_zip);
            return Err(format!("Paquete '{cid}' rechazado por integridad ({err})"));
        }

        let _ = fs::remove_file(&final_zip);
        fs::rename(&part_zip, &final_zip)
            .map_err(|e| format!("Error moviendo paquete descargado: {e}"))?;

        let required_marker = if cid == "video-tools" {
            Some("ffmpeg.exe")
        } else {
            None
        };
        extract_zip_to_dir_atomically(
            &final_zip,
            &dest_dir,
            required_marker,
            &format!("Instalando {cid}"),
            app,
        )?;
        if !cfg.keep_offline_zip {
            let _ = fs::remove_file(&final_zip);
        }

        let mut updated_cfg = paths.load_config();
        updated_cfg
            .installed_components
            .insert(cid.clone(), spec.version.clone());
        paths
            .save_config(&updated_cfg)
            .map_err(|e| format!("Error guardando configuración: {e}"))?;

        emit_progress(
            app,
            "done",
            &format!("Componente '{cid}' instalado y verificado."),
            100,
            Some(100),
            100.0,
        );
        Ok(())
    }

    pub fn remove_component(&self, component_id: &str) -> Result<StorageSummary, String> {
        let cid = component_id.trim().to_ascii_lowercase();
        if cid == "core" {
            return Err("SonoraSync Core no se puede desinstalar desde aquí.".to_string());
        }
        let paths = AppPaths::detect();
        let cfg = paths.load_config();

        // Comprueba dependencias inversas para no romper otros módulos activos.
        let mut installed_ids: Vec<String> = cfg.installed_components.keys().cloned().collect();
        if paths.resolve_engine_executable(&cfg).is_some()
            && !installed_ids.iter().any(|x| x.eq_ignore_ascii_case("ai-engine"))
        {
            installed_ids.push("ai-engine".to_string());
        }
        if paths.video_tools_dir().join("ffmpeg.exe").is_file()
            && !installed_ids.iter().any(|x| x.eq_ignore_ascii_case("video-tools"))
        {
            installed_ids.push("video-tools".to_string());
        }
        if let Some(manifest) = load_cached_verified_manifest(&paths) {
            let dependents = find_dependents(&manifest, &cid, &installed_ids);
            if !dependents.is_empty() {
                return Err(format!(
                    "No se puede desinstalar '{cid}' porque otros módulos instalados dependen de él: {}.",
                    dependents.join(", ")
                ));
            }
        }

        if cid == "ai-engine" {
            self.stop_engine();
            if paths.engine_dir().exists() {
                fs::remove_dir_all(paths.engine_dir())
                    .map_err(|e| format!("No se pudo desinstalar el motor IA: {e}"))?;
            }
            let mut updated = paths.load_config();
            updated.installed_engine_version = None;
            updated.installed_components.remove("ai-engine");
            let _ = paths.save_config(&updated);
            return Ok(self.storage_summary());
        }

        self.stop_engine();
        let target_dir = paths.component_dir(&cid)?;
        if target_dir.exists() {
            fs::remove_dir_all(&target_dir)
                .map_err(|e| format!("No se pudo desinstalar '{cid}': {e}"))?;
        }
        let mut updated = paths.load_config();
        updated.installed_components.remove(&cid);
        let _ = paths.save_config(&updated);
        Ok(self.storage_summary())
    }

    pub fn clear_caches(&self, include_models: bool) -> Result<StorageSummary, String> {
        let paths = AppPaths::detect();
        let cfg = paths.load_config();

        if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
            let cache_dir = PathBuf::from(local_app).join("SonoraSync").join("cache");
            if cache_dir.is_dir() {
                let _ = fs::remove_dir_all(&cache_dir);
            }
        }
        for tmp_cache in AppPaths::temp_cache_dirs() {
            if tmp_cache.is_dir() {
                let _ = fs::remove_dir_all(&tmp_cache);
            }
        }

        let dl_dir = paths.downloads_dir();
        if dl_dir.is_dir() {
            if !cfg.keep_offline_zip {
                let _ = fs::remove_dir_all(&dl_dir);
            } else if let Ok(entries) = fs::read_dir(&dl_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("part") {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }

        if include_models {
            // Limpia únicamente la caché privada de modelos propiedad de SonoraSync.
            for mc_dir in paths.model_cache_dirs() {
                if mc_dir.is_dir() {
                    let _ = fs::remove_dir_all(&mc_dir);
                }
            }
        }

        Ok(self.storage_summary())
    }

    pub fn load_saved_prefs() -> serde_json::Value {
        let dir = studio_data_dir();
        let path = dir.join("studio_prefs.json");
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                return val;
            }
        }
        serde_json::json!({ "theme": "violet", "lang": "es" })
    }

    pub fn reset_app(&self, mode: &str, keep_offline_zip: bool) -> Result<serde_json::Value, String> {
        let clean_mode = if mode.eq_ignore_ascii_case("full") {
            "full"
        } else {
            "soft"
        };
        let paths = AppPaths::detect();
        if clean_mode == "full" {
            self.stop_engine();
        }

        let data_dir = studio_data_dir();
        for name in ["studio_prefs.json", "library.json"] {
            let p = data_dir.join(name);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }

        if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
            let cache_dir = PathBuf::from(local_app).join("SonoraSync").join("cache");
            if cache_dir.is_dir() {
                let _ = fs::remove_dir_all(&cache_dir);
            }
        }

        // Limpia cachés temporales del motor (stems/resultados).
        for tmp_cache in AppPaths::temp_cache_dirs() {
            if tmp_cache.is_dir() {
                let _ = fs::remove_dir_all(&tmp_cache);
            }
        }

        // Limpia descargas temporales (.part) y paquetes ZIP salvo que se indique conservarlos.
        let dl_dir = paths.downloads_dir();
        if dl_dir.is_dir() {
            if !keep_offline_zip {
                let _ = fs::remove_dir_all(&dl_dir);
            } else if let Ok(entries) = fs::read_dir(&dl_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("part") {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }

        if clean_mode == "full" {
            if paths.engine_dir().exists() {
                fs::remove_dir_all(paths.engine_dir())
                    .map_err(|e| format!("No se pudo eliminar el motor IA: {e}"))?;
            }
            if paths.components_dir().exists() {
                fs::remove_dir_all(paths.components_dir())
                    .map_err(|e| format!("No se pudieron eliminar los módulos opcionales: {e}"))?;
            }
            for mc_dir in paths.model_cache_dirs() {
                if mc_dir.is_dir() {
                    let _ = fs::remove_dir_all(&mc_dir);
                }
            }
            let cached_manifest = paths.local_data_dir.join("manifest.cached.json");
            if cached_manifest.is_file() {
                let _ = fs::remove_file(&cached_manifest);
            }
            let mut cfg = paths.load_config();
            cfg.installed_engine_version = None;
            cfg.installed_components.clear();
            let _ = paths.save_config(&cfg);
        }

        Ok(serde_json::json!({ "ok": true, "mode": clean_mode }))
    }

    pub fn download_and_run_desktop_update(
        &self,
        app: &AppHandle,
        manifest_url_override: Option<&str>,
    ) -> Result<(), String> {
        let paths = AppPaths::detect();
        let cfg = paths.load_config();
        ensure_online(cfg.offline_mode).map_err(|e| e.to_string())?;

        emit_progress(app, "manifest", "Consultando versión de escritorio...", 0, None, 4.0);
        let manifest = fetch_verified_manifest(manifest_url_override)?;
        let asset = &manifest.desktop_setup;
        validate_https_download_url(&asset.url).map_err(|e| e.to_string())?;

        let expected_sha = asset.sha256.trim().to_ascii_lowercase();

        let temp_dir = std::env::temp_dir();
        let setup_part = temp_dir.join(format!("{}.part", asset.name));
        let setup_final = temp_dir.join(&asset.name);
        let _ = fs::remove_file(&setup_part);

        let dl_started = Instant::now();
        let last_ui = Mutex::new(Instant::now() - Duration::from_secs(1));
        download_https_fast(&asset.url, &setup_part, cfg.offline_mode, |dl, tot| {
            let mut should_emit = tot.is_some_and(|t| dl >= t);
            if !should_emit {
                if let Ok(mut prev) = last_ui.try_lock() {
                    if prev.elapsed() >= Duration::from_millis(120) {
                        *prev = Instant::now();
                        should_emit = true;
                    }
                }
            }
            if !should_emit {
                return;
            }
            let pct = match tot {
                Some(t) if t > 0 => ((dl as f64 / t as f64) * 85.0).min(85.0),
                _ => 30.0,
            };
            let mb = dl as f64 / (1024.0 * 1024.0);
            let speed = mb / dl_started.elapsed().as_secs_f64().max(0.25);
            let msg = match tot {
                Some(t) if t > 0 => format!(
                    "Descargando actualizador: {mb:.1} / {:.1} MB · {speed:.1} MB/s",
                    t as f64 / (1024.0 * 1024.0)
                ),
                _ => format!("Descargando actualizador: {mb:.1} MB"),
            };
            emit_progress(app, "download", &msg, dl, tot, pct);
        })
        .map_err(|e| {
            let _ = fs::remove_file(&setup_part);
            format!("Error descargando actualizador: {e}")
        })?;

        emit_progress(app, "verify", "Verificando SHA-256 del instalador...", 88, Some(100), 88.0);
        if let Err(e) = verify_file_sha256(&setup_part, &expected_sha) {
            let _ = fs::remove_file(&setup_part);
            return Err(format!("El instalador falló la verificación SHA-256: {e}"));
        }
        let _ = fs::remove_file(&setup_final);
        fs::rename(&setup_part, &setup_final)
            .map_err(|e| format!("No se pudo preparar el instalador: {e}"))?;

        emit_progress(app, "done", "Lanzando actualizador silencioso...", 100, Some(100), 100.0);
        self.stop_engine();
        Command::new(&setup_final)
            .args(["/SP-", "/SILENT", "/NORESTART"])
            .spawn()
            .map_err(|e| format!("No se pudo lanzar el actualizador: {e}"))?;
        app.exit(0);
        Ok(())
    }
}

fn studio_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("SONORASYNC_DATA_DIR") {
        let p = PathBuf::from(custom);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    if let Some(roaming) = std::env::var_os("APPDATA") {
        return PathBuf::from(roaming).join("SonoraSync");
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("SonoraSync");
    }
    std::env::temp_dir().join("SonoraSync")
}

fn fetch_verified_manifest(override_url: Option<&str>) -> Result<LatestManifest, String> {
    let paths = AppPaths::detect();
    let cfg = paths.load_config();
    ensure_online(cfg.offline_mode).map_err(|e| e.to_string())?;
    let url = override_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&cfg.manifest_url);
    validate_https_download_url(url).map_err(|e| e.to_string())?;
    let raw = fetch_https_text(url, cfg.offline_mode).map_err(|e| e.to_string())?;
    let manifest = parse_manifest_json(&raw).map_err(|e| e.to_string())?;
    verify_manifest_signature(&manifest, OFFICIAL_MANIFEST_PUBKEY_HEX, true)
        .map_err(|e| e.to_string())?;
    let cached_path = paths.local_data_dir.join("manifest.cached.json");
    if let Some(parent) = cached_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&cached_path, &raw);
    Ok(manifest)
}

fn load_cached_verified_manifest(paths: &AppPaths) -> Option<LatestManifest> {
    let cached_path = paths.local_data_dir.join("manifest.cached.json");
    let raw = fs::read_to_string(cached_path).ok()?;
    let manifest = parse_manifest_json(&raw).ok()?;
    verify_manifest_signature(&manifest, OFFICIAL_MANIFEST_PUBKEY_HEX, true).ok()?;
    Some(manifest)
}

fn find_adjacent_sha256(zip_path: &Path) -> Option<String> {
    let filename = zip_path.file_name()?.to_str()?;
    let sums_path = zip_path.parent()?.join("SHA256SUMS.txt");
    let contents = fs::read_to_string(sums_path).ok()?;
    lookup_sha256sum(&contents, filename)
}

struct StagingDirGuard {
    path: PathBuf,
    armed: bool,
}

impl StagingDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        if self.armed && self.path.exists() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

fn detect_system_ffmpeg() -> Option<PathBuf> {
    if let Some(over) = std::env::var_os("KARAOKESYNC_FFMPEG") {
        let p = PathBuf::from(over);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("ffmpeg.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for common in [r"C:\ffmpeg\bin\ffmpeg.exe", r"C:\Program Files\ffmpeg\bin\ffmpeg.exe"] {
        let cand = PathBuf::from(common);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn extract_engine_zip_atomically(
    zip_path: &Path,
    dest_engine_dir: &Path,
    app: &AppHandle,
) -> Result<(), String> {
    extract_zip_to_dir_atomically(
        zip_path,
        dest_engine_dir,
        Some(ENGINE_EXE_NAME),
        "Instalando motor IA",
        app,
    )
}

fn extract_zip_to_dir_atomically(
    zip_path: &Path,
    dest_dir: &Path,
    required_file: Option<&str>,
    phase_label: &str,
    app: &AppHandle,
) -> Result<(), String> {
    let parent = dest_dir
        .parent()
        .ok_or_else(|| "Ruta de destino inválida".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("No se pudo crear {parent:?}: {e}"))?;

    let stem = dest_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("component");
    let staging_dir = parent.join(format!("{stem}_staging"));
    let backup_dir = parent.join(format!("{stem}_backup"));
    let _ = fs::remove_dir_all(&staging_dir);
    let _ = fs::remove_dir_all(&backup_dir);
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("No se pudo crear staging dir: {e}"))?;
    let mut staging_guard = StagingDirGuard::new(staging_dir.clone());

    let file = File::open(zip_path).map_err(|e| format!("Error abriendo zip: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("ZIP inválido: {e}"))?;

    // Soporta zip plano o con carpeta contenedora única si tiene un marcador requerido.
    let common_prefix = required_file.and_then(|marker| detect_common_root_prefix(&mut archive, marker));

    let mut files_to_extract: Vec<(usize, PathBuf)> = Vec::with_capacity(archive.len());
    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| format!("Error leyendo entrada zip #{idx}: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        let rel_path: PathBuf = match &common_prefix {
            Some(prefix) => enclosed
                .strip_prefix(prefix)
                .unwrap_or(&enclosed)
                .to_path_buf(),
            None => enclosed,
        };
        if rel_path.as_os_str().is_empty() {
            continue;
        }
        let target = staging_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("Error creando carpeta: {e}"))?;
        } else {
            if let Some(p) = target.parent() {
                fs::create_dir_all(p).map_err(|e| format!("Error creando carpeta: {e}"))?;
            }
            files_to_extract.push((idx, rel_path));
        }
    }
    drop(archive);

    let total_files = files_to_extract.len().max(1);
    let cursor = std::sync::atomic::AtomicUsize::new(0);
    let completed = std::sync::atomic::AtomicUsize::new(0);
    let n_workers = files_to_extract.len().clamp(1, 4);
    let files_ref = &files_to_extract;
    let staging_ref = &staging_dir;

    let extract_res: Result<(), String> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(n_workers);
        for _ in 0..n_workers {
            handles.push(scope.spawn(|| -> Result<(), String> {
                let zf = File::open(zip_path).map_err(|e| format!("Error abriendo zip: {e}"))?;
                let mut local_arch =
                    ZipArchive::new(zf).map_err(|e| format!("ZIP inválido en worker: {e}"))?;
                let mut buffer = vec![0u8; 256 * 1024];
                loop {
                    let pos = cursor.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if pos >= files_ref.len() {
                        break;
                    }
                    let (idx, rel_path) = &files_ref[pos];
                    let target = staging_ref.join(rel_path);
                    let mut entry = local_arch
                        .by_index(*idx)
                        .map_err(|e| format!("Error leyendo entrada zip #{idx}: {e}"))?;
                    let mut out = File::create(&target)
                        .map_err(|e| format!("Error extrayendo {}: {e}", target.display()))?;
                    loop {
                        let n = entry
                            .read(&mut buffer)
                            .map_err(|e| format!("Error descomprimiendo: {e}"))?;
                        if n == 0 {
                            break;
                        }
                        out.write_all(&buffer[..n])
                            .map_err(|e| format!("Error escribiendo archivo: {e}"))?;
                    }
                    let done_now = completed.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    if done_now.is_multiple_of(40) || done_now == total_files {
                        let pct = 80.0 + ((done_now as f64 / total_files as f64) * 18.0);
                        emit_progress(
                            app,
                            "extract",
                            &format!("{phase_label} ({done_now}/{total_files})..."),
                            done_now as u64,
                            Some(total_files as u64),
                            pct,
                        );
                    }
                }
                Ok(())
            }));
        }
        for h in handles {
            match h.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err("Hilo de extracción abortado inesperadamente".to_string()),
            }
        }
        Ok(())
    });
    extract_res?;

    if let Some(marker) = required_file {
        if !staging_dir.join(marker).is_file() {
            return Err(format!(
                "El paquete no contiene {marker} en la raíz esperada."
            ));
        }
    }

    if dest_dir.exists() {
        fs::rename(dest_dir, &backup_dir)
            .map_err(|e| format!("Cierra cualquier instancia previa antes de actualizar: {e}"))?;
    }
    if let Err(err) = fs::rename(&staging_dir, dest_dir) {
        if backup_dir.exists() {
            let _ = fs::rename(&backup_dir, dest_dir);
        }
        return Err(format!("Error finalizando instalación del paquete: {err}"));
    }
    staging_guard.disarm();
    let _ = fs::remove_dir_all(&backup_dir);
    Ok(())
}

fn detect_common_root_prefix(archive: &mut ZipArchive<File>, marker_name: &str) -> Option<PathBuf> {
    let mut exe_rel: Option<PathBuf> = None;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Some(p) = entry.enclosed_name() else {
            continue;
        };
        if p.file_name().and_then(|n| n.to_str()) == Some(marker_name) {
            exe_rel = Some(p);
            break;
        }
    }
    let found = exe_rel?;
    let parent = found.parent()?;
    if parent.as_os_str().is_empty() {
        None
    } else {
        Some(parent.to_path_buf())
    }
}

fn emit_progress(
    app: &AppHandle,
    phase: &str,
    message: &str,
    downloaded: u64,
    total: Option<u64>,
    percent: f64,
) {
    let _ = app.emit(
        "engine-progress",
        TransferProgress {
            phase: phase.to_string(),
            message: message.to_string(),
            downloaded,
            total,
            percent,
        },
    );
}

fn pick_free_local_port() -> io::Result<u16> {
    for port in 18765u16..=18775u16 {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            return Ok(listener.local_addr()?.port());
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn probe_studio_estado(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let req = format!(
        "GET /api/estado HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = [0u8; 512];
    let Ok(n) = stream.read(&mut resp) else {
        return false;
    };
    let head = String::from_utf8_lossy(&resp[..n]);
    head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
}

fn send_shutdown_post(port: u16) {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let req = format!(
        "POST /api/apagar HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
    );
    let _ = stream.write_all(req.as_bytes());
    let mut sink = [0u8; 128];
    let _ = stream.read(&mut sink);
}
