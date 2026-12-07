//! Núcleo puro en Rust para SonoraSync v2 Híbrida:
//! - Contratos de integridad SHA-256, rutas UTF-8 seguras y Job Objects Windows.
//! - Renderizado RGBA del disco CD giratorio, carátula acrílica y fondo desenfocado.
//! - Generación y recorte de subtítulos ASS / SRT / LRC.
//! - Extracción rápida en streaming de picos de forma de onda PCM.

pub mod cd_art;
pub mod dsp_fft;
pub mod dsp_sync;
pub mod integrity;
pub mod manifest;
pub mod paths;
pub mod subtitles;
pub mod utf8_safe;
pub mod waveform;
pub mod win_process;

/// Versión del workspace / aplicación nativa.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// URL oficial por defecto del manifiesto `latest.json` en GitHub Releases.
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/svs0z/SonoraSync/releases/latest/download/latest.json";
