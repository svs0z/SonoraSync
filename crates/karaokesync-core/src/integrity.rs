//! Verificación SHA-256 en streaming (memoria acotada), comparación en tiempo
//! constante y contratos públicos de nombres de artefactos de release.

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use thiserror::Error;

const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAssetNames {
    pub setup_exe: String,
    pub engine_zip: String,
    pub sums_txt: String,
    pub latest_json: String,
}

#[derive(Debug, Error)]
pub enum IntegrityError {
    #[error("error de E/S leyendo {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("hash SHA-256 inválido (esperado {expected_len} hex chars): {value}")]
    InvalidHex { expected_len: usize, value: String },
    #[error("discrepancia SHA-256 para {path}: esperado {expected}, calculado {actual}")]
    Mismatch {
        path: String,
        expected: String,
        actual: String,
    },
}

/// Contrato único de nombres de artefactos generados por `installer/karaokesync.iss`,
/// el gestor de motor en Rust y los futuros workflows de release.
pub fn release_asset_names(version: &str) -> ReleaseAssetNames {
    let clean = version.trim().trim_start_matches('v');
    ReleaseAssetNames {
        setup_exe: format!("SonoraSync_Setup_{clean}-win64.exe"),
        engine_zip: format!("SonoraSync_Engine_{clean}-win64.zip"),
        sums_txt: "SHA256SUMS.txt".to_string(),
        latest_json: "latest.json".to_string(),
    }
}

/// Calcula el digest SHA-256 de un archivo usando lectura en streaming de 64 KB.
pub fn sha256_file_streaming(path: &Path) -> Result<String, IntegrityError> {
    let file = File::open(path).map_err(|source| IntegrityError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(STREAM_CHUNK_BYTES, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    loop {
        let n = reader.read(&mut buf).map_err(|source| IntegrityError::Io {
            path: path.display().to_string(),
            source,
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(bytes_to_lower_hex(&digest))
}

fn bytes_to_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Comparación en tiempo constante de dos hashes hexadecimales (insensible a mayúsculas).
pub fn constant_time_eq_sha256(a: &str, b: &str) -> Result<bool, IntegrityError> {
    let a_bytes = a.trim().as_bytes();
    let b_bytes = b.trim().as_bytes();
    if a_bytes.len() != 64 || !a_bytes.iter().all(|c| c.is_ascii_hexdigit()) {
        return Err(IntegrityError::InvalidHex {
            expected_len: 64,
            value: a.to_string(),
        });
    }
    if b_bytes.len() != 64 || !b_bytes.iter().all(|c| c.is_ascii_hexdigit()) {
        return Err(IntegrityError::InvalidHex {
            expected_len: 64,
            value: b.to_string(),
        });
    }
    let mut diff: u8 = 0;
    for i in 0..64 {
        diff |= a_bytes[i].to_ascii_lowercase() ^ b_bytes[i].to_ascii_lowercase();
    }
    Ok(diff == 0)
}

/// Verifica el SHA-256 de `path` contra `expected_hex`. Devuelve el hash calculado.
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<String, IntegrityError> {
    let actual = sha256_file_streaming(path)?;
    let matches = constant_time_eq_sha256(&actual, expected_hex)?;
    if !matches {
        return Err(IntegrityError::Mismatch {
            path: path.display().to_string(),
            expected: expected_hex.trim().to_ascii_lowercase(),
            actual,
        });
    }
    Ok(actual)
}

/// Busca el hash SHA-256 de `target_filename` dentro de un contenido formato `SHA256SUMS.txt`.
pub fn lookup_sha256sum(contents: &str, target_filename: &str) -> Option<String> {
    let expected_name = target_filename.trim();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim().trim_start_matches('*');
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let file_only = Path::new(rest)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(rest);
        if file_only.eq_ignore_ascii_case(expected_name) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_name_contract_matches_installer_convention() {
        let names = release_asset_names("v2.0.0");
        assert_eq!(names.setup_exe, "SonoraSync_Setup_2.0.0-win64.exe");
        assert_eq!(names.engine_zip, "SonoraSync_Engine_2.0.0-win64.zip");
        assert_eq!(names.sums_txt, "SHA256SUMS.txt");
        assert_eq!(names.latest_json, "latest.json");
    }

    #[test]
    fn streaming_sha256_matches_known_vector() {
        let dir = std::env::temp_dir().join("ks_core_sha_test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("sample.bin");
        std::fs::write(&p, b"abc").unwrap();
        let digest = sha256_file_streaming(&p).unwrap();
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(verify_file_sha256(
            &p,
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        )
        .is_ok());
        assert!(verify_file_sha256(&p, &"0".repeat(64)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_sha256sums_lines() {
        let hash = "a".repeat(64);
        let txt = format!(
            "# comment\n{hash}  dist/SonoraSync_Engine_2.0.0-win64.zip\n{} *other.exe\n",
            "b".repeat(64)
        );
        assert_eq!(
            lookup_sha256sum(&txt, "SonoraSync_Engine_2.0.0-win64.zip"),
            Some(hash)
        );
        assert_eq!(lookup_sha256sum(&txt, "missing.zip"), None);
    }
}
