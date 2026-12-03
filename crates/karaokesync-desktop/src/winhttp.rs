//! Cliente HTTPS nativo de Windows (WinHTTP / Schannel TLS del SO).
//!
//! Cumple todas las garantías de seguridad del playbook:
//! - Validación TLS nativa del sistema (jamás se desactiva verificación de certificados).
//! - `WINHTTP_OPTION_REDIRECT_POLICY_NEVER` + validación manual de cada salto 30x
//!   contra la allowlist HTTPS estricta (`karaokesync_core::manifest`).
//! - Descarga en streaming con buffer de 64 KB (memoria acotada).

use karaokesync_core::manifest::{validate_https_download_url, ManifestError};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HttpError {
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    #[error("demasiadas redirecciones HTTP (>{0})")]
    TooManyRedirects(usize),
    #[error("error HTTP {status} en {url}")]
    HttpStatus { status: u32, url: String },
    #[error("error de E/S escribiendo {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("error de WinHTTP ({op}): {message}")]
    WinHttp { op: &'static str, message: String },
}

pub fn fetch_https_text(url: &str, offline_mode: bool) -> Result<String, HttpError> {
    if offline_mode {
        return Err(ManifestError::OfflineModeEnabled.into());
    }
    let bytes = fetch_https_internal(url, None, |_, _| {})?;
    String::from_utf8(bytes).map_err(|e| HttpError::WinHttp {
        op: "utf8",
        message: e.to_string(),
    })
}

pub fn download_https_to_file<F>(
    url: &str,
    dest_path: &Path,
    offline_mode: bool,
    mut on_progress: F,
) -> Result<u64, HttpError>
where
    F: FnMut(u64, Option<u64>),
{
    if offline_mode {
        return Err(ManifestError::OfflineModeEnabled.into());
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| HttpError::Io {
            path: parent.display().to_string(),
            source,
        })?;
    }
    let file = File::create(dest_path).map_err(|source| HttpError::Io {
        path: dest_path.display().to_string(),
        source,
    })?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    let _ = fetch_https_internal(url, Some(&mut writer), &mut on_progress)?;
    writer.flush().map_err(|source| HttpError::Io {
        path: dest_path.display().to_string(),
        source,
    })?;
    let meta = std::fs::metadata(dest_path).map_err(|source| HttpError::Io {
        path: dest_path.display().to_string(),
        source,
    })?;
    Ok(meta.len())
}

#[cfg(windows)]
fn fetch_https_internal<F>(
    initial_url: &str,
    mut sink: Option<&mut BufWriter<File>>,
    mut on_progress: F,
) -> Result<Vec<u8>, HttpError>
where
    F: FnMut(u64, Option<u64>),
{
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_CONTENT_LENGTH,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    };

    struct HandleGuard(*mut c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_err(op: &'static str) -> HttpError {
        HttpError::WinHttp {
            op,
            message: std::io::Error::last_os_error().to_string(),
        }
    }

    const MAX_REDIRECTS: usize = 8;
    let ua = to_wide_null("SonoraSync/2.0 (Windows; WinHTTP)");
    let session_raw = unsafe {
        WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if session_raw.is_null() {
        return Err(last_err("WinHttpOpen"));
    }
    let session = HandleGuard(session_raw);
    unsafe {
        WinHttpSetTimeouts(session.0, 10_000, 15_000, 15_000, 120_000);
    }

    let mut current_url = initial_url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        let parsed = validate_https_download_url(&current_url)?;
        let host_w = to_wide_null(&parsed.host);
        let conn_raw = unsafe { WinHttpConnect(session.0, host_w.as_ptr(), parsed.port, 0) };
        if conn_raw.is_null() {
            return Err(last_err("WinHttpConnect"));
        }
        let conn = HandleGuard(conn_raw);

        let verb_w = to_wide_null("GET");
        let path_w = to_wide_null(&parsed.path_and_query);
        let req_raw = unsafe {
            WinHttpOpenRequest(
                conn.0,
                verb_w.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if req_raw.is_null() {
            return Err(last_err("WinHttpOpenRequest"));
        }
        let req = HandleGuard(req_raw);

        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        let ok_opt = unsafe {
            WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&raw const never).cast(),
                size_of::<u32>() as u32,
            )
        };
        if ok_opt == 0 {
            return Err(last_err("WinHttpSetOption(REDIRECT_POLICY_NEVER)"));
        }

        let ok_send = unsafe {
            WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0)
        };
        if ok_send == 0 {
            return Err(last_err("WinHttpSendRequest"));
        }
        let ok_recv = unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) };
        if ok_recv == 0 {
            return Err(last_err("WinHttpReceiveResponse"));
        }

        let mut status: u32 = 0;
        let mut status_len = size_of::<u32>() as u32;
        let ok_status = unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&raw mut status).cast(),
                &raw mut status_len,
                std::ptr::null_mut(),
            )
        };
        if ok_status == 0 {
            return Err(last_err("WinHttpQueryHeaders(STATUS_CODE)"));
        }

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS {
                return Err(HttpError::TooManyRedirects(MAX_REDIRECTS));
            }
            let mut needed_bytes: u32 = 0;
            unsafe {
                WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_LOCATION,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    &raw mut needed_bytes,
                    std::ptr::null_mut(),
                );
            }
            if needed_bytes == 0 {
                return Err(HttpError::HttpStatus {
                    status,
                    url: current_url,
                });
            }
            let mut buf_u16 = vec![0u16; (needed_bytes as usize / 2) + 2];
            let ok_loc = unsafe {
                WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_LOCATION,
                    std::ptr::null(),
                    buf_u16.as_mut_ptr().cast(),
                    &raw mut needed_bytes,
                    std::ptr::null_mut(),
                )
            };
            if ok_loc == 0 {
                return Err(last_err("WinHttpQueryHeaders(LOCATION)"));
            }
            let chars = (needed_bytes as usize / 2).min(buf_u16.len());
            let next_loc = String::from_utf16_lossy(&buf_u16[..chars])
                .trim_end_matches('\0')
                .trim()
                .to_string();
            // Valida cada salto contra nuestra allowlist HTTPS estricta.
            validate_https_download_url(&next_loc)?;
            current_url = next_loc;
            continue;
        }

        if !(200..300).contains(&status) {
            return Err(HttpError::HttpStatus {
                status,
                url: current_url,
            });
        }

        let mut content_len: u64 = 0;
        let mut len_buf = [0u16; 32];
        let mut len_bytes = (len_buf.len() * 2) as u32;
        let total_opt = unsafe {
            let ok_len = WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CONTENT_LENGTH,
                std::ptr::null(),
                len_buf.as_mut_ptr().cast(),
                &raw mut len_bytes,
                std::ptr::null_mut(),
            );
            if ok_len != 0 {
                let s = String::from_utf16_lossy(&len_buf[..(len_bytes as usize / 2)])
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
                s.parse::<u64>().ok()
            } else {
                None
            }
        };
        if let Some(t) = total_opt {
            content_len = t;
        }
        let _ = content_len;

        let mut memory_out = if sink.is_none() {
            Vec::with_capacity(32 * 1024)
        } else {
            Vec::new()
        };
        let mut downloaded: u64 = 0;
        let mut chunk = vec![0u8; 64 * 1024];

        loop {
            let mut available: u32 = 0;
            let ok_avail = unsafe { WinHttpQueryDataAvailable(req.0, &raw mut available) };
            if ok_avail == 0 {
                return Err(last_err("WinHttpQueryDataAvailable"));
            }
            if available == 0 {
                break;
            }
            let to_read = (available as usize).min(chunk.len()) as u32;
            let mut read_bytes: u32 = 0;
            let ok_read = unsafe {
                WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), to_read, &raw mut read_bytes)
            };
            if ok_read == 0 {
                return Err(last_err("WinHttpReadData"));
            }
            if read_bytes == 0 {
                break;
            }
            let slice = &chunk[..read_bytes as usize];
            if let Some(writer) = sink.as_deref_mut() {
                writer.write_all(slice).map_err(|source| HttpError::Io {
                    path: "download_stream".to_string(),
                    source,
                })?;
            } else {
                memory_out.extend_from_slice(slice);
            }
            downloaded += read_bytes as u64;
            on_progress(downloaded, total_opt);
        }

        return Ok(memory_out);
    }

    Err(HttpError::TooManyRedirects(MAX_REDIRECTS))
}

#[cfg(not(windows))]
fn fetch_https_internal<F>(
    _initial_url: &str,
    _sink: Option<&mut BufWriter<File>>,
    _on_progress: F,
) -> Result<Vec<u8>, HttpError>
where
    F: FnMut(u64, Option<u64>),
{
    Err(HttpError::WinHttp {
        op: "platform",
        message: "WinHTTP solo está disponible en Windows".to_string(),
    })
}
