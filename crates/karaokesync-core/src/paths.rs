//! Rutas estándar de instalación, configuración (`%APPDATA%`) y motor IA bajo
//! demanda (`%LOCALAPPDATA%\SonoraSync\engine`) para Windows y entornos dev.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const ENGINE_EXE_NAME: &str = "SonoraSyncEngine.exe";
pub const CONFIG_FILE_NAME: &str = "config.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub offline_mode: bool,
    pub manifest_url: String,
    pub installed_engine_version: Option<String>,
    pub custom_engine_dir: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            offline_mode: false,
            manifest_url: crate::DEFAULT_MANIFEST_URL.to_string(),
            installed_engine_version: None,
            custom_engine_dir: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub local_data_dir: PathBuf,
    pub roaming_config_dir: PathBuf,
    pub exe_dir: PathBuf,
}

impl AppPaths {
    pub fn detect() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        let local_base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
            .unwrap_or_else(|| exe_dir.join("data"));

        let roaming_base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
            .unwrap_or_else(|| local_base.clone());

        Self {
            local_data_dir: local_base.join("SonoraSync"),
            roaming_config_dir: roaming_base.join("SonoraSync"),
            exe_dir,
        }
    }

    pub fn engine_dir(&self) -> PathBuf {
        self.local_data_dir.join("engine")
    }

    pub fn engine_exe(&self) -> PathBuf {
        self.engine_dir().join(ENGINE_EXE_NAME)
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.local_data_dir.join("downloads")
    }

    pub fn config_path(&self) -> PathBuf {
        self.roaming_config_dir.join(CONFIG_FILE_NAME)
    }

    pub fn portable_engine_exe(&self) -> PathBuf {
        self.exe_dir.join("engine").join(ENGINE_EXE_NAME)
    }

    pub fn load_config(&self) -> AppConfig {
        let path = self.config_path();
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
                return cfg;
            }
        }
        AppConfig::default()
    }

    pub fn save_config(&self, cfg: &AppConfig) -> std::io::Result<()> {
        let path = self.config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(cfg)?;
        std::fs::write(path, body)
    }

    /// Resuelve dónde está el ejecutable del motor IA local, respetando:
    /// 1. `SONORASYNC_ENGINE_EXE` / `KARAOKESYNC_ENGINE_EXE` (override explícito para pruebas).
    /// 2. Modo portable `<exe_dir>\engine\SonoraSyncEngine.exe`.
    /// 3. Carpeta personalizada en `config.json`.
    /// 4. Carpeta estándar `%LOCALAPPDATA%\SonoraSync\engine\SonoraSyncEngine.exe`.
    pub fn resolve_engine_executable(&self, cfg: &AppConfig) -> Option<PathBuf> {
        if let Some(env_path) = std::env::var_os("SONORASYNC_ENGINE_EXE")
            .or_else(|| std::env::var_os("KARAOKESYNC_ENGINE_EXE"))
        {
            let candidate = PathBuf::from(env_path);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let portable = self.portable_engine_exe();
        if portable.is_file() {
            return Some(portable);
        }
        if let Some(custom) = &cfg.custom_engine_dir {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                let c_path = Path::new(trimmed);
                let candidate = if c_path.is_file() {
                    c_path.to_path_buf()
                } else {
                    c_path.join(ENGINE_EXE_NAME)
                };
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        let standard = self.engine_exe();
        if standard.is_file() {
            return Some(standard);
        }
        None
    }
}

/// Valida que una ruta de entrada pertenezca a una estructura válida (acepta UNC y espacios),
/// rechazando caracteres nulos.
pub fn is_valid_filesystem_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty() && !trimmed.contains('\0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_portable_and_standard_engine_paths() {
        let root = std::env::temp_dir().join("ks_paths_test dir");
        let _ = std::fs::remove_dir_all(&root);
        let exe_dir = root.join("app");
        let local_dir = root.join("local").join("SonoraSync");
        let roaming_dir = root.join("roaming").join("SonoraSync");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(local_dir.join("engine")).unwrap();

        let paths = AppPaths {
            local_data_dir: local_dir.clone(),
            roaming_config_dir: roaming_dir,
            exe_dir: exe_dir.clone(),
        };
        let cfg = AppConfig::default();

        let std_exe = local_dir.join("engine").join(ENGINE_EXE_NAME);
        std::fs::write(&std_exe, b"stub").unwrap();
        assert_eq!(paths.resolve_engine_executable(&cfg), Some(std_exe.clone()));

        // El modo portable junto al exe tiene prioridad sobre %LOCALAPPDATA%.
        std::fs::create_dir_all(exe_dir.join("engine")).unwrap();
        let port_exe = exe_dir.join("engine").join(ENGINE_EXE_NAME);
        std::fs::write(&port_exe, b"stub").unwrap();
        assert_eq!(paths.resolve_engine_executable(&cfg), Some(port_exe));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn config_roundtrip_and_unc_validation() {
        let root = std::env::temp_dir().join("ks_cfg_test");
        let _ = std::fs::remove_dir_all(&root);
        let paths = AppPaths {
            local_data_dir: root.join("local"),
            roaming_config_dir: root.join("roaming"),
            exe_dir: root.join("exe"),
        };
        let cfg = AppConfig {
            offline_mode: true,
            installed_engine_version: Some("2.0.0".to_string()),
            ..Default::default()
        };
        paths.save_config(&cfg).unwrap();
        assert_eq!(paths.load_config(), cfg);

        assert!(is_valid_filesystem_path(r"\\server\share\Mi Carpeta\motor.zip"));
        assert!(!is_valid_filesystem_path("bad\0path"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
