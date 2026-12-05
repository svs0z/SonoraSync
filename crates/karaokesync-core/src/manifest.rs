//! Manifiesto de release (`latest.json`) y validación estricta de URLs HTTPS.

use crate::utf8_safe::strip_ascii_prefix_ignore_case;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Hosts HTTPS oficiales permitidos para descargar el manifiesto, el motor IA o actualizaciones.
pub const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetSpec {
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ComponentSpec {
    pub id: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub installed_size_bytes: u64,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub min_disk_space: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LatestManifest {
    pub schema_version: u32,
    pub version: String,
    pub engine_version: String,
    pub released_at: String,
    pub notes_url: Option<String>,
    pub desktop_setup: AssetSpec,
    pub engine_archive: AssetSpec,
    #[serde(default)]
    pub components: Vec<ComponentSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHttpsUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("modo sin conexión activo: las descargas de red están deshabilitadas")]
    OfflineModeEnabled,
    #[error("URL no válida o no HTTPS: {0}")]
    InvalidHttpsUrl(String),
    #[error("host no autorizado para descarga ({host}); permitidos: {allowed:?}")]
    HostNotAllowed { host: String, allowed: &'static [&'static str] },
    #[error("manifiesto JSON inválido: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

/// Comprueba que `offline_mode` no esté activo antes de intentar cualquier conexión de red.
pub fn ensure_online(offline_mode: bool) -> Result<(), ManifestError> {
    if offline_mode {
        Err(ManifestError::OfflineModeEnabled)
    } else {
        Ok(())
    }
}

/// Valida que la URL use `https://` estricto (puerto 443, sin credenciales `@`,
/// host perteneciente a `ALLOWED_DOWNLOAD_HOSTS`). Se usa también para validar
/// cada salto HTTP 30x con `WINHTTP_OPTION_REDIRECT_POLICY_NEVER`.
pub fn validate_https_download_url(raw_url: &str) -> Result<ParsedHttpsUrl, ManifestError> {
    let trimmed = raw_url.trim();
    let without_scheme = strip_ascii_prefix_ignore_case(trimmed, b"https://")
        .ok_or_else(|| ManifestError::InvalidHttpsUrl(trimmed.to_string()))?;

    let (authority, path_and_query) = match without_scheme.find('/') {
        Some(idx) => (&without_scheme[..idx], &without_scheme[idx..]),
        None => (without_scheme, "/"),
    };

    if authority.is_empty() || authority.contains('@') || authority.contains('?') || authority.contains('#') {
        return Err(ManifestError::InvalidHttpsUrl(trimmed.to_string()));
    }

    let (host, port) = match authority.split_once(':') {
        Some((h, port_str)) => {
            let parsed_port: u16 = port_str
                .parse()
                .map_err(|_| ManifestError::InvalidHttpsUrl(trimmed.to_string()))?;
            if parsed_port != 443 {
                return Err(ManifestError::InvalidHttpsUrl(trimmed.to_string()));
            }
            (h, parsed_port)
        }
        None => (authority, 443),
    };

    let host_lower = host.to_ascii_lowercase();
    if !ALLOWED_DOWNLOAD_HOSTS.iter().any(|allowed| *allowed == host_lower) {
        return Err(ManifestError::HostNotAllowed {
            host: host_lower,
            allowed: ALLOWED_DOWNLOAD_HOSTS,
        });
    }

    Ok(ParsedHttpsUrl {
        host: host_lower,
        port,
        path_and_query: path_and_query.to_string(),
    })
}

pub fn parse_manifest_json(json_str: &str) -> Result<LatestManifest, ManifestError> {
    let manifest: LatestManifest = serde_json::from_str(json_str)?;
    Ok(manifest)
}

/// Divide un recurso grande (`>= 8 MiB`) en rangos contiguos `[start, end]` para descarga paralela.
pub fn compute_byte_ranges(total_len: u64, max_workers: usize) -> Vec<(u64, u64)> {
    const MIN_PARALLEL_BYTES: u64 = 8 * 1024 * 1024;
    if total_len == 0 {
        return Vec::new();
    }
    let workers = max_workers.clamp(1, 6);
    if total_len < MIN_PARALLEL_BYTES || workers <= 1 {
        return vec![(0, total_len - 1)];
    }
    let chunk = total_len.div_ceil(workers as u64);
    let mut ranges = Vec::with_capacity(workers);
    let mut start = 0u64;
    while start < total_len {
        let end = (start + chunk - 1).min(total_len - 1);
        ranges.push((start, end));
        start = end.saturating_add(1);
    }
    ranges
}

/// Extrae la longitud total desde la cabecera HTTP `Content-Range` (p. ej. `bytes 0-0/1048576`).
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let slash = header_val.rfind('/')?;
    let total_str = header_val[slash + 1..].trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok().filter(|&v| v > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_byte_ranges_splits_large_files_contiguously() {
        assert!(compute_byte_ranges(0, 6).is_empty());
        assert_eq!(compute_byte_ranges(1024, 6), vec![(0, 1023)]);

        let total = 64 * 1024 * 1024 + 123;
        let ranges = compute_byte_ranges(total, 6);
        assert_eq!(ranges.len(), 6);
        assert_eq!(ranges.first().unwrap().0, 0);
        assert_eq!(ranges.last().unwrap().1, total - 1);
        for pair in ranges.windows(2) {
            assert_eq!(pair[0].1 + 1, pair[1].0);
        }
    }

    #[test]
    fn parse_content_range_extracts_total_size() {
        assert_eq!(parse_content_range_total("bytes 0-0/987654321"), Some(987_654_321));
        assert_eq!(parse_content_range_total("bytes 0-0/*"), None);
        assert_eq!(parse_content_range_total("invalid"), None);
    }

    #[test]
    fn allows_official_github_https_urls() {
        let parsed = validate_https_download_url(
            "HTTPS://github.com/svs0z/SonoraSync/releases/download/v2.0.0/SonoraSync_Engine_2.0.0-win64.zip",
        )
        .unwrap();
        assert_eq!(parsed.host, "github.com");
        assert_eq!(parsed.port, 443);
        assert!(parsed.path_and_query.ends_with(".zip"));

        assert!(validate_https_download_url(
            "https://objects.githubusercontent.com:443/github-production-release-asset/abc"
        )
        .is_ok());
    }

    #[test]
    fn blocks_http_untrusted_hosts_userinfo_and_non_443_ports() {
        assert!(validate_https_download_url("http://github.com/file.zip").is_err());
        assert!(validate_https_download_url("https://evil.example.com/file.zip").is_err());
        assert!(validate_https_download_url("https://user@github.com/file.zip").is_err());
        assert!(validate_https_download_url("https://github.com:8443/file.zip").is_err());
        assert!(validate_https_download_url("https://github.com.evil.com/file.zip").is_err());
    }

    #[test]
    fn offline_mode_short_circuits() {
        assert!(matches!(
            ensure_online(true),
            Err(ManifestError::OfflineModeEnabled)
        ));
        assert!(ensure_online(false).is_ok());
    }

    #[test]
    fn parses_legacy_and_modular_manifests() {
        let legacy = r#"{
          "schema_version": 1,
          "version": "2.1.0",
          "engine_version": "2.1.0",
          "released_at": "2026-12-03T00:00:00Z",
          "notes_url": null,
          "desktop_setup": {
            "name": "SonoraSync_Setup_2.1.0-win64.exe",
            "url": "https://github.com/svs0z/SonoraSync/releases/download/v2.1.0/SonoraSync_Setup_2.1.0-win64.exe",
            "sha256": "abcd",
            "size_bytes": 5164359
          },
          "engine_archive": {
            "name": "SonoraSync_Engine_2.1.0-win64.zip",
            "url": "https://github.com/svs0z/SonoraSync/releases/download/v2.1.0/SonoraSync_Engine_2.1.0-win64.zip",
            "sha256": "ef01",
            "size_bytes": 323734206
          }
        }"#;
        let parsed_legacy = parse_manifest_json(legacy).unwrap();
        assert_eq!(parsed_legacy.schema_version, 1);
        assert!(parsed_legacy.components.is_empty());

        let modular = r#"{
          "schema_version": 2,
          "version": "3.0.0",
          "engine_version": "3.0.0",
          "released_at": "2026-12-04T00:00:00Z",
          "notes_url": null,
          "desktop_setup": {
            "name": "SonoraSync_Setup_3.0.0-win64.exe",
            "url": "https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/SonoraSync_Setup_3.0.0-win64.exe",
            "sha256": "abcd",
            "size_bytes": 5200000
          },
          "engine_archive": {
            "name": "SonoraSync_Engine_3.0.0-win64.zip",
            "url": "https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/SonoraSync_Engine_3.0.0-win64.zip",
            "sha256": "ef01",
            "size_bytes": 200000000
          },
          "components": [
            {
              "id": "video-tools",
              "version": "3.0.0",
              "url": "https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/SonoraSync_VideoTools_3.0.0-win64.zip",
              "sha256": "1234",
              "size_bytes": 28000000,
              "installed_size_bytes": 75000000,
              "dependencies": [],
              "capabilities": ["mp4_export", "video_decode"],
              "min_disk_space": 150000000
            }
          ]
        }"#;
        let parsed_mod = parse_manifest_json(modular).unwrap();
        assert_eq!(parsed_mod.schema_version, 2);
        assert_eq!(parsed_mod.components.len(), 1);
        assert_eq!(parsed_mod.components[0].id, "video-tools");
        assert_eq!(parsed_mod.components[0].installed_size_bytes, 75_000_000);
        assert_eq!(parsed_mod.components[0].capabilities, vec!["mp4_export", "video_decode"]);
    }
}
