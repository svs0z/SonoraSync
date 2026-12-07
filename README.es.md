<h1 align="center">SonoraSync</h1>

<p align="center">
  <strong>Aislamiento vocal IA 100 % local, alineación de letras al milisegundo y estudio karaoke MP4 para Windows.</strong>
</p>

<p align="center">
  <img src="assets/logo.png" alt="SonoraSync" width="104">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Versi%C3%B3n-3.0.0-18C995?style=flat-square" alt="Versión 3.0.0">
  <img src="https://img.shields.io/badge/Plataforma-Windows_10%2F11_x64-0F172A?style=flat-square" alt="Windows 10/11 x64">
  <img src="https://img.shields.io/badge/Releases-Firmados_Ed25519-42CFE0?style=flat-square" alt="Releases firmados con Ed25519">
  <img src="https://img.shields.io/badge/Privacidad-IA_100%25_Local-22C55E?style=flat-square" alt="IA 100% local">
</p>

<p align="center">
  <a href="https://github.com/svs0z/SonoraSync/releases/download/v3.0.0/SonoraSync_Setup_3.0.0-win64.exe">
    <img src="https://img.shields.io/badge/Descargar_para_Windows-5.0_MB_Setup-18C995?style=for-the-badge" alt="Descargar SonoraSync para Windows">
  </a>
</p>

<p align="center">
  🌐 <a href="README.md">English</a> | <strong>Español</strong> | <a href="USER_GUIDE.md">User Guide (EN)</a> | <a href="GUIA_DE_USO.md">Guía de uso (ES)</a> · <a href="CHANGELOG.md">Changelog</a> · <a href="SECURITY.md">Seguridad</a> · <a href="CONTRIBUTING.md">Contribuir</a>
</p>

<p align="center">
  <img src="assets/studio_preview.png" alt="SonoraSync Studio" width="900">
</p>

> [!WARNING]
> **¿Quieres el instalador listo para usar? Pulsa el botón de arriba.**
> El instalador (`~5,0 MB`) instala el cascarón nativo **Rust + Tauri v2** (`SonoraSync.exe`) y descarga o verifica el Motor IA modular (**`185 MB` ZIP**) y el paquete opcional **`video-tools` (`77 MB` ZIP)** mediante WinHTTP paralelo de 6 flujos + SHA-256 en el primer arranque.
> También disponible sin conexión en [**Releases**](https://github.com/svs0z/SonoraSync/releases/latest), junto a `SHA256SUMS.txt` y el manifiesto `latest.json` firmado con Ed25519.

## Novedades en SonoraSync 3.0.0

SonoraSync v3.0.0 da el salto a una **arquitectura modular, rescate vocal en grabaciones de móvil, renovación visual Graphite 3.0 y aceleración ONNX en NumPy puro**:

- **Componentes modulares (`ManifestV2` + Ed25519) y Motor de 185 MB**: separa `video-tools` (`FFmpeg + FFprobe`, `77 MB` ZIP) de `ai-engine` (`185 MB` ZIP tras eliminar PyAV, `sphn`, `hf_xet`, Tcl/Tk y pesos redundantes), verifica el manifiesto con **firma Ed25519**, resuelve dependencias automáticamente, mantiene una **caché privada aislada en `%LOCALAPPDATA%\SonoraSync\models`**, limpia los ZIP descargados, comprueba espacio libre en disco (`GetDiskFreeSpaceExW`) y añade un panel visual de **Componentes y almacenamiento**.
- **Rescate vocal para grabaciones de móvil o ambiente (`SEP-012` / `SEP-011`)**: activa automáticamente separación vocal de respaldo (o recuperación acotada por ASR directo en CPU/offline) cuando el VAD inicial detecta 0 tramos de voz sobre audio no silencioso —como vídeos grabados con teléfono de un altavoz— incluso con la separación manual desmarcada, manteniendo el rechazo inmediato del silencio digital.
- **Rueda cromática única unificada y Graphite 3.0 (Oscuro y Claro)**: consolida los tres selectores anteriores en una sola **rueda cromática HSV unificada** (anillo de tono + cuadrado S/V con caché offscreen) para resaltado, texto, halo y tema personalizado; ordena los pasos secuenciales (**`1 Canción` → `2 Letra` → `3 Sincronización` → `4 Editor` → `5 Video Studio` → `★ Recientes` → `6 Librería`**); y garantiza paridad de contraste en Modo Oscuro y Claro entre Lanzador y Studio.
- **Aceleración Silero ONNX en NumPy puro y núcleo Rust nativo (`sonorasync_native.dll`)**: inferencia ONNX Runtime directa (`<= 1e-6` de paridad), DTW en Rust nativo, descarga WinHTTP en 6 flujos, renderizado optimizado en `cd_art.rs`, color de halo `glow_color` independiente, **21 fuentes (`Brat`)** y **6 proporciones**.

## Arquitectura modular

| Componente | Stack | Papel en SonoraSync 3.0.0 |
|---|---|---|
| **Cascarón de escritorio (`SonoraSync.exe`)** | **Rust · Tauri v2 · HTML/CSS/JS** | Ventana nativa en Windows, verificador Ed25519 `ManifestV2`, descarga WinHTTP 6x y extracción 4 hilos |
| **Núcleo, FFI y CLI rápidos (`sonorasync-rs`, `sonorasync_native.dll`)** | **Rust** | Aceleración DSP, DLL DTW nativa, forma de onda, subtítulos `.ass` y CD acrílico |
| **Motor IA modular (`SonoraSyncEngine`)** | **Python · PyTorch · Demucs · MDX-Net · ONNX Silero · faster-whisper** | Paquete IA local de 185 MB con rescate vocal en grabaciones de móvil y servidor Studio |
| **Video Tools *(opcional)* (`video-tools`)** | **FFmpeg · FFprobe (77 MB ZIP)** | Demuxado rápido de vídeo y renderizado karaoke `.mp4` |
| **Validador abierto (`tools/validate_subtitles.py`)** | **Python (solo stdlib)** | Validador independiente sin conexión para `.lrc`, `.srt` y `.ass` |

## Inicio rápido y verificación de releases

1. Descarga **`SonoraSync_Setup_3.0.0-win64.exe`** (~5,0 MB) desde [**Releases**](https://github.com/svs0z/SonoraSync/releases/latest) y ejecútalo (sin permisos de administrador).
2. Verifica las sumas SHA-256 frente a `SHA256SUMS.txt` en PowerShell (consulta [SECURITY.md](SECURITY.md) para los detalles de firma Ed25519):

```powershell
Get-FileHash .\SonoraSync_Setup_3.0.0-win64.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

3. En el primer arranque, deja que `SonoraSync.exe` verifique e instale el Motor IA modular (**`185 MB` ZIP**) y el paquete opcional **`video-tools` (`77 MB` ZIP)** (o elige `SonoraSync_Engine_3.0.0-win64.zip` en local).

**SonoraSync te dice exactamente cuándo se canta y qué se canta.**

Analiza una canción o un vídeo completamente en tu ordenador y genera:

1. **Una línea de tiempo al milisegundo** con `VOZ`, `VOZ+INSTRUMENTAL`,
   `INSTRUMENTAL`, `SILENCIO` y `RUIDO`. Demucs `htdemucs` separa el stem vocal
   y un **VAD híbrido de Silero + energía del stem vocal** evita que las notas
   sostenidas, los vibratos y los melismas se corten antes de tiempo.
2. **La letra alineada y vídeo karaoke** cuando la aportas (o auto-subtítulos IA
   desde vídeo): `.lrc`, `.srt`, **`.ass` (barrido `\kf` + cuenta atrás `● ● ●`)**,
   `.json` y **vídeo `.mp4` karaoke (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)**. La alineación usa
   **stable-ts / faster-whisper sobre la pista vocal aislada** (con refinado
   fonético CTC opcional de 20 ms), con ~65 ms de error mediano en la medición
   del proyecto. No transcribe a ciegas, no inventa palabras, no traduce una
   intro larga al idioma equivocado ni repite estribillos.
3. **Un reporte `.txt`** que se abre perfectamente en el Bloc de notas, con todas
   las advertencias y todos los tiempos.

## Por qué SonoraSync frente a CapCut Pro / subtítulos automáticos ciegos

| | **SonoraSync** | CapCut Pro / auto-captions ciegos |
|---|---|---|
| Funciona en local | **Sí** | Normalmente nube o cuenta del editor |
| Precio | **Gratis** para uso personal, educativo y de evaluación | Herramientas de subtítulos avanzadas de pago |
| Separación vocal | **Demucs `htdemucs`** antes de analizar | Normalmente sobre la mezcla |
| ¿Inventa palabras? | **No**; avisa y marca estimaciones | El ASR puede alucinar, traducir mal o repetir estribillos |
| Introducciones largas | Instrumental, silencio o ruido | El ASR ciego puede inventar letra o traducciones |
| `.srt` palabra por palabra | **Sí**, para CapCut Free, DaVinci Resolve y Premiere Pro | Solo en algunos flujos de pago |
| `.ass` y vídeo MP4 karaoke | **`.ass` (`\kf` + cuenta atrás `● ● ●`)** y **exportación MP4 en 6 formatos (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)** | Atado a editores online |
| Letras para reproductores | `.lrc` y **LRC mejorado** (`<mm:ss.xx>`) para MusicBee, Navidrome, Plex, AIMP, foobar2000 | Normalmente solo subtítulos de vídeo |
| Tus datos | Se quedan en tu ordenador | Depende del servicio |

## Cómo se usa en la práctica

1. Abre `SonoraSync.exe`.
2. Arrastra la canción o el vídeo a la ventana o elígela con el selector de Windows.
3. Pega la letra, carga un `.lrc` / `.txt` / `.srt`, búscala en LRCLIB o déjala vacía para auto-subtítulos IA.
4. Elige el preset de precisión, el refinado fonético CTC opcional y los archivos de salida.
5. Pulsa **Sincronizar**.
6. Revisa la línea de tiempo: la onda real muestra la amplitud, los bloques verdes son las líneas y la banda cian es la voz detectada. Ajusta en el editor con **Tap-Sync (`T`)** o **bucle por línea**.
7. Guarda `.lrc`, `.srt`, **`.ass`** y `.json`, exporta un **vídeo karaoke MP4 (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)**, o pulsa **Copiar LRC** / **Copiar SRT**.

### Lo más útil de Studio

- **Compatibilidad con vídeos (`.mp4`, `.mov`, `.mkv`, `.webm`, `.avi`, `.m4v`)**, **Subtítulos automáticos con IA (sin necesidad de letra)** y **Extraer audio (`.wav`)** + **Separar voz y fondo (`_vocals.wav` / `_no_vocals.wav`)**.
- **Exportación `.ass` karaoke (`\kf` palabra por palabra + cuenta atrás automática `● ● ●`)** tras intros o pausas instrumentales ≥ 3,5–4 s.
- **Exportador de vídeo karaoke MP4 (`16:9`, `9:16`, `1:1`, `4:5`, `4:3`, `21:9`)** sobre el vídeo original, carátula difuminada o fondo oscuro, eligiendo audio original, instrumental o solo voz.
- Casillas **SRT palabra por palabra (CapCut / Reels / TikTok)** y **LRC mejorado** (`<mm:ss.xx>`).
- Escenario karaoke en vivo con **resaltado palabra por palabra**, **cuenta atrás `● ● ●`** y **pantalla completa (`F`)**.
- **Forma de onda real** en el reproductor de 56 barras y en la línea de tiempo (junto a la **banda cian de voz detectada** debajo de los bloques verdes).
- **Tap-Sync (`T`)**, **bucle por línea**, resaltado de baja confianza y **refinado fonético CTC opcional de 20 ms**.
- **Drag & Drop real** de audio, vídeo y letra sobre la ventana.
- **Copiar LRC** / **Copiar SRT** al portapapeles.
- Cuatro idiomas: English, Español, Português y Français.

## Validador abierto de subtítulos (`tools/validate_subtitles.py`)

Este escaparate público incluye una utilidad Python independiente sin dependencias externas ([`tools/validate_subtitles.py`](tools/validate_subtitles.py)) para validar la sintaxis, monotonicidad y etiquetas `\kf` de tus archivos `.lrc`, `.srt` y `.ass`:

```bash
python tools/validate_subtitles.py cancion.lrc cancion.srt cancion.ass
```

## Requisitos

- Windows 10 u 11, 64 bits.
- ~535 MB base (`SonoraSync` 13 MB + Motor IA modular 518 MB) + ~211 MB opcional de Video Tools + ~1,5–2,1 GB en cachés de modelos al usarse.
- Internet solo la primera vez, para descargar componentes y modelos. Después funciona sin
  conexión.
- No hace falta Python, ni ffmpeg, ni permisos de administrador para usar `SonoraSync.exe`.

## Instalación

1. Descarga **`SonoraSync_Setup_3.0.0-win64.exe`** (~5,0 MB) desde Releases y ejecútalo.
2. En el primer arranque, deja que SonoraSync descargue el Motor IA modular verificado con SHA-256 (**`185 MB` ZIP**) y el paquete opcional **`video-tools` (`77 MB` ZIP)** o elige `SonoraSync_Engine_3.0.0-win64.zip` en local.
3. Carga una canción o vídeo y disfruta de SonoraSync Studio.

La primera canción tarda unos minutos (descarga de modelos y Demucs). Repetir la
misma canción tarda segundos gracias a la caché.

## Precisión medida

- Mecánica del pipeline contra verdad sintética exacta: **±50 ms**, y el único
  desvío es exactamente el padding configurado.
- Concordancia con la implementación oficial de Silero sobre música real:
  **0,13 s en 45 s** (0,3 %).
- Alineación real de letra en la medición del proyecto: **~65 ms de error
  mediano**, con una línea de un estribillo repetido a 12,7 s. Ningún alineador
  automático es perfecto; por eso SonoraSync incluye editor visual y nunca
  oculta los resultados dudosos.

## Documentación y seguridad

- [Guía de uso completa (Español)](GUIA_DE_USO.md)
- [Read this README in English](README.md)
- [Complete user guide (English)](USER_GUIDE.md)
- [Changelog](CHANGELOG.md)
- [Política de seguridad y verificación](SECURITY.md)

## Licencia

**Software propietario — todos los derechos reservados.** Se permite el uso
personal, educativo y de evaluación. No se permite el uso comercial, la venta, la
redistribución ni publicar una versión modificada como propia. Consulta
`LICENSE` en el paquete o repositorio.
