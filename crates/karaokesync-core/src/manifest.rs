//! Manifiesto de release (`latest.json`), dependencias modulares, firma Ed25519
//! y validación estricta de URLs HTTPS.

use crate::utf8_safe::strip_ascii_prefix_ignore_case;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

/// Identificador de la clave oficial de firma de manifiestos de SonoraSync.
pub const OFFICIAL_MANIFEST_PUBKEY_ID: &str = "sonorasync-release-ed25519-v1";

/// Clave pública Ed25519 (32 bytes = 64 hex) oficial incrustada en SonoraSync.
/// Solo los manifiestos `schema_version >= 2` firmados con la clave privada
/// correspondiente superan la verificación estricta de integridad.
pub const OFFICIAL_MANIFEST_PUBKEY_HEX: &str =
    "b17b10e96d18f8e19e5bfcc58196528cd419cdb6ae8a88e9a0a051bfce0c2c91";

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

#[derive(Debug, Serialize)]
struct CanonicalManifest<'a> {
    schema_version: u32,
    version: &'a str,
    engine_version: &'a str,
    released_at: &'a str,
    notes_url: &'a Option<String>,
    desktop_setup: &'a AssetSpec,
    engine_archive: &'a AssetSpec,
    components: &'a [ComponentSpec],
    signature_key_id: &'a Option<String>,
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
    #[error("componente '{component}' no encontrado o dependencia '{dependency}' ausente en el manifiesto")]
    MissingDependency { component: String, dependency: String },
    #[error("ciclo de dependencias detectado involucrando a '{0}'")]
    DependencyCycle(String),
    #[error("el manifiesto v2 no incluye firma criptográfica Ed25519")]
    MissingSignature,
    #[error("firma Ed25519 del manifiesto inválida: {0}")]
    InvalidSignature(String),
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

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex_fixed<const N: usize>(raw: &str) -> Result<[u8; N], String> {
    let trimmed = raw.trim();
    if trimmed.len() != N * 2 {
        return Err(format!(
            "longitud hex inválida: esperados {} caracteres, recibidos {}",
            N * 2,
            trimmed.len()
        ));
    }
    let mut out = [0u8; N];
    let bytes = trimmed.as_bytes();
    for i in 0..N {
        let hi = (bytes[i * 2] as char)
            .to_digit(16)
            .ok_or_else(|| "carácter hex inválido".to_string())?;
        let lo = (bytes[i * 2 + 1] as char)
            .to_digit(16)
            .ok_or_else(|| "carácter hex inválido".to_string())?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Ok(out)
}

/// Construye el payload canónico binario firmado para evitar ambigüedades de formato JSON.
pub fn canonical_manifest_payload(manifest: &LatestManifest) -> Result<Vec<u8>, ManifestError> {
    let view = CanonicalManifest {
        schema_version: manifest.schema_version,
        version: &manifest.version,
        engine_version: &manifest.engine_version,
        released_at: &manifest.released_at,
        notes_url: &manifest.notes_url,
        desktop_setup: &manifest.desktop_setup,
        engine_archive: &manifest.engine_archive,
        components: &manifest.components,
        signature_key_id: &manifest.signature_key_id,
    };
    let mut buf = b"sonorasync-manifest-v2\n".to_vec();
    let json_bytes = serde_json::to_vec(&view)?;
    buf.extend_from_slice(&json_bytes);
    Ok(buf)
}

/// Obtiene la clave pública Ed25519 en hex (64 caracteres) desde una semilla de 32 bytes hex.
pub fn public_key_hex_from_seed(seed_hex: &str) -> Result<String, ManifestError> {
    let seed = decode_hex_fixed::<32>(seed_hex).map_err(ManifestError::InvalidSignature)?;
    let signing = SigningKey::from_bytes(&seed);
    Ok(encode_hex_lower(&signing.verifying_key().to_bytes()))
}

/// Firma un manifiesto con una semilla privada Ed25519 de 32 bytes en hexadecimal.
pub fn sign_manifest_with_seed(
    manifest: &LatestManifest,
    seed_hex: &str,
) -> Result<String, ManifestError> {
    let seed = decode_hex_fixed::<32>(seed_hex).map_err(ManifestError::InvalidSignature)?;
    let signing = SigningKey::from_bytes(&seed);
    let payload = canonical_manifest_payload(manifest)?;
    let sig = signing.sign(&payload);
    Ok(encode_hex_lower(&sig.to_bytes()))
}

/// Verifica la firma Ed25519 de un manifiesto.
/// - Si trae `signature`, SIEMPRE debe verificar estrictamente frente a `pubkey_hex`.
/// - Si no trae `signature`, exige firma cuando `require_for_v2 && manifest.schema_version >= 2`.
pub fn verify_manifest_signature(
    manifest: &LatestManifest,
    pubkey_hex: &str,
    require_for_v2: bool,
) -> Result<bool, ManifestError> {
    let Some(ref sig_hex) = manifest.signature else {
        if require_for_v2 && manifest.schema_version >= 2 {
            return Err(ManifestError::MissingSignature);
        }
        return Ok(false);
    };
    if let Some(ref key_id) = manifest.signature_key_id {
        if key_id.trim() != OFFICIAL_MANIFEST_PUBKEY_ID {
            return Err(ManifestError::InvalidSignature(format!(
                "signature_key_id no reconocido: {key_id}"
            )));
        }
    }
    let pk_bytes = decode_hex_fixed::<32>(pubkey_hex).map_err(ManifestError::InvalidSignature)?;
    let verifying = VerifyingKey::from_bytes(&pk_bytes)
        .map_err(|e| ManifestError::InvalidSignature(format!("clave pública inválida: {e}")))?;
    let sig_bytes = decode_hex_fixed::<64>(sig_hex).map_err(ManifestError::InvalidSignature)?;
    let sig = Signature::from_bytes(&sig_bytes);
    let payload = canonical_manifest_payload(manifest)?;
    verifying
        .verify_strict(&payload, &sig)
        .map_err(|e| ManifestError::InvalidSignature(format!("verificación criptográfica fallida: {e}")))?;
    Ok(true)
}

fn find_manifest_component(manifest: &LatestManifest, id: &str) -> Option<ComponentSpec> {
    if let Some(found) = manifest
        .components
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(id))
    {
        return Some(found.clone());
    }
    if id.eq_ignore_ascii_case("ai-engine") {
        return Some(ComponentSpec {
            id: "ai-engine".to_string(),
            version: manifest.engine_version.clone(),
            url: manifest.engine_archive.url.clone(),
            sha256: manifest.engine_archive.sha256.clone(),
            size_bytes: manifest.engine_archive.size_bytes,
            installed_size_bytes: manifest.engine_archive.size_bytes.saturating_mul(3),
            dependencies: Vec::new(),
            capabilities: vec![
                "ai_alignment".to_string(),
                "silero_vad".to_string(),
                "vocal_separation".to_string(),
            ],
            min_disk_space: manifest.engine_archive.size_bytes.saturating_mul(4),
        });
    }
    None
}

/// Resuelve en orden topológico las dependencias de `target_id` (dependencias primero, `target_id` al final).
/// Omite `"core"` porque viene integrado en la aplicación base. Detecta dependencias ausentes y ciclos.
pub fn resolve_install_order(
    manifest: &LatestManifest,
    target_id: &str,
) -> Result<Vec<ComponentSpec>, ManifestError> {
    let target_norm = target_id.trim().to_ascii_lowercase();
    if find_manifest_component(manifest, &target_norm).is_none() {
        return Err(ManifestError::MissingDependency {
            component: target_norm.clone(),
            dependency: target_norm,
        });
    }

    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut order = Vec::new();

    fn dfs(
        manifest: &LatestManifest,
        cur: &str,
        visiting: &mut BTreeSet<String>,
        visited: &mut BTreeSet<String>,
        order: &mut Vec<ComponentSpec>,
    ) -> Result<(), ManifestError> {
        let cur_norm = cur.trim().to_ascii_lowercase();
        if cur_norm == "core" || visited.contains(&cur_norm) {
            return Ok(());
        }
        if !visiting.insert(cur_norm.clone()) {
            return Err(ManifestError::DependencyCycle(cur_norm));
        }
        let spec = find_manifest_component(manifest, &cur_norm).ok_or_else(|| {
            ManifestError::MissingDependency {
                component: cur_norm.clone(),
                dependency: cur_norm.clone(),
            }
        })?;
        for dep in &spec.dependencies {
            let dep_norm = dep.trim().to_ascii_lowercase();
            if dep_norm.is_empty() || dep_norm == "core" {
                continue;
            }
            if find_manifest_component(manifest, &dep_norm).is_none() {
                return Err(ManifestError::MissingDependency {
                    component: cur_norm.clone(),
                    dependency: dep_norm,
                });
            }
            dfs(manifest, &dep_norm, visiting, visited, order)?;
        }
        visiting.remove(&cur_norm);
        visited.insert(cur_norm);
        order.push(spec);
        Ok(())
    }

    dfs(manifest, &target_norm, &mut visiting, &mut visited, &mut order)?;
    Ok(order)
}

/// Devuelve qué componentes actualmente instalados dependen de `target_id`.
pub fn find_dependents(
    manifest: &LatestManifest,
    target_id: &str,
    installed_ids: &[String],
) -> Vec<String> {
    let target_norm = target_id.trim().to_ascii_lowercase();
    let installed_set: BTreeSet<String> = installed_ids
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let mut deps = Vec::new();
    for spec in &manifest.components {
        let cid = spec.id.trim().to_ascii_lowercase();
        if cid == target_norm || !installed_set.contains(&cid) {
            continue;
        }
        if spec
            .dependencies
            .iter()
            .any(|d| d.trim().eq_ignore_ascii_case(&target_norm))
        {
            deps.push(spec.id.clone());
        }
    }
    deps
}

/// Calcula las capacidades efectivas habilitadas según los componentes instalados y el manifiesto.
pub fn active_capabilities(manifest: &LatestManifest, installed_ids: &[String]) -> Vec<String> {
    let mut caps = BTreeSet::new();
    for id in installed_ids {
        let norm = id.trim().to_ascii_lowercase();
        if let Some(spec) = find_manifest_component(manifest, &norm) {
            for cap in spec.capabilities {
                if !cap.trim().is_empty() {
                    caps.insert(cap);
                }
            }
        }
    }
    caps.into_iter().collect()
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

    #[test]
    fn resolves_dependencies_topologically_and_rejects_cycles_or_missing() {
        let base_asset = AssetSpec {
            name: "stub".to_string(),
            url: "https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/stub.zip".to_string(),
            sha256: "0000".to_string(),
            size_bytes: 100,
        };
        let manifest = LatestManifest {
            schema_version: 2,
            version: "3.0.0".to_string(),
            engine_version: "3.0.0".to_string(),
            released_at: "2026-12-04T00:00:00Z".to_string(),
            notes_url: None,
            desktop_setup: base_asset.clone(),
            engine_archive: base_asset.clone(),
            components: vec![
                ComponentSpec {
                    id: "ai-engine".to_string(),
                    version: "3.0.0".to_string(),
                    url: base_asset.url.clone(),
                    sha256: "11".to_string(),
                    size_bytes: 10,
                    installed_size_bytes: 20,
                    dependencies: vec![],
                    capabilities: vec!["ai_alignment".to_string()],
                    min_disk_space: 30,
                },
                ComponentSpec {
                    id: "video-tools".to_string(),
                    version: "3.0.0".to_string(),
                    url: base_asset.url.clone(),
                    sha256: "22".to_string(),
                    size_bytes: 10,
                    installed_size_bytes: 20,
                    dependencies: vec!["ai-engine".to_string()],
                    capabilities: vec!["mp4_export".to_string()],
                    min_disk_space: 30,
                },
                ComponentSpec {
                    id: "pro-fx".to_string(),
                    version: "3.0.0".to_string(),
                    url: base_asset.url,
                    sha256: "33".to_string(),
                    size_bytes: 10,
                    installed_size_bytes: 20,
                    dependencies: vec!["video-tools".to_string(), "ai-engine".to_string()],
                    capabilities: vec!["lut_fx".to_string()],
                    min_disk_space: 30,
                },
            ],
            signature_key_id: None,
            signature: None,
        };

        let order: Vec<String> = resolve_install_order(&manifest, "pro-fx")
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(order, vec!["ai-engine", "video-tools", "pro-fx"]);

        let installed = vec!["ai-engine".to_string(), "video-tools".to_string()];
        assert_eq!(
            find_dependents(&manifest, "ai-engine", &installed),
            vec!["video-tools"]
        );
        assert_eq!(
            active_capabilities(&manifest, &installed),
            vec!["ai_alignment", "mp4_export"]
        );

        let mut broken = manifest.clone();
        broken.components[1].dependencies = vec!["nonexistent".to_string()];
        assert!(matches!(
            resolve_install_order(&broken, "video-tools"),
            Err(ManifestError::MissingDependency { .. })
        ));

        let mut cyclic = manifest;
        cyclic.components[0].dependencies = vec!["pro-fx".to_string()];
        assert!(matches!(
            resolve_install_order(&cyclic, "pro-fx"),
            Err(ManifestError::DependencyCycle(_))
        ));
    }

    #[test]
    fn ed25519_signs_verifies_and_rejects_tampered_or_unsigned_v2() {
        let base_asset = AssetSpec {
            name: "stub".to_string(),
            url: "https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/stub.zip".to_string(),
            sha256: "abcd".to_string(),
            size_bytes: 100,
        };
        let seed_hex = "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20";
        let pubkey_hex = public_key_hex_from_seed(seed_hex).unwrap();

        let mut manifest = LatestManifest {
            schema_version: 2,
            version: "3.0.0".to_string(),
            engine_version: "3.0.0".to_string(),
            released_at: "2026-12-04T00:00:00Z".to_string(),
            notes_url: None,
            desktop_setup: base_asset.clone(),
            engine_archive: base_asset,
            components: vec![],
            signature_key_id: Some(OFFICIAL_MANIFEST_PUBKEY_ID.to_string()),
            signature: None,
        };

        assert!(matches!(
            verify_manifest_signature(&manifest, &pubkey_hex, true),
            Err(ManifestError::MissingSignature)
        ));

        let sig = sign_manifest_with_seed(&manifest, seed_hex).unwrap();
        manifest.signature = Some(sig);
        assert!(verify_manifest_signature(&manifest, &pubkey_hex, true).unwrap());

        let mut tampered = manifest.clone();
        tampered.desktop_setup.sha256 = "deadbeef".to_string();
        assert!(matches!(
            verify_manifest_signature(&tampered, &pubkey_hex, true),
            Err(ManifestError::InvalidSignature(_))
        ));
    }
}
