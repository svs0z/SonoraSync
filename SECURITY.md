# Security Policy

## Release Integrity & Verification

Every official Windows release of **SonoraSync** (`v3.0.0`+) ships with cryptographic integrity guarantees verified natively by `SonoraSync.exe` and `sonorasync-rs.exe`:

1. **Ed25519 Signed Manifests (`latest.json`, Schema v2)**:
   - Release manifests are signed with SonoraSync's offline release private key (`sonorasync-release-ed25519-v1`) using canonical binary payload framing (`sonorasync-manifest-v2\n`).
   - `SonoraSync.exe` embeds the official Ed25519 public key (`OFFICIAL_MANIFEST_PUBKEY_HEX`) and strictly rejects unsigned or tampered `schema_version >= 2` manifests.
2. **Strict HTTPS Allowlist & Redirect Policy**:
   - Component downloads (`ai-engine`, `video-tools`) enforce `https://` on port `443` only, disallow embedded credentials, and validate every host against an explicit GitHub release allowlist (`github.com`, `api.github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`, `github-releases.githubusercontent.com`) with manual redirect validation (`WINHTTP_OPTION_REDIRECT_POLICY_NEVER`).
3. **Streaming SHA-256 Verification (`SHA256SUMS.txt`)**:
   - All release archives (`SonoraSync_Setup_3.0.0-win64.exe`, `SonoraSync_Engine_3.0.0-win64.zip`, `SonoraSync_VideoTools_3.0.0-win64.zip`) are verified with streaming SHA-256 and constant-time digest comparison before extraction.

### Manual Verification (PowerShell)

You can independently verify downloaded release files against `SHA256SUMS.txt` from the release assets:

```powershell
Get-FileHash .\SonoraSync_Setup_3.0.0-win64.exe -Algorithm SHA256
Get-FileHash .\SonoraSync_Engine_3.0.0-win64.zip -Algorithm SHA256
Get-FileHash .\SonoraSync_VideoTools_3.0.0-win64.zip -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

`SonoraSync.exe` automatically validates the Ed25519 signature of `latest.json` against its embedded release public key (`sonorasync-release-ed25519-v1`: `b17b10e96d18f8e19e5bfcc58196528cd419cdb6ae8a88e9a0a051bfce0c2c91`) and checks every downloaded archive against its SHA-256 digest before extraction.

> **Windows SmartScreen note:** Unsigned community/indie `.exe` installers may initially trigger a Windows SmartScreen prompt until publisher reputation builds up. Always verify the SHA-256 digest against the official release `SHA256SUMS.txt` before running.

---

## Privacy & Local Processing Model

- **100% Local Media Processing:** Audio, video, and lyrics files never leave your computer during VAD, vocal separation, alignment, editing, or MP4 rendering.
- **Network Access:** Network requests occur only when you explicitly download components/AI models on first setup or perform an on-demand LRCLIB lyrics lookup.
- **Isolated Storage:** AI weights and components are isolated under `%LOCALAPPDATA%\SonoraSync\models`, `%LOCALAPPDATA%\SonoraSync\engine`, and `%LOCALAPPDATA%\SonoraSync\components` (plus preferences in `%APPDATA%\SonoraSync\config.json`), never modifying or deleting global user caches belonging to other applications.
- **Path Traversal & Process Guards:** Component IDs and ZIP extraction paths are validated against traversal escapes, and child engine processes are bound to Windows Job Objects for clean termination on exit.

---

## Reporting a Vulnerability

If you discover a security issue in SonoraSync (manifest verification bypass, path traversal, unsafe subprocess handling, or supply-chain defect):

1. **Do not** disclose exploit details in public issues before a fix is available.
2. Open a **GitHub Security Advisory** (Private Vulnerability Reporting) on the official repository:
   - `https://github.com/svs0z/SonoraSync/security/advisories/new`
3. Include affected version, reproduction steps, and expected vs. actual behavior.
4. You will receive an acknowledgment as soon as possible, and confirmed fixes will be documented in `CHANGELOG.md` and shipped in a signed release manifest.
