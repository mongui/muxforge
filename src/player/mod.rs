//! Reproductor de vista previa: reproduce el archivo principal con las pistas externas añadidas
//! y los retrasos del proyecto aplicados en vivo, antes de generar nada.
//!
//! mpv solo reproduce un audio y un subtítulo a la vez: se eligen en el panel y a cada uno se le
//! aplica el retraso de su pista (relativo al del vídeo) con `audio-delay` / `sub-delay`.

pub mod mpv;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use eframe::egui;
use eframe::glow::{self, HasContext as _};

use crate::media::TrackKind;
use crate::project::{Project, Track};
use crate::i18n::t;
use mpv::Mpv;

/// Framebuffer donde mpv pinta y textura que egui muestra.
struct Surface {
    framebuffer: glow::Framebuffer,
    texture_id: egui::TextureId,
    size: [i32; 2],
}

pub struct Player {
    mpv: Option<Mpv>,
    /// Error al crear mpv (p. ej. falta la DLL); no se reintenta.
    pub error: Option<String>,
    surface: Option<Surface>,
    /// Archivo principal cargado en mpv.
    loaded: Option<PathBuf>,
    file_ready: bool,
    /// Archivos externos ya añadidos: (ruta, tipo) → ruta que se pasó a mpv (puede ser una copia
    /// temporal limpia de un WebVTT).
    added: HashMap<(PathBuf, TrackKind), PathBuf>,
    /// Pistas del proyecto elegidas para oír y ver (`None` en subtítulos = ninguno).
    pub audio: Option<u64>,
    pub subtitle: Option<u64>,
    /// Capítulo elegido en el panel (índice en `project.chapters`), el que mueve "Mover el inicio
    /// aquí". `Cell` porque los controles solo reciben `&Player`.
    pub chapter_target: std::cell::Cell<Option<usize>>,
    /// Para no repetir comandos cada frame.
    applied: Applied,
    temp_files: Vec<PathBuf>,
}

#[derive(Default, PartialEq)]
struct Applied {
    aid: Option<String>,
    sid: Option<String>,
    audio_delay: Option<i64>,
    sub_delay: Option<i64>,
}

/// Estado de la reproducción para dibujar los controles.
pub struct Status {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub speed: f64,
}

impl Player {
    pub fn new() -> Self {
        Self {
            mpv: None,
            error: None,
            surface: None,
            loaded: None,
            file_ready: false,
            added: HashMap::new(),
            audio: None,
            subtitle: None,
            chapter_target: std::cell::Cell::new(None),
            applied: Applied::default(),
            temp_files: Vec::new(),
        }
    }

    /// Vuelve a intentar crear mpv (p. ej. tras descargar la DLL).
    pub fn retry(&mut self) {
        if self.mpv.is_none() {
            self.error = None;
        }
    }

    /// Crea mpv la primera vez (con el contexto OpenGL de la ventana activo).
    fn ensure_mpv(&mut self, ctx: &egui::Context) -> Option<&Mpv> {
        if self.mpv.is_none() && self.error.is_none() {
            let ctx = ctx.clone();
            match Mpv::new(Box::new(move || ctx.request_repaint())) {
                Ok(mpv) => self.mpv = Some(mpv),
                Err(err) => self.error = Some(format!("{err:#}")),
            }
        }
        self.mpv.as_ref()
    }

    /// Sincroniza mpv con el proyecto y pinta el fotograma nuevo si lo hay. Se llama cada frame
    /// mientras el panel está visible.
    pub fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame, project: &Project) {
        if self.ensure_mpv(ctx).is_none() {
            return;
        }
        self.sync_file(project);
        self.sync_tracks(project);
        self.render(frame);
    }

    fn sync_file(&mut self, project: &Project) {
        let Some(mpv) = &self.mpv else { return };
        let wanted = project.main.as_ref().map(|m| m.path.clone());
        if wanted != self.loaded {
            match &wanted {
                Some(path) => log_err(mpv.command(&["loadfile", &path.to_string_lossy()])),
                None => log_err(mpv.command(&["stop"])),
            }
            self.loaded = wanted;
            self.file_ready = false;
            self.audio = default_track(project, TrackKind::Audio);
            self.subtitle = default_track(project, TrackKind::Subtitle);
            self.added.clear();
            self.chapter_target.set(None);
            self.applied = Applied::default();
        }
        loop {
            match mpv.next_event() {
                mpv::EVENT_NONE => break,
                mpv::EVENT_FILE_LOADED => {
                    self.file_ready = true;
                    self.applied = Applied::default();
                }
                _ => {}
            }
        }
    }

    fn sync_tracks(&mut self, project: &Project) {
        if !self.file_ready {
            return;
        }
        let Some(mpv) = &self.mpv else { return };

        // Archivos externos nuevos: se añaden a la reproducción sin reiniciarla.
        for track in &project.tracks {
            if track.origin == crate::project::Origin::Main || track.path == *self.loaded.as_deref().unwrap_or(Path::new("")) {
                continue;
            }
            let command = match track.kind() {
                TrackKind::Audio => "audio-add",
                TrackKind::Subtitle => "sub-add",
                _ => continue,
            };
            let key = (track.path.clone(), track.kind());
            if self.added.contains_key(&key) {
                continue;
            }
            let source = clean_copy(&track.path, &mut self.temp_files).unwrap_or_else(|| track.path.clone());
            // "auto": se añade sin seleccionarla; la selección la decide el panel.
            log_err(mpv.command(&[command, &source.to_string_lossy(), "auto"]));
            self.added.insert(key, source);
            self.applied = Applied::default();
        }

        // Pistas elegidas: si ya no existen, las predeterminadas.
        let exists = |id: Option<u64>, kind| id.is_some_and(|id| project.tracks.iter().any(|t| t.id == id && t.kind() == kind));
        if !exists(self.audio, TrackKind::Audio) {
            self.audio = default_track(project, TrackKind::Audio);
        }
        if self.subtitle.is_some() && !exists(self.subtitle, TrackKind::Subtitle) {
            self.subtitle = default_track(project, TrackKind::Subtitle);
        }

        let video_delay = project.tracks.iter().find(|t| t.kind() == TrackKind::Video && !t.stream.cover).map_or(0, |t| t.delay_ms);
        let audio = self.audio.and_then(|id| project.tracks.iter().find(|t| t.id == id));
        let subtitle = self.subtitle.and_then(|id| project.tracks.iter().find(|t| t.id == id));
        let wanted = Applied {
            aid: Some(audio.and_then(|t| self.mpv_id(mpv, t, "audio")).unwrap_or_else(|| "no".into())),
            sid: Some(subtitle.and_then(|t| self.mpv_id(mpv, t, "sub")).unwrap_or_else(|| "no".into())),
            audio_delay: Some(audio.map_or(0, |t| t.delay_ms - video_delay)),
            sub_delay: Some(subtitle.map_or(0, |t| t.delay_ms - video_delay)),
        };
        if wanted == self.applied {
            return;
        }
        if wanted.aid != self.applied.aid {
            mpv.set("aid", wanted.aid.as_deref().unwrap_or("no"));
        }
        if wanted.sid != self.applied.sid {
            mpv.set("sid", wanted.sid.as_deref().unwrap_or("no"));
        }
        if wanted.audio_delay != self.applied.audio_delay {
            mpv.set("audio-delay", &format!("{:.3}", wanted.audio_delay.unwrap_or(0) as f64 / 1000.0));
        }
        if wanted.sub_delay != self.applied.sub_delay {
            mpv.set("sub-delay", &format!("{:.3}", wanted.sub_delay.unwrap_or(0) as f64 / 1000.0));
        }
        self.applied = wanted;
    }

    /// Id de mpv (`aid`/`sid`) de una pista del proyecto: misma ruta (o su copia) y mismo índice
    /// de stream dentro del archivo.
    fn mpv_id(&self, mpv: &Mpv, track: &Track, kind: &str) -> Option<String> {
        let source = self.added.get(&(track.path.clone(), track.kind()));
        let count = mpv.get_i64("track-list/count")?;
        (0..count).find_map(|i| {
            let prop = |name: &str| mpv.get_string(&format!("track-list/{i}/{name}"));
            if prop("type")? != kind {
                return None;
            }
            let index = mpv.get_i64(&format!("track-list/{i}/ff-index"))?;
            let external = prop("external").as_deref() == Some("yes");
            let same_file = match (external, source) {
                (false, _) => Some(track.path.as_path()) == self.loaded.as_deref(),
                (true, Some(source)) => prop("external-filename").is_some_and(|f| Path::new(&f) == source),
                (true, None) => false,
            };
            (same_file && index == track.stream.index as i64).then(|| prop("id")).flatten()
        })
    }

    fn render(&mut self, frame: &mut eframe::Frame) {
        let Some(mpv) = &self.mpv else { return };
        let Some(gl) = frame.gl().cloned() else { return };
        let width = mpv.get_i64("dwidth").unwrap_or(0) as i32;
        let height = mpv.get_i64("dheight").unwrap_or(0) as i32;
        if width <= 0 || height <= 0 {
            return;
        }
        if self.surface.as_ref().is_none_or(|s| s.size != [width, height]) {
            // SAFETY: llamadas OpenGL con el contexto de la ventana activo.
            match unsafe { create_surface(&gl, width, height) } {
                Ok((framebuffer, texture)) => {
                    if let Some(old) = self.surface.take() {
                        // La textura vieja se queda registrada en egui (solo pasa al cambiar de
                        // resolución); el framebuffer sí se libera.
                        // SAFETY: objeto creado por nosotros con este contexto.
                        unsafe { gl.delete_framebuffer(old.framebuffer) };
                    }
                    let texture_id = frame.register_native_glow_texture(texture);
                    self.surface = Some(Surface { framebuffer, texture_id, size: [width, height] });
                }
                Err(err) => {
                    self.error = Some(err);
                    return;
                }
            }
        }
        let Some(surface) = &self.surface else { return };
        if mpv.needs_render() {
            mpv.render(surface.framebuffer.0.get(), width, height);
            // SAFETY: devolver el framebuffer por defecto a egui.
            unsafe { gl.bind_framebuffer(glow::FRAMEBUFFER, None) };
        }
    }

    /// Textura con el fotograma actual y su tamaño en píxeles.
    pub fn texture(&self) -> Option<(egui::TextureId, egui::Vec2)> {
        let surface = self.surface.as_ref()?;
        Some((surface.texture_id, egui::vec2(surface.size[0] as f32, surface.size[1] as f32)))
    }

    pub fn status(&self) -> Option<Status> {
        let mpv = self.mpv.as_ref()?;
        Some(Status {
            position: mpv.get_f64("time-pos").unwrap_or(0.0),
            duration: mpv.get_f64("duration").unwrap_or(0.0),
            paused: mpv.get_string("pause").as_deref() != Some("no"),
            speed: mpv.get_f64("speed").unwrap_or(1.0),
        })
    }

    pub fn set_paused(&self, paused: bool) {
        if let Some(mpv) = &self.mpv {
            mpv.set("pause", if paused { "yes" } else { "no" });
        }
    }

    pub fn stop(&self) {
        if let Some(mpv) = &self.mpv {
            mpv.set("pause", "yes");
            log_err(mpv.command(&["seek", "0", "absolute+exact"]));
        }
    }

    pub fn seek(&self, seconds: f64) {
        if let Some(mpv) = &self.mpv {
            log_err(mpv.command(&["seek", &format!("{seconds:.3}"), "absolute+exact"]));
        }
    }

    /// Avanza o retrocede un fotograma (y deja en pausa).
    pub fn frame_step(&self, forward: bool) {
        if let Some(mpv) = &self.mpv {
            log_err(mpv.command(&[if forward { "frame-step" } else { "frame-back-step" }]));
        }
    }

    pub fn set_speed(&self, speed: f64) {
        if let Some(mpv) = &self.mpv {
            mpv.set("speed", &format!("{speed}"));
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.mpv = None;
        for path in &self.temp_files {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Primera pista predeterminada del tipo, o la primera del tipo (en subtítulos, solo la
/// predeterminada: sin ella no se muestran).
pub fn default_track(project: &Project, kind: TrackKind) -> Option<u64> {
    let of_kind = || project.tracks.iter().filter(move |t| t.kind() == kind && !t.stream.cover);
    let default = of_kind().find(|t| t.default).map(|t| t.id);
    match kind {
        TrackKind::Subtitle => default,
        _ => default.or_else(|| of_kind().next().map(|t| t.id)),
    }
}

/// Copia temporal limpia de un WebVTT con cabeceras `Region:` (ffmpeg no lee sus cues).
fn clean_copy(path: &Path, temp_files: &mut Vec<PathBuf>) -> Option<PathBuf> {
    let is_vtt = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt"));
    if !is_vtt {
        return None;
    }
    let clean = crate::mux::strip_webvtt_regions(&std::fs::read_to_string(path).ok()?)?;
    let n = temp_files.len();
    let temp = std::env::temp_dir().join(format!("muxforge-{}-player{n}.vtt", std::process::id()));
    std::fs::write(&temp, clean).ok()?;
    temp_files.push(temp.clone());
    Some(temp)
}

unsafe fn create_surface(gl: &glow::Context, width: i32, height: i32) -> Result<(glow::Framebuffer, glow::Texture), String> {
    // SAFETY: el llamador garantiza el contexto activo.
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width,
            height,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.bind_texture(glow::TEXTURE_2D, None);
        let framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
        let complete = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if !complete {
            return Err(t("No se pudo crear el framebuffer del reproductor").into());
        }
        Ok((framebuffer, texture))
    }
}

fn log_err(result: Result<()>) {
    if let Err(err) = result {
        eprintln!("{err:#}");
    }
}
