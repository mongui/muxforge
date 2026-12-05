# MuxForge

Aplicación de escritorio para Windows que **remultiplexa** vídeos sin recodificar, al estilo de
MKVToolNix pero apoyada en ffmpeg.

- Carga un archivo principal y añade pistas de otros archivos.
- Quita, reordena y edita pistas: idioma, título, predeterminada, forzada y retraso.
- Edita capítulos, adjuntos (fuentes, carátula) y metadatos generales.
- Genera MP4, MKV, AVI, MOV, WebM, TS o M4A con `-c copy` (más conversiones baratas de subtítulos
  de texto) y extrae pistas sueltas.
- Reproductor integrado (libmpv) e interfaz en es, en, de, fr, it, zh y ja.

## Requisitos

- `ffmpeg.exe` y `ffprobe.exe` junto al ejecutable (o en el PATH).
- Opcional: `libmpv-2.dll` para el reproductor.

Si faltan, la aplicación ofrece descargarlos desde GitHub (FFmpeg-Builds y mpv).

## Compilar

```bash
cargo build --release   # target/release/muxforge.exe
cargo test
```

Requiere Rust 1.85+ (edition 2024).
