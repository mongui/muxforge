# MuxForge — guía del proyecto

Referencia para retomar el trabajo sin releer todo el código. Mantenerla al día cuando cambie la
arquitectura (módulos, trait de formatos, flujo de ffmpeg, cómo se prueba).

## Qué es

Aplicación de escritorio (Windows, ventana sin consola) para **remultiplexar** vídeos sin
recodificar, estilo MKVToolNix pero sobre ffmpeg: cargar un archivo principal, añadir pistas de
otros archivos, quitar/reordenar/editar pistas (idioma, título, predeterminada, forzada, retraso),
editar capítulos, adjuntos (fuentes, carátula) y metadatos generales, y generar un archivo nuevo en
otro contenedor. También extrae pistas sueltas a archivos.

- Alcance actual: solo copia de streams (`-c copy`) más conversiones baratas de subtítulos de
  texto (p. ej. SRT/ASS→`mov_text` en MP4, `mov_text`→SRT en MKV, →WebVTT en WebM).
- **Pendiente**: sección de transcodificación (recordárselo al usuario cuando la app esté casi
  terminada). Punto de enganche: `CodecSupport` en `src/formats/mod.rs`.
- Comentarios y docs **en español**. Interfaz **multiidioma** (es, en, de, fr, it, zh, ja):
  el texto español es la clave, `i18n::t("…")` / `tf("… {0}", &[&x])`; traducciones en
  `src/i18n/texts.rs` (filas `[es,en,de,fr,it,zh,ja]`). Todo texto nuevo de UI pasa por `t`/`tf` y
  necesita su fila: un test busca los literales `t("`/`tf("` y comprueba filas y `{n}`. Textos que
  no son literal en `t(` (cabeceras de tablas, `FIELDS`, motivos `Unsupported`, nombres de
  `LANGUAGES`) se traducen con `t(var)` y también necesitan fila (no lo detecta el test).
  Fuentes CJK del sistema (`i18n::install_fonts`). Idioma inicial: config, si no el del sistema.
  Números con coma decimal (`768,0 MB`, `23,976 fps`).
- Configuración en `muxforge.ini` **junto al exe** (`config.rs`, nada en APPDATA): `language=`.
- `download.rs`: si faltan ffmpeg.exe/ffprobe.exe (o libmpv-2.dll), modal que pide permiso y
  explica para qué sirven; descarga el último release de GitHub (FFmpeg-Builds/FFmpeg-Builds,
  mpv-player/mpv) con `curl.exe` del sistema, extrae solo esos archivos con `tar.exe` junto al exe
  y borra el zip. Las cachés de `tools`/`player` solo guardan éxitos, así no hace falta reiniciar.
- Icono: `assets/make_icon.ps1` genera `icon.png/.ico/icon_64.rgba`; `build.rs` (winresource).

**No hay** base de datos (ni MongoDB ni otra), ni Maven, ni Java. Es Rust puro + ffmpeg externo.
No hay persistencia: el estado vive en memoria mientras la ventana está abierta.

## Stack y entorno

- Rust edition 2024 (usa `let` chains: `if let … && …`). Toolchain local: cargo/rustc 1.98.1.
- Dependencias (`Cargo.toml`): `eframe`/`egui` 0.36.2, `egui_extras` 0.36.2 (TableBuilder),
  `rfd` 0.17 (diálogos nativos de archivo), `libloading` (cargar libmpv en tiempo de ejecución), `serde` + `serde_json` (parsear ffprobe), `anyhow`.
- eframe con `default-features = false` y features `accesskit, default_fonts, glow, wayland, x11`:
  - Renderer **glow (OpenGL)**, no wgpu: binario 7 MB vs 13 MB, 147 vs 190 crates, y el backend
    Vulkan de wgpu **se cuelga (segfault) en este PC**. No volver a wgpu.
  - Sin `links` (webbrowser) ni `web_screen_reader`.
  - `accesskit` se mantiene: permite probar la GUI por UI Automation.
- Perfil release: `lto = true`, `codegen-units = 1`, `strip = true`.
- `libmpv-2.dll` (reproductor, ~150 MB, compilación de shinchiro/mpv-winbuild-cmake, no versionada) también en la raíz. Sin ella todo funciona salvo el reproductor, que muestra el aviso. (no versionados, ~210 MB cada uno).
- Git: rama `master`, todavía **sin commits** (todo sin seguimiento). Rama principal declarada: `main`.
- `.gitignore`: `/target`, `/ffmpeg.exe`, `/ffprobe.exe`, `*.mp4`, `*.mkv`.

## Compilar, ejecutar, probar

```bash
cargo build                 # debug
cargo run                   # abre la ventana; ffmpeg se encuentra subiendo desde target/debug
cargo run -- "C:\ruta\video.mp4"   # archivos por línea de comandos = como soltarlos (reemplazan el principal)
cargo build --release       # target/release/muxforge.exe
cargo test                  # 29 tests unitarios (sin ffmpeg), 4 e2e ignorados
```

Tests e2e (ffmpeg real, `#[ignore]`, en `src/mux/mod.rs` módulo `e2e`), desde PowerShell:

```powershell
$env:MUXFORGE_SAMPLE="$PWD\Belzebubs - 1x01 - Limbo.mp4"   # desde la raíz del proyecto
$env:MUXFORGE_COVER="...\cover.jpg"; $env:MUXFORGE_FONT="...\fuente.ttf"   # solo remux_sample_extras
cargo test -- --ignored --nocapture
```

- `remux_sample`: escribe `<muestra>-new.mp4` (se sobrescribe en cada ejecución).
- `remux_sample_other_formats` (mkv, avi), `remux_sample_extras` (mp4, mkv, mov, ts, m4a),
  `extract_sample_tracks`: escriben salidas temporales y las borran.

**Espacio en disco escaso**: la muestra `Belzebubs - 1x01 - Limbo.mp4` (~768 MB, h264+aac, mov_text)
está en la raíz. Usar solo esa y una única salida `-new.mp4` sobrescrita; nada de montones de vídeos.
Archivos pequeños sintéticos (srt, clips lavfi cortos) en el scratchpad y borrarlos al acabar.

### Probar la GUI

Manejarla por **UI Automation** (AccessKit expone los botones por nombre: "▶ Iniciar",
"➕ Añadir pistas…", pestañas "Pistas (N)"…) y hacer capturas con `PrintWindow`. **No inyectar
clics de ratón**: mueven el cursor del usuario y son frágiles.

## Estructura (`src/`, ~4200 líneas)

| Archivo | Papel |
|---|---|
| `main.rs` | `#![windows_subsystem = "windows"]`, declara módulos, `eframe::run_native` (1280×760, mín. 900×500, drag&drop). |
| `tools.rs` | `Tool::{Ffmpeg, Ffprobe}`: localiza el ejecutable (cacheado en `OnceLock`) junto al exe y 4 carpetas padre, cwd y PATH. `command()` → `Command` con stdin nulo y `CREATE_NO_WINDOW`. |
| `media/mod.rs` | Modelo leído de ffprobe: `MediaInfo` (path, formato, duración, tamaño, tags en minúsculas, capítulos, streams), `StreamInfo` (index, `TrackKind`, codec, details, language, title, default, forced, cover), `TrackKind::{Video, Audio, Subtitle, Data, Attachment}`. Listas de extensiones para diálogos. `format_duration`, `format_size`. |
| `media/probe.rs` | `probe(path)` / `probe_chapters(path)`: `ffprobe -v error -print_format json -show_format -show_streams -show_chapters`, deserializa structs `Raw*` con `#[serde(default)]`. Título de pista = `title` o `handler_name` no genérico. Carátula = vídeo con disposición `attached_pic`. |
| `project.rs` | Estado editable: `Project` (main, tracks, metadata, attachments, chapters, include_chapters, keep_metadata, output, `next_id`, `synced_format`) y `Track` (id, origin Main/External, path, file_duration, stream, enabled, language, title, default, forced, delay_ms). |
| `formats/` | Contenedores de salida: trait `ContainerFormat` + un archivo por formato. |
| `mux/mod.rs` | `FfmpegJob { args, duration, output, files }`, `command_line()` legible, `base_args()`, trait `PushArgs`, tests e2e. |
| `mux/plan.rs` | `build(&Project) -> Result<FfmpegJob, Vec<String>>`: valida y genera los argumentos del remux. |
| `mux/runner.rs` | `spawn(job, on_event)`: escribe `job.files`, lanza ffmpeg, hilos lectores de stdout (progreso) y stderr (log); `RunningJob::cancel()` mata el proceso. Eventos `JobEvent::{Progress(f32), Log, Finished(Result<(), String>)}`. |
| `mux/extract.rs` | Extraer una pista: `target_for(track)` (extensión, muxer, conversión opcional), `suggested_file_name` (`Peli.pista3.spa.srt`), `build`. |
| `chapters.rs` | `Chapter { start: f64, title }` (fin = inicio del siguiente). Tiempos `format_time`/`parse_time`, `normalize` (ordenar + quitar duplicados), `generate(intervalo, duración)`, `renumber`, OGM (`CHAPTER01=…`/`CHAPTER01NAME=…`) lectura/escritura, `to_ffmetadata` con escapado. |
| `metadata.rs` | `FIELDS` (title, artist, date, genre, comment, description, copyright + iTunes: show, season_number, episode_sort, episode_id, network). `Metadata = BTreeMap<&'static str, String>`. |
| `attachments.rs` | `Attachment { id, path, name, mime, size }`. Extensiones que se tratan como adjunto al soltar (fuentes e imágenes). MIME de fuentes **antiguos** (`application/x-truetype-font`) para que ffmpeg vea códec `ttf`. `is_cover_image()` = JPEG/PNG. |
| `language.rs` | `LANGUAGES` (ISO 639-2/B + nombre español + alias 639-1/639-2T/inglés/español sin tildes), `UNDEFINED = "und"`, `find`, `display` ("spa — Español"), `hints_from_path` (idioma y "forced" de los últimos 3 segmentos del nombre: `Peli.es.forced.srt`). |
| `checks.rs` | `review(&Project) -> Vec<String>`: avisos no bloqueantes (sin idioma, varias predeterminadas, pistas más largas que el vídeo +2 s, ASS pierde estilos, capítulos desordenados/fuera de rango, adjuntos/metadatos que el formato no guarda). |
| `ui/mod.rs` | `MuxForgeApp` (ventana principal, mensajes, trabajos, diálogos). |
| `player/mpv.rs` | FFI mínimo con libmpv vía `libloading` (`Mpv`: opciones, `command`, `set`, `get_f64/i64/string`, `next_event`, render OpenGL a un FBO propio; `get_proc_address` con `wglGetProcAddress` + `opengl32.dll`). Sin `FLIP_Y`: la textura queda con el origen arriba, como espera egui. | Tabla de pistas (12 columnas) y `Selection` (multiselección: clic, Ctrl+clic, Mayús+clic/flecha con ancla y cursor; `scroll_to` tras usar el teclado). |
| `ui/chapters_tab.rs` | `ChaptersTab` (añadir, quitar, ordenar, renumerar, generar cada N min, importar/exportar, borrar todos; tabla editable). Devuelve `Option<ChapterAction::{Import, Export}>`. |
| `ui/attachments_tab.rs` | `AttachmentsTab`; `show` devuelve `true` si se pulsó "Añadir…". |
| `ui/metadata_tab.rs` | Grid con `FIELDS` y checkbox `keep_metadata`. |

## Formatos de salida (`src/formats/`)

`ALL = [MP4, MKV, AVI, MOV, WebM, TS, M4A]`; el primero (MP4) es el predeterminado. Instancias
`static` de structs unitarios; se manejan como `&'static dyn ContainerFormat` y se comparan por
`name()` (`formats::same`). Búsqueda: `by_extension`, `by_name`, `for_path`. El formato de salida se
deduce **siempre de la extensión** de `project.output`.

Trait `ContainerFormat: Sync` — obligatorios: `name`, `extensions` (la 1.ª es la predeterminada),
`muxer` (`-f`), `codec_support(kind, codec) -> CodecSupport`. Con valor por defecto:

| Método | Defecto | Quién lo cambia |
|---|---|---|
| `stream_support(&StreamInfo)` | delega en `codec_support` | M4A (acepta carátula mjpeg/png) |
| `track_title_tags` | `["title"]` | MP4/MOV/M4A `["title","handler_name"]`; TS `[]` |
| `extra_output_args` | `[]` | MP4/MOV/M4A `-movflags +faststart` |
| `bitstream_filter(kind, codec)` | `None` | AVI: `h264_mp4toannexb`, `hevc_mp4toannexb` |
| `supports_chapters` | `true` | AVI, TS `false` |
| `supports_track_metadata` | `true` | AVI `false` (sin idioma/título/disposición) |
| `attachment_mode` | `None` | MKV `Files` (`-attach`), MP4/M4A `CoverArt` |
| `subtitle_time_base` | `None` | MP4/MOV/M4A `1/1000` (con 1/1000000 ffmpeg escribe una pista de capítulos QT inválida: "Referenced QT chapter track not found") |
| `supports_global_metadata` | `true` | TS `false` |
| `itunes_tags` | `false` | MP4, M4A `true` (MOV no: ffmpeg `mov` no escribe carátula ni iTunes) |

`CodecSupport::{Copy, Convert(&'static str /*códec ffmpeg*/), Unsupported(&'static str /*motivo*/)}`.

Resumen de compatibilidad: MP4 (subs texto→mov_text; sin PGS/DVB, TrueHD, datos), MKV (casi todo;
mov_text→srt; datos y eia_608 no), AVI (sin subs/capítulos/metadatos de pista), MOV (+ProRes/DNxHD),
WebM (VP8/VP9/AV1, Opus/Vorbis, subs→webvtt), TS (subs solo DVB, sin capítulos ni metadatos
generales; muxer `mpegts`), M4A/M4B (solo audio AAC/ALAC/AC-3 + carátula, muxer `ipod`).

**Añadir un formato**: crear `formats/<fmt>.rs` con un struct unitario que implemente el trait,
declarar `mod`, crear el `static` y añadirlo a `ALL`. La UI (combo, filtros de diálogo, tabla)
se adapta sola.

## Flujo de funcionamiento

1. **Cargar**: botón Examinar/Ctrl+O, escribir ruta + Intro, soltar archivos o argumentos de línea
   de comandos. `open_paths` separa adjuntos (por extensión) del resto; el resto se analiza con
   ffprobe en un hilo (`probe` → `Message::Probed`). `ProbeIntent::{Main, AddTracks, Dropped{replace_main}}`:
   al soltar, el primer archivo con vídeo pasa a principal si no hay (o con **Mayús**); el resto aporta pistas.
2. `Project::load_main`: si no había principal conserva pistas externas y adjuntos previos; si lo
   había, proyecto nuevo. Destino por defecto `<nombre>-new.<ext>` (ext del original si es formato
   de salida; si no, `.mp4`). Las pistas se marcan `enabled` solo si el formato las admite.
3. `add_external`: aplica pistas del nombre de archivo (idioma si era `und`, forced en subtítulos)
   y no roba el "predeterminado" a una pista del mismo tipo ya predeterminada.
4. Cada frame, `Project::sync_format()`: si cambia el formato (extensión), desmarca las pistas
   incompatibles y vuelve a marcar las que solo estaban desmarcadas por el formato anterior.
   `set_default` mantiene una predeterminada por tipo.
5. **Iniciar** → `plan::build` (errores bloqueantes → barra de estado) → `checks::review` (avisos →
   modal "Revisa antes de generar") → si el destino existe, modal "Sobrescribir" → `run_job`.
6. `runner::spawn` → eventos por `mpsc` → `process_messages` actualiza progreso/log/estado. Al
   fallar o cancelar se borra la salida solo si su fecha de modificación es posterior al inicio.
   Éxito → botón "📁 Mostrar en carpeta" (`explorer /select,`).

### Cómo `plan::build` arma el comando

- Validación: destino no vacío, extensión conocida, carpeta existente, alguna pista marcada,
  destino ≠ origen (`canonicalize`), ningún códec `Unsupported`.
- Base: `-hide_banner -nostdin -y -v warning -nostats -progress pipe:1`.
- Entradas: **una por cada (archivo, retraso)**, porque `-itsoffset` afecta a toda la entrada. El
  principal siempre es la entrada 0 (de ahí salen metadatos generales). Después: carátula (si
  `CoverArt` y hay JPEG/PNG) y por último el FFMETADATA temporal de capítulos.
- Por pista de salida `out`: `-map in:idx -c:out copy|<conv>`, `-bsf:out` si toca,
  `-time_base:out` en subtítulos si toca, y si hay metadatos de pista: `-metadata:s:out language=`,
  títulos según `track_title_tags`, `-disposition:out default+forced+attached_pic|0`.
- Carátula: `-map N:0 -c copy -disposition attached_pic`. MKV: `-attach ruta
  -metadata:s:t:K mimetype=… filename=…` (K cuenta tras los adjuntos copiados del origen).
- `-map_metadata 0|-1` (según `keep_metadata`), `-map_chapters <entrada ffmetadata>|-1`.
- Metadatos generales: se escriben los campos con valor y se vacían los que el usuario borró del
  original; los iTunes solo si `itunes_tags()`. Con `show` en MP4/M4A añade `media_type=10`.
- Capítulos: `to_ffmetadata` se guarda en `%TEMP%\muxforge-<pid>-<n>.ffmetadata` vía
  `FfmpegJob.files`; el runner lo escribe antes de lanzar y lo borra al terminar.
- Progreso: `out_time_us` / duración (`Project::output_duration` = máx. duración + retraso de las
  pistas incluidas); `progress=end` → 1.0.

## Interfaz (`ui/mod.rs`)

- egui inmediato. Paneles: `Panel::top("main_file")` (archivo principal + resumen + spinner
  "Analizando…"), `Panel::bottom("output")` (destino + combo de formato + Examinar, Iniciar /
  Cancelar + barra de progreso, avisos "⚠ N avisos" con tooltip, estado, "Registro de ffmpeg"
  plegable, máx. 2000 líneas), `Panel::right("player")` (reproductor, se muestra con el botón "📺 Reproductor" de la fila de pestañas; al ocultarlo se pausa; `Player::update` cada frame solo si está visible; barra de tiempo con marcas de capítulo y fila de capítulos ⏪/⏩, combo para saltar, ➕ "añadir aquí" y 📍 "mover el inicio aquí" (mueve el último capítulo elegido con combo/⏪⏩/➕, guardado en `Player::chapter_target`; solo entre el anterior y el siguiente, `chapters::move_start`). Los capítulos salen de `project.chapters`, no de mpv, así que se ven al momento sin recargar. Pantalla completa (botón ⛶, doble clic en el vídeo, Esc para salir; `show_fullscreen` dibuja solo vídeo + controles): se simula con `Decorations(false)` + `Maximized(true)` porque con `ViewportCommand::Fullscreen` la ventana OpenGL deja de presentarse en este PC y la imagen se congela), `CentralPanel` con pestañas `Pistas (N)`, `Capítulos (N)`,
  `Adjuntos (N)`, `Metadatos`.
- Mientras hay trabajo (`busy()`), paneles superior y central deshabilitados y no se aceptan drops.
- Tabla de pistas: checkbox incluir (deshabilitado + tooltip con motivo si no es compatible), #
  de salida, Tipo, Códec, Idioma (combo), Título, Pred., Forz., Retraso (ms), Salida
  (Copiar / Convertir a X en ámbar / Omitida / motivo en rojo), Detalles, Origen ("Principal" o ruta).
  `selectable_labels = false` para que el clic seleccione la fila.
- Atajos (solo pestaña Pistas, sin foco en texto ni popup abierto): ↑/↓ moverse, Mayús+↑/↓ ampliar, Ctrl+A todas, Supr quitar, Alt+↑/↓ mover (en bloque: `Project::move_many`). Ctrl+O abrir. `consume_key` ignora un Mayús de más: consumir antes las variantes con Mayús.
- Overlay oscuro al arrastrar archivos encima. Modal `egui::Modal` para confirmaciones.
- Colores fijos: ámbar `(210,160,40)` avisos/conversión, verde `(80,180,100)` éxito, rojo
  `(230,90,70)` error. Iconos emoji en botones (📂 ➕ ➖ ⬆ ⬇ 📤 💾 ▶ ⏹ 📁 📥 🗑 🔢 ⇅).
- Hilos de fondo → `Sender<Message>` + `ctx.request_repaint()`; la UI drena con `try_recv`.
  `Message::{Probed, Job(JobEvent), ChaptersImported}`.
- Importar capítulos: si el texto es OGM se parsea a mano; si no (vídeo, FFMETADATA) con ffprobe.
  Exportar: `.txt` → OGM, `.ffmetadata` → FFMETADATA.

## Particularidades de egui 0.36 (API nueva)

- `eframe::App::ui(&mut self, ui: &mut egui::Ui, frame)` — **no existe `update`**.
- `egui::Panel::top(id)` / `Panel::bottom(id)` con `.show(ui, …)` (no `TopBottomPanel` con ctx).
- `DroppedFile` se usa con `file.path()` (método), no campo.
- `ctx.content_rect()`, `egui::Modal::new(id).show(ctx, …)` con `response.should_close()`.
- `ComboBox::from_id_salt`, `Checkbox::without_text`, `on_disabled_hover_text`.

## Convenciones de código

- Comentarios y docs (`//!` de módulo, `///`) en español, breves, explicando el porqué.
- Errores: `anyhow` con `.context("…")` en español; en la UI se formatean con `{e:#}`. `plan::build`
  devuelve `Vec<String>` de errores legibles.
- Datos estáticos como tablas `const fn` + `static` slices (`LANGUAGES`, `FIELDS`, `ALL`).
- Rutas como `PathBuf`/`OsString` hasta el final (no forzar UTF-8); argumentos con `push_args`.
- Tests unitarios en `mod tests` al final de cada archivo; `project::tests::sample_project()` es
  el proyecto de prueba compartido (mp4 h264+aac+datos, srt externo `es.forced`, mkv truehd+ac3).
  Los tests de `plan` comprueban subcadenas de `command_line()`.
- Ancho de línea amplio (~110–120); formateo tipo rustfmt.
