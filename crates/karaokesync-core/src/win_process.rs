//! Vacunas para lanzamiento de procesos en Windows:
//! - Cero combinación `DETACHED_PROCESS | CREATE_NO_WINDOW` en `powershell.exe`.
//! - Aislamiento de `PSModulePath` al lanzar PowerShell 5.1 desde `pwsh 7`.
//! - Cero interpolación de rutas en comandos PowerShell (solo env vars + `-LiteralPath`).
//! - Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) para cerrar el motor IA
//!   hijo automáticamente al cerrarse la aplicación padre.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use thiserror::Error;

/// Flags oficiales de creación de procesos Windows (`winbase.h`).
pub const DETACHED_PROCESS: u32 = 0x0000_0008;
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Combinación obligatoria para lanzar `powershell.exe` 5.1 de consola oculta sin
/// que aborte silenciosamente con RC=0 sin ejecutar `-Command`.
pub const POWERSHELL_HIDDEN_FLAGS: u32 = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;

/// Combinación exclusiva para ejecutables GUI independientes (p.ej. setup Inno).
pub const GUI_DETACHED_FLAGS: u32 = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("fallo lanzando proceso {cmd}: {source}")]
    Spawn {
        cmd: String,
        #[source]
        source: std::io::Error,
    },
    #[error("el proceso terminó con código de error {code:?}: {detail}")]
    NonZeroExit { code: Option<i32>, detail: String },
    #[error("fallo en Job Object de Windows: {0}")]
    JobObject(String),
}

/// Construye un `Command` para ejecutar `powershell.exe` 5.1 con la vacuna de
/// `PSModulePath` eliminado, `Stdio::null()` y `POWERSHELL_HIDDEN_FLAGS`.
pub fn build_clean_powershell5_command(script: &str) -> Command {
    #[cfg(windows)]
    let ps_exe = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    #[cfg(not(windows))]
    let ps_exe = "powershell";

    let mut cmd = Command::new(ps_exe);
    cmd.env_remove("PSModulePath")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ]);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(POWERSHELL_HIDDEN_FLAGS);
    }
    cmd
}

/// Verifica el SHA-256 de `file_path` usando PowerShell 5.1 + `.NET` puro
/// (`[System.Security.Cryptography.SHA256]::Create()`), pasando rutas y hashes
/// exclusivamente por variables de entorno y usando `-LiteralPath`.
pub fn verify_sha256_powershell_net(
    file_path: &Path,
    expected_sha256: &str,
    marker_path: Option<&Path>,
) -> Result<(), ProcessError> {
    let script = r#"
$ErrorActionPreference = 'Stop'
$p = $env:KS_UPD_PATH
$expected = $env:KS_UPD_SHA.Trim().ToLowerInvariant()
if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw 'Missing target file' }
$sha = [System.Security.Cryptography.SHA256]::Create()
$fs = [System.IO.File]::OpenRead($p)
try {
    $hashBytes = $sha.ComputeHash($fs)
} finally {
    $fs.Dispose()
    $sha.Dispose()
}
$actual = ([System.BitConverter]::ToString($hashBytes) -replace '-', '').ToLowerInvariant()
if ($actual -ne $expected) { throw "Hash mismatch: $actual" }
if ($env:KS_UPD_MARKER) {
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($env:KS_UPD_MARKER, $actual, $utf8NoBom)
}
"#;

    let mut cmd = build_clean_powershell5_command(script);
    cmd.env("KS_UPD_PATH", file_path)
        .env("KS_UPD_SHA", expected_sha256);
    if let Some(marker) = marker_path {
        cmd.env("KS_UPD_MARKER", marker);
    } else {
        cmd.env_remove("KS_UPD_MARKER");
    }

    let status = cmd.status().map_err(|source| ProcessError::Spawn {
        cmd: "powershell.exe".to_string(),
        source,
    })?;
    if !status.success() {
        return Err(ProcessError::NonZeroExit {
            code: status.code(),
            detail: "verificación PowerShell/.NET SHA-256 fallida".to_string(),
        });
    }
    Ok(())
}

/// Lanza un instalador GUI independiente (como Inno Setup en modo `/SILENT` o interactivo)
/// usando `GUI_DETACHED_FLAGS`.
pub fn launch_gui_installer(installer_path: &Path, extra_args: &[&str]) -> Result<Child, ProcessError> {
    let mut cmd = Command::new(installer_path);
    cmd.args(extra_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(GUI_DETACHED_FLAGS);
    }
    cmd.spawn().map_err(|source| ProcessError::Spawn {
        cmd: installer_path.display().to_string(),
        source,
    })
}

/// Guarda un `HANDLE` de Windows Job Object configurado con
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` para garantizar que el motor IA hijo
/// muera automáticamente si la app Tauri se cierra o falla.
#[cfg(windows)]
pub struct ChildJobGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for ChildJobGuard {}
#[cfg(windows)]
unsafe impl Sync for ChildJobGuard {}

#[cfg(windows)]
impl ChildJobGuard {
    pub fn attach(child: &Child) -> Result<Self, ProcessError> {
        use std::mem::{size_of, zeroed};
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(ProcessError::JobObject(format!(
                    "CreateJobObjectW falló: {}",
                    std::io::Error::last_os_error()
                )));
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok_set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok_set == 0 {
                let err = std::io::Error::last_os_error();
                CloseHandle(job);
                return Err(ProcessError::JobObject(format!(
                    "SetInformationJobObject falló: {err}"
                )));
            }

            let proc_handle = child.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
            let ok_assign = AssignProcessToJobObject(job, proc_handle);
            if ok_assign == 0 {
                let err = std::io::Error::last_os_error();
                CloseHandle(job);
                return Err(ProcessError::JobObject(format!(
                    "AssignProcessToJobObject falló: {err}"
                )));
            }

            Ok(Self { handle: job })
        }
    }
}

#[cfg(windows)]
impl Drop for ChildJobGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(not(windows))]
pub struct ChildJobGuard;

#[cfg(not(windows))]
impl ChildJobGuard {
    pub fn attach(_child: &Child) -> Result<Self, ProcessError> {
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrity::sha256_file_streaming;

    #[test]
    fn powershell_flags_never_combine_detached_and_no_window() {
        assert_eq!(POWERSHELL_HIDDEN_FLAGS & DETACHED_PROCESS, 0);
        assert_ne!(POWERSHELL_HIDDEN_FLAGS & CREATE_NO_WINDOW, 0);
        assert_ne!(POWERSHELL_HIDDEN_FLAGS & CREATE_NEW_PROCESS_GROUP, 0);
    }

    #[cfg(windows)]
    #[test]
    fn powershell5_executes_net_sha256_in_path_with_spaces() {
        let dir = std::env::temp_dir().join("KaraokeSync PS Test Dir");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let target = dir.join("payload file.bin");
        let marker = dir.join("marker ok.txt");
        std::fs::write(&target, b"KaraokeSync v2 Hybrid Windows PowerShell test").unwrap();

        let expected = sha256_file_streaming(&target).unwrap();
        verify_sha256_powershell_net(&target, &expected, Some(&marker)).unwrap();

        let written = std::fs::read_to_string(&marker).unwrap();
        assert_eq!(written.trim(), expected);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
