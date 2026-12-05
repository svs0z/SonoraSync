//! Rutas estándar de instalación, configuración (`%APPDATA%`) y motor IA bajo
//! demanda (`%LOCALAPPDATA%\SonoraSync\engine`) para Windows y entornos dev.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    pub keep_offline_zip: bool,
    pub installed_components: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            offline_mode: false,
            manifest_url: crate::DEFAULT_MANIFEST_URL.to_string(),
            installed_engine_version: None,
            custom_engine_dir: None,
            keep_offline_zip: false,
            installed_components: BTreeMap::new(),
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

    pub fn components_dir(&self) -> PathBuf {
        self.local_data_dir.join("components")
    }

    /// Resuelve de forma segura la carpeta de un componente modular validando el ID.
    pub fn component_dir(&self, id: &str) -> Result<PathBuf, String> {
        let trimmed = id.trim();
        let valid = !trimmed.is_empty()
            && trimmed.len() <= 48
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !valid {
            return Err(format!("ID de componente inválido: {id:?}"));
        }
        Ok(self.components_dir().join(trimmed))
    }

    pub fn video_tools_dir(&self) -> PathBuf {
        self.components_dir().join("video-tools")
    }

    /// Carpeta privada para pesos de modelos descargados por SonoraSync.
    /// Se aísla de `~/.cache/{torch,huggingface,whisper}` para no interferir
    /// ni borrar nunca cachés de otras aplicaciones instaladas en el equipo.
    pub fn models_cache_dir(&self) -> PathBuf {
        if let Some(custom) = std::env::var_os("SONORASYNC_MODELS_DIR") {
            let trimmed = PathBuf::from(custom);
            if !trimmed.as_os_str().is_empty() {
                return trimmed;
            }
        }
        self.local_data_dir.join("models")
    }

    /// Directorios temporales donde el motor guarda stems/resultados cacheados.
    pub fn temp_cache_dirs() -> Vec<PathBuf> {
        let tmp = std::env::temp_dir();
        vec![
            tmp.join("karaokesync_cache"),
            tmp.join("karaokesync_stems_cache"),
        ]
    }

    /// Directorios de caché de modelos propiedad exclusiva de SonoraSync.
    pub fn model_cache_dirs(&self) -> Vec<PathBuf> {
        vec![self.models_cache_dir()]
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

/// Suma iterativamente el tamaño real en bytes de todos los archivos bajo ``path``.
pub fn dir_size_bytes(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    if path.is_file() {
        return path.metadata().map(|m| m.len()).unwrap_or(0);
    }
    let mut total: u64 = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

/// Devuelve el espacio libre en disco disponible para el usuario actual en ``path``.
#[cfg(windows)]
pub fn available_disk_space_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut cur = path;
    while !cur.exists() {
        cur = cur.parent()?;
    }
    let wide: Vec<u16> = cur
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some(free_avail)
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn available_disk_space_bytes(_path: &Path) -> Option<u64> {
    None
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

    #[test]
    fn legacy_config_without_keep_offline_zip_defaults_false() {
        let legacy_json = r#"{
          "schema_version": 1,
          "offline_mode": false,
          "manifest_url": "https://github.com/svs0z/SonoraSync/releases/latest/download/latest.json",
          "installed_engine_version": "2.1.0",
          "custom_engine_dir": null
        }"#;
        let parsed: AppConfig = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.keep_offline_zip);
        assert_eq!(parsed.installed_engine_version.as_deref(), Some("2.1.0"));

        let round = AppConfig {
            keep_offline_zip: true,
            ..parsed
        };
        let encoded = serde_json::to_string(&round).unwrap();
        let decoded: AppConfig = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.keep_offline_zip);
    }

    #[test]
    fn component_dir_rejects_traversal_and_resolves_valid_id() {
        let paths = AppPaths {
            local_data_dir: PathBuf::from(r"C:\Temp\SonoraSync"),
            roaming_config_dir: PathBuf::from(r"C:\Temp\SonoraSyncRoaming"),
            exe_dir: PathBuf::from(r"C:\Temp\App"),
        };
        assert_eq!(
            paths.component_dir("video-tools").unwrap(),
            PathBuf::from(r"C:\Temp\SonoraSync\components\video-tools")
        );
        assert!(paths.component_dir("../escape").is_err());
        assert!(paths.component_dir("a/b").is_err());
        assert!(paths.component_dir("").is_err());
        assert!(paths.component_dir("VideoTools").is_err());
    }

    #[test]
    fn available_disk_space_and_dir_size_work_on_temp_dir() {
        let root = std::env::temp_dir().join("ks_disk_space_test");
        let _ = std::fs::remove_dir_all(&root);
        let nested = root.join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join("a.bin"), vec![1u8; 1024]).unwrap();
        std::fs::write(nested.join("b.bin"), vec![2u8; 2048]).unwrap();
        assert_eq!(dir_size_bytes(&root), 3072);

        #[cfg(windows)]
        {
            let non_existent = root.join("future").join("dir");
            let free = available_disk_space_bytes(&non_existent);
            assert!(free.unwrap_or(0) > 0);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn installed_components_defaults_empty_and_roundtrips() {
        let legacy_json = r#"{ "schema_version": 1 }"#;
        let parsed: AppConfig = serde_json::from_str(legacy_json).unwrap();
        assert!(parsed.installed_components.is_empty());

        let mut updated = parsed;
        updated
            .installed_components
            .insert("video-tools".to_string(), "3.0.0".to_string());
        let raw = serde_json::to_string(&updated).unwrap();
        let reparsed: AppConfig = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            reparsed.installed_components.get("video-tools").map(String::as_str),
            Some("3.0.0")
        );
    }

    #[test]
    fn models_cache_dir_is_private_and_never_touches_global_user_cache() {
        let paths = AppPaths {
            local_data_dir: PathBuf::from(r"C:\Temp\Local\SonoraSync"),
            roaming_config_dir: PathBuf::from(r"C:\Temp\Roaming\SonoraSync"),
            exe_dir: PathBuf::from(r"C:\Temp\App"),
        };
        let dirs = paths.model_cache_dirs();
        assert_eq!(dirs.len(), 1);
        let p = &dirs[0];
        let lower = p.to_string_lossy().to_ascii_lowercase();
        assert!(!lower.contains(r"\.cache\torch"));
        assert!(!lower.contains(r"\.cache\huggingface"));
        assert!(!lower.contains(r"\.cache\whisper"));
        if std::env::var_os("SONORASYNC_MODELS_DIR").is_none() {
            assert_eq!(p, &PathBuf::from(r"C:\Temp\Local\SonoraSync\models"));
        }
    }
}
