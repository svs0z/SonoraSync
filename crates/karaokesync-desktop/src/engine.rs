//! Gestor del motor IA Python local (`KaraokeSyncEngine.exe`):
//! - Localización (portable, personalizada o `%LOCALAPPDATA%\KaraokeSync\engine`).
//! - Instalación atómica desde `.zip` local o descarga HTTPS verificada con SHA-256.
//! - Arranque sin ventana negra (`CREATE_NO_WINDOW`) en puerto libre de `127.0.0.1`
//!   y protección con Windows Job Object (`ChildJobGuard`) para cero procesos huérfanos.

use crate::winhttp::{download_https_to_file, fetch_https_text};
use karaokesync_core::integrity::{lookup_sha256sum, sha256_file_streaming, verify_file_sha256};
use karaokesync_core::manifest::{
    ensure_online, parse_manifest_json, validate_https_download_url, LatestManifest,
};
use karaokesync_core::paths::{is_valid_filesystem_path, AppPaths, ENGINE_EXE_NAME};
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
        // verificamos integridad antes de extraer nada.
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
            let _ = sha256_file_streaming(zip_path)
                .map_err(|e| format!("Error leyendo paquete .zip: {e}"))?;
        }

        let paths = AppPaths::detect();
        extract_engine_zip_atomically(zip_path, &paths.engine_dir(), app)?;

        let mut cfg = paths.load_config();
        cfg.installed_engine_version = Some(karaokesync_core::APP_VERSION.to_string());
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

        let asset = &manifest.engine_archive;
        validate_https_download_url(&asset.url).map_err(|e| e.to_string())?;

        let dl_dir = paths.downloads_dir();
        fs::create_dir_all(&dl_dir).map_err(|e| format!("No se pudo crear {dl_dir:?}: {e}"))?;
        let part_zip = dl_dir.join(format!("{}.part", asset.name));
        let final_zip = dl_dir.join(&asset.name);

        let dl_res = download_https_to_file(&asset.url, &part_zip, cfg.offline_mode, |dl, tot| {
            let pct = match tot {
                Some(t) if t > 0 => ((dl as f64 / t as f64) * 75.0).min(75.0),
                _ => 25.0,
            };
            let mb = dl as f64 / (1024.0 * 1024.0);
            let msg = match tot {
                Some(t) if t > 0 => format!(
                    "Descargando motor IA: {mb:.1} / {:.1} MB",
                    t as f64 / (1024.0 * 1024.0)
                ),
                _ => format!("Descargando motor IA: {mb:.1} MB"),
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

        let mut updated_cfg = paths.load_config();
        updated_cfg.installed_engine_version = Some(manifest.engine_version);
        paths
            .save_config(&updated_cfg)
            .map_err(|e| format!("Error guardando configuración: {e}"))?;

        emit_progress(app, "done", "Motor IA instalado y verificado.", 100, Some(100), 100.0);
        Ok(self.status())
    }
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
    parse_manifest_json(&raw).map_err(|e| e.to_string())
}

fn find_adjacent_sha256(zip_path: &Path) -> Option<String> {
    let filename = zip_path.file_name()?.to_str()?;
    let sums_path = zip_path.parent()?.join("SHA256SUMS.txt");
    let contents = fs::read_to_string(sums_path).ok()?;
    lookup_sha256sum(&contents, filename)
}

fn extract_engine_zip_atomically(
    zip_path: &Path,
    dest_engine_dir: &Path,
    app: &AppHandle,
) -> Result<(), String> {
    let parent = dest_engine_dir
        .parent()
        .ok_or_else(|| "Ruta de motor inválida".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("No se pudo crear {parent:?}: {e}"))?;

    let staging_dir = parent.join("engine_staging");
    let backup_dir = parent.join("engine_backup");
    let _ = fs::remove_dir_all(&staging_dir);
    let _ = fs::remove_dir_all(&backup_dir);
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("No se pudo crear staging dir: {e}"))?;

    let file = File::open(zip_path).map_err(|e| format!("Error abriendo zip: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("ZIP inválido: {e}"))?;
    let total_entries = archive.len().max(1);

    // Soporta tanto zip cuya raíz sea directamente KaraokeSyncEngine.exe como zip
    // con carpeta contenedora única (p.ej. `KaraokeSyncEngine/KaraokeSyncEngine.exe`).
    let common_prefix = detect_common_root_prefix(&mut archive);

    let mut buffer = vec![0u8; 128 * 1024];
    for idx in 0..archive.len() {
        let mut entry = archive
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
        }

        if idx % 25 == 0 || idx + 1 == total_entries {
            let pct = 80.0 + ((idx as f64 / total_entries as f64) * 18.0);
            emit_progress(
                app,
                "extract",
                &format!("Instalando motor IA ({}/{total_entries})...", idx + 1),
                (idx + 1) as u64,
                Some(total_entries as u64),
                pct,
            );
        }
    }

    if !staging_dir.join(ENGINE_EXE_NAME).is_file() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(format!(
            "El paquete no contiene {ENGINE_EXE_NAME} en la raíz esperada."
        ));
    }

    if dest_engine_dir.exists() {
        fs::rename(dest_engine_dir, &backup_dir)
            .map_err(|e| format!("Cierra cualquier instancia previa antes de actualizar: {e}"))?;
    }
    if let Err(err) = fs::rename(&staging_dir, dest_engine_dir) {
        if backup_dir.exists() {
            let _ = fs::rename(&backup_dir, dest_engine_dir);
        }
        return Err(format!("Error finalizando instalación del motor: {err}"));
    }
    let _ = fs::remove_dir_all(&backup_dir);
    Ok(())
}

fn detect_common_root_prefix(archive: &mut ZipArchive<File>) -> Option<PathBuf> {
    let mut exe_rel: Option<PathBuf> = None;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Some(p) = entry.enclosed_name() else {
            continue;
        };
        if p.file_name().and_then(|n| n.to_str()) == Some(ENGINE_EXE_NAME) {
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
