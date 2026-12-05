//! Ventana principal.

mod attachments_tab;
mod chapters_tab;
mod metadata_tab;
mod player_panel;
mod track_table;
mod type_ahead;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::SystemTime;

use eframe::egui::{self, Color32, RichText};

use crate::attachments;
use crate::chapters::{self, Chapter};
use crate::checks;
use crate::formats;
use crate::media::{self, MediaInfo};
use crate::mux::runner::{self, JobEvent, RunningJob};
use crate::mux::{FfmpegJob, extract, plan};
use crate::player::Player;
use crate::config::Config;
use crate::download::{self, Component};
use crate::i18n::{self, Lang, t, tf};
use crate::project::{Project, Track};
use crate::tools::Tool;
use attachments_tab::AttachmentsTab;
use chapters_tab::{ChapterAction, ChaptersTab};
use track_table::Selection;

const MAX_LOG_LINES: usize = 2000;

/// Mensajes de los hilos de trabajo hacia la interfaz.
enum Message {
    Probed { intent: ProbeIntent, results: Vec<(PathBuf, Result<MediaInfo, String>)> },
    Job(JobEvent),
    ChaptersImported { path: PathBuf, result: Result<Vec<Chapter>, String> },
    Download(download::Event),
}

/// Descarga de componentes en curso.
struct Downloading {
    step: String,
    progress: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Tracks,
    Chapters,
    Attachments,
    Metadata,
}

/// Confirmaciones pendientes antes de lanzar ffmpeg.
enum Pending {
    /// La comprobación previa encontró avisos.
    Review { job: FfmpegJob, warnings: Vec<String> },
    /// Algún destino ya existe.
    Overwrite { kind: JobKind, jobs: Vec<FfmpegJob> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeIntent {
    /// Nuevo archivo principal.
    Main,
    /// Añadir las pistas de los archivos.
    AddTracks,
    /// Archivos soltados: el primero con vídeo pasa a ser el principal si aún no hay
    /// (o si se pide reemplazarlo); el resto aporta pistas.
    Dropped { replace_main: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Mux,
    Extract,
}

struct ActiveJob {
    kind: JobKind,
    handle: RunningJob,
    output: PathBuf,
    started: SystemTime,
    progress: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Info,
    Success,
    Error,
}

struct Status {
    kind: StatusKind,
    text: String,
}

pub struct MuxForgeApp {
    project: Project,
    selection: Selection,
    /// Extracciones que esperan a que termine la actual, y cuántas había en total.
    queue: VecDeque<FfmpegJob>,
    queue_total: usize,
    /// Texto del campo "Archivo principal" (puede editarse a mano y cargarse con Intro).
    main_input: String,
    ctx: egui::Context,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    /// Análisis con ffprobe en curso.
    probing: usize,
    job: Option<ActiveJob>,
    status: Option<Status>,
    log: Vec<String>,
    /// Trabajo a la espera de confirmar que se sobrescribe el destino.
    pending: Option<Pending>,
    last_output: Option<PathBuf>,
    tab: Tab,
    chapters_tab: ChaptersTab,
    attachments_tab: AttachmentsTab,
    player: Player,
    show_player: bool,
    /// Reproductor a pantalla completa (solo el vídeo y sus controles).
    fullscreen: bool,
    /// Si la ventana estaba maximizada antes de pasar a pantalla completa.
    was_maximized: bool,
    config: Config,
    /// Componentes que se ofrece descargar (con su casilla marcada o no), a la espera del usuario.
    offer_download: Option<Vec<(Component, bool)>>,
    downloading: Option<Downloading>,
}

impl MuxForgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            project: Project::new(),
            selection: Selection::default(),
            queue: VecDeque::new(),
            queue_total: 0,
            main_input: String::new(),
            ctx: cc.egui_ctx.clone(),
            tx,
            rx,
            probing: 0,
            job: None,
            status: None,
            log: Vec::new(),
            pending: None,
            tab: Tab::Tracks,
            chapters_tab: ChaptersTab::default(),
            attachments_tab: AttachmentsTab::default(),
            player: Player::new(),
            show_player: false,
            fullscreen: false,
            was_maximized: false,
            last_output: None,
            config: Config::load(),
            offer_download: None,
            downloading: None,
        };

        // Idioma: el guardado, si no el del sistema, y si no está disponible, inglés.
        let lang = app.config.language.as_deref().and_then(Lang::from_code).or_else(i18n::system_lang).unwrap_or(Lang::En);
        i18n::set(lang);
        i18n::install_fonts(&cc.egui_ctx, lang);

        let missing: Vec<&str> = [Tool::Ffmpeg, Tool::Ffprobe]
            .into_iter()
            .filter(|tool| tool.path().is_none())
            .map(Tool::file_name)
            .collect();
        if !missing.is_empty() {
            app.set_status(
                StatusKind::Error,
                tf("No se encuentra {0}. Colócalo junto a MuxForge.", &[&missing.join(", ")]),
            );
            // Ofrecer la descarga (y, ya puestos, la del reproductor si también falta).
            let offer = [Component::Ffmpeg, Component::Mpv].into_iter().filter(|c| c.missing()).map(|c| (c, true)).collect();
            app.offer_download = Some(offer);
        }

        // Archivos pasados por línea de comandos ("Abrir con…" o soltados sobre el .exe).
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        app.open_paths(args, true);
        app
    }

    fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status = Some(Status { kind, text: text.into() });
    }

    fn busy(&self) -> bool {
        self.job.is_some() || self.downloading.is_some()
    }

    fn start_download(&mut self, components: Vec<Component>) {
        if components.is_empty() {
            return;
        }
        self.downloading = Some(Downloading { step: t("Preparando la descarga…").to_string(), progress: 0.0 });
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        download::spawn(components, move |event| {
            let _ = tx.send(Message::Download(event));
            ctx.request_repaint();
        });
    }

    fn set_language(&mut self, lang: Lang) {
        i18n::set(lang);
        i18n::install_fonts(&self.ctx, lang);
        self.config.language = Some(lang.code().to_string());
        if let Err(err) = self.config.save() {
            self.set_status(StatusKind::Error, tf("No se pudo guardar la configuración: {0}", &[&err]));
        }
    }

    // ---------------------------------------------------------------- tareas en segundo plano

    fn probe(&mut self, intent: ProbeIntent, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.probing += 1;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let results = paths
                .into_iter()
                .map(|path| {
                    let result = media::probe(&path).map_err(|e| format!("{e:#}"));
                    (path, result)
                })
                .collect();
            let _ = tx.send(Message::Probed { intent, results });
            ctx.request_repaint();
        });
    }

    fn run_job(&mut self, kind: JobKind, job: FfmpegJob) {
        self.push_log(format!("> {}", job.command_line()));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let on_event = move |event| {
            let _ = tx.send(Message::Job(event));
            ctx.request_repaint();
        };
        match runner::spawn(&job, on_event) {
            Ok(handle) => {
                self.job = Some(ActiveJob {
                    kind,
                    handle,
                    output: job.output,
                    started: SystemTime::now(),
                    progress: 0.0,
                });
                self.last_output = None;
                let text = match kind {
                    JobKind::Mux => t("Generando el archivo…").to_string(),
                    JobKind::Extract if self.queue_total > 1 => {
                        let n = self.queue_total - self.queue.len();
                        tf("Extrayendo la pista {0} de {1}…", &[&n, &self.queue_total])
                    }
                    JobKind::Extract => t("Extrayendo la pista…").to_string(),
                };
                self.set_status(StatusKind::Info, text);
            }
            Err(err) => {
                self.queue.clear();
                self.set_status(StatusKind::Error, format!("{err:#}"));
            }
        }
    }

    fn process_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Probed { intent, results } => {
                    self.probing -= 1;
                    self.apply_probe(intent, results);
                }
                Message::Job(JobEvent::Progress(progress)) => {
                    if let Some(job) = &mut self.job {
                        job.progress = progress;
                    }
                }
                Message::Job(JobEvent::Log(line)) => self.push_log(line),
                Message::Job(JobEvent::Finished(result)) => self.finish_job(result),
                Message::Download(event) => match event {
                    download::Event::Step(step) => {
                        if let Some(d) = &mut self.downloading {
                            d.step = step;
                            d.progress = 0.0;
                        }
                    }
                    download::Event::Progress(progress) => {
                        if let Some(d) = &mut self.downloading {
                            d.progress = progress;
                        }
                    }
                    download::Event::Finished(result) => {
                        self.downloading = None;
                        self.player.retry();
                        match result {
                            Ok(()) => self.set_status(StatusKind::Success, t("Descarga completada.")),
                            Err(err) => self.set_status(StatusKind::Error, tf("No se pudo descargar: {0}", &[&err])),
                        }
                    }
                },
                Message::ChaptersImported { path, result } => match result {
                    Ok(list) if list.is_empty() => {
                        self.set_status(StatusKind::Error, tf("{0} no contiene capítulos.", &[&file_name(&path)]));
                    }
                    Ok(list) => {
                        let count = list.len();
                        self.project.chapters = list;
                        self.chapters_tab.reset_selection();
                        self.tab = Tab::Chapters;
                        self.set_status(StatusKind::Info, tf("{0} capítulos importados de {1}", &[&count, &file_name(&path)]));
                    }
                    Err(err) => self.set_status(StatusKind::Error, format!("{}: {err}", file_name(&path))),
                },
            }
        }
    }

    fn apply_probe(&mut self, intent: ProbeIntent, results: Vec<(PathBuf, Result<MediaInfo, String>)>) {
        let mut replace_main = matches!(intent, ProbeIntent::Main | ProbeIntent::Dropped { replace_main: true });
        let mut errors = Vec::new();
        let mut loaded_main = None;
        let mut added = 0;

        for (path, result) in results {
            let info = match result {
                Ok(info) => info,
                Err(err) => {
                    errors.push(format!("{}: {err}", file_name(&path)));
                    continue;
                }
            };
            let as_main = match intent {
                ProbeIntent::Main => true,
                ProbeIntent::AddTracks => false,
                ProbeIntent::Dropped { .. } => {
                    info.has_video() && (replace_main || self.project.main.is_none())
                }
            };
            if as_main {
                replace_main = false;
                loaded_main = Some(file_name(&info.path));
                self.main_input = info.path.display().to_string();
                self.selection.clear();
                self.chapters_tab.reset_selection();
                self.project.load_main(info);
            } else {
                added += info.streams.len();
                self.project.add_external(&info);
            }
        }

        if !errors.is_empty() {
            self.set_status(StatusKind::Error, errors.join("\n"));
        } else {
            let mut parts = Vec::new();
            if let Some(name) = loaded_main {
                parts.push(tf("Cargado {0}", &[&name]));
            }
            match added {
                0 => {}
                1 => parts.push(t("1 pista añadida").to_string()),
                n => parts.push(tf("{0} pistas añadidas", &[&n])),
            }
            if !parts.is_empty() {
                self.set_status(StatusKind::Info, parts.join(" · "));
            }
        }
    }

    fn finish_job(&mut self, result: Result<(), String>) {
        let Some(job) = self.job.take() else { return };
        match result {
            Ok(()) => {
                if let Some(next) = self.queue.pop_front() {
                    self.run_job(job.kind, next);
                    return;
                }
                let text = match job.kind {
                    JobKind::Mux => t("Archivo generado").to_string(),
                    JobKind::Extract if self.queue_total > 1 => tf("{0} pistas extraídas", &[&self.queue_total]),
                    JobKind::Extract => t("Pista extraída").to_string(),
                };
                self.set_status(StatusKind::Success, format!("{text}: {}", job.output.display()));
                self.last_output = Some(job.output);
            }
            Err(err) => {
                self.queue.clear();
                // Borrar el resultado incompleto, pero solo si lo ha escrito este trabajo.
                let written_now = std::fs::metadata(&job.output)
                    .and_then(|m| m.modified())
                    .is_ok_and(|modified| modified >= job.started);
                if written_now {
                    let _ = std::fs::remove_file(&job.output);
                }
                let kind = if job.handle.was_cancelled() { StatusKind::Info } else { StatusKind::Error };
                self.set_status(kind, err);
            }
        }
    }

    fn push_log(&mut self, line: String) {
        self.log.push(line);
        if self.log.len() > MAX_LOG_LINES {
            self.log.drain(..self.log.len() - MAX_LOG_LINES);
        }
    }

    // ---------------------------------------------------------------- acciones

    fn browse_main(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(t("Archivo principal"))
            .add_filter("Vídeo", media::VIDEO_EXTENSIONS)
            .add_filter(t("Todos los archivos"), &["*"]);
        if let Some(dir) = self.current_dir() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.probe(ProbeIntent::Main, vec![path]);
        }
    }

    fn browse_add_tracks(&mut self) {
        let all: Vec<&str> = [media::VIDEO_EXTENSIONS, media::AUDIO_EXTENSIONS, media::SUBTITLE_EXTENSIONS].concat();
        let mut dialog = rfd::FileDialog::new()
            .set_title(t("Añadir pistas"))
            .add_filter(t("Archivos multimedia"), &all)
            .add_filter("Subtítulos", media::SUBTITLE_EXTENSIONS)
            .add_filter("Audio", media::AUDIO_EXTENSIONS)
            .add_filter("Vídeo", media::VIDEO_EXTENSIONS)
            .add_filter(t("Todos los archivos"), &["*"]);
        if let Some(dir) = self.current_dir() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(paths) = dialog.pick_files() {
            self.probe(ProbeIntent::AddTracks, paths);
        }
    }

    fn browse_output(&mut self) {
        let current = PathBuf::from(self.project.output.trim());
        let mut dialog = rfd::FileDialog::new().set_title(t("Archivo de destino"));
        // El formato actual primero, para que sea el filtro inicial del diálogo.
        let current_format = self.project.output_format().unwrap_or_else(formats::default_format);
        let others = formats::ALL.iter().filter(|f| !formats::same(**f, current_format));
        for format in std::iter::once(&current_format).chain(others) {
            dialog = dialog.add_filter(format.name(), format.extensions());
        }
        if let Some(name) = current.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        if let Some(dir) = current.parent().filter(|d| d.is_dir()).or(self.current_dir().as_deref()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.save_file() {
            self.project.output = path.display().to_string();
        }
    }

    fn current_dir(&self) -> Option<PathBuf> {
        let main = self.project.main.as_ref()?;
        main.path.parent().map(Path::to_path_buf)
    }

    fn start_mux(&mut self) {
        match plan::build(&self.project) {
            Err(errors) => self.set_status(StatusKind::Error, errors.join("\n")),
            Ok(job) => {
                let warnings = checks::review(&self.project);
                if warnings.is_empty() {
                    self.confirm_overwrite(job);
                } else {
                    self.pending = Some(Pending::Review { job, warnings });
                }
            }
        }
    }

    fn confirm_overwrite(&mut self, job: FfmpegJob) {
        if job.output.exists() {
            self.pending = Some(Pending::Overwrite { kind: JobKind::Mux, jobs: vec![job] });
        } else {
            self.run_jobs(JobKind::Mux, vec![job]);
        }
    }

    fn browse_attachments(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(t("Añadir adjuntos"))
            .add_filter(t("Fuentes e imágenes"), attachments::EXTENSIONS)
            .add_filter(t("Todos los archivos"), &["*"]);
        if let Some(dir) = self.current_dir() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(paths) = dialog.pick_files() {
            self.add_attachments(paths);
        }
    }

    fn add_attachments(&mut self, paths: Vec<PathBuf>) {
        let count = paths.len();
        for path in paths {
            self.project.add_attachment(path);
        }
        if count > 0 {
            self.tab = Tab::Attachments;
            let text = if count == 1 { t("1 adjunto añadido").to_string() } else { tf("{0} adjuntos añadidos", &[&count]) };
            self.set_status(StatusKind::Info, text);
        }
    }

    /// Pistas seleccionadas que se pueden extraer, en el orden de la tabla.
    fn extractable_selection(&self) -> Vec<(Track, extract::ExtractTarget)> {
        self.selection
            .ordered(&self.project)
            .into_iter()
            .filter_map(|id| self.project.position(id))
            .filter_map(|i| {
                let track = self.project.tracks[i].clone();
                extract::target_for(&track).map(|target| (track, target))
            })
            .collect()
    }

    fn extract_selected(&mut self) {
        let mut tracks = self.extractable_selection();
        match tracks.len() {
            0 => {}
            1 => {
                let (track, target) = tracks.remove(0);
                self.extract_one(track, target);
            }
            _ => self.extract_many(tracks),
        }
    }

    /// Varias pistas: se elige una carpeta y cada una se guarda con su nombre sugerido.
    fn extract_many(&mut self, tracks: Vec<(Track, extract::ExtractTarget)>) {
        let mut dialog = rfd::FileDialog::new().set_title(tf("Extraer {0} pistas en…", &[&tracks.len()]));
        if let Some(dir) = tracks[0].0.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(dir) = dialog.pick_folder() else { return };
        let jobs: Vec<FfmpegJob> = tracks
            .iter()
            .map(|(track, target)| {
                let output = dir.join(extract::suggested_file_name(track, target));
                extract::build(track, target, output)
            })
            .collect();
        let sources: Vec<Option<PathBuf>> = tracks.iter().map(|(t, _)| t.path.canonicalize().ok()).collect();
        if jobs.iter().any(|job| sources.contains(&job.output.canonicalize().ok()) && job.output.exists()) {
            self.set_status(StatusKind::Error, t("El destino no puede ser uno de los archivos de origen."));
            return;
        }
        if jobs.iter().any(|job| job.output.exists()) {
            self.pending = Some(Pending::Overwrite { kind: JobKind::Extract, jobs });
        } else {
            self.run_jobs(JobKind::Extract, jobs);
        }
    }

    /// Lanza el primero de los trabajos y deja el resto en cola.
    fn run_jobs(&mut self, kind: JobKind, jobs: Vec<FfmpegJob>) {
        self.queue = jobs.into();
        self.queue_total = self.queue.len();
        if let Some(job) = self.queue.pop_front() {
            self.run_job(kind, job);
        }
    }

    fn extract_one(&mut self, track: Track, target: extract::ExtractTarget) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(t("Extraer pista"))
            .set_file_name(extract::suggested_file_name(&track, &target))
            .add_filter(target.extension.to_uppercase(), &[target.extension])
            .add_filter(t("Todos los archivos"), &["*"]);
        if let Some(dir) = track.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        // El diálogo de Windows ya pide confirmación si el archivo existe.
        let Some(output) = dialog.save_file() else { return };
        if output.canonicalize().ok() == track.path.canonicalize().ok() {
            self.set_status(StatusKind::Error, t("El destino no puede ser el archivo de origen."));
            return;
        }
        self.run_jobs(JobKind::Extract, vec![extract::build(&track, &target, output)]);
    }

    fn remove_selected(&mut self) {
        let next = self.project.remove_many(&self.selection.ids);
        self.selection.set_single(next);
    }

    fn move_selected(&mut self, offset: isize) {
        self.project.move_many(&self.selection.ids, offset);
        self.selection.reveal(&self.project);
    }

    // ---------------------------------------------------------------- entrada

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let (dropped, shift) = ctx.input(|i| (i.raw.dropped_files.clone(), i.modifiers.shift));
        if dropped.is_empty() || self.busy() {
            return;
        }
        let paths = dropped
            .iter()
            .map(|file| file.path().to_path_buf())
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        self.open_paths(paths, shift);
    }

    /// Fuentes e imágenes van a adjuntos; el resto se analiza como archivos con pistas.
    fn open_paths(&mut self, paths: Vec<PathBuf>, replace_main: bool) {
        let (attached, media): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|path| attachments::is_attachment_path(path));
        self.add_attachments(attached);
        self.probe(ProbeIntent::Dropped { replace_main }, media);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.busy() || self.pending.is_some() {
            return;
        }
        let open = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
        if open {
            self.browse_main();
        }
        // Con un texto editándose o un combo abierto, las teclas son suyas.
        if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) || self.tab != Tab::Tracks {
            return;
        }
        let shift = egui::Modifiers::SHIFT;
        // `consume_key` ignora un Mayús de más: las variantes con Mayús van antes que las sin él.
        let (delete, up, down, prev_extend, next_extend, prev, next, all) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Delete),
                i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown),
                i.consume_key(shift, egui::Key::ArrowUp),
                i.consume_key(shift, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::A),
            )
        });
        if delete {
            self.remove_selected();
        }
        if up {
            self.move_selected(-1);
        }
        if down {
            self.move_selected(1);
        }
        for (pressed, delta, extend) in [(prev, -1, false), (next, 1, false), (prev_extend, -1, true), (next_extend, 1, true)] {
            if pressed {
                self.selection.step(&self.project, delta, extend);
            }
        }
        if all {
            self.selection.select_all(&self.project);
        }
    }

    // ---------------------------------------------------------------- dibujo

    fn main_file_ui(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(t("Archivo principal:"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("📂 Examinar…")).on_hover_text("Ctrl+O").clicked() {
                    self.browse_main();
                }
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.main_input)
                        .desired_width(f32::INFINITY)
                        .hint_text(t("Arrastra un vídeo a la ventana o pulsa Examinar")),
                );
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let path = PathBuf::from(self.main_input.trim().trim_matches('"'));
                    if !path.as_os_str().is_empty() {
                        self.probe(ProbeIntent::Main, vec![path]);
                    }
                }
            });
        });

        ui.horizontal(|ui| {
            match &self.project.main {
                Some(main) => ui.label(RichText::new(main.summary()).weak()),
                None => ui.label(
                    RichText::new(t("Suelta archivos en la ventana: el primer vídeo se carga como principal y el resto aporta pistas."))
                        .weak(),
                ),
            };
            if self.probing > 0 {
                ui.spinner();
                ui.label(t("Analizando…"));
            }
        });

        ui.add_space(4.0);
    }

    fn central_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let tracks = tf("Pistas ({0})", &[&self.project.tracks.len()]);
            let chapters = tf("Capítulos ({0})", &[&self.project.chapters.len()]);
            ui.selectable_value(&mut self.tab, Tab::Tracks, RichText::new(tracks).strong());
            ui.selectable_value(&mut self.tab, Tab::Chapters, RichText::new(chapters).strong());
            let attachments = tf("Adjuntos ({0})", &[&self.project.attachments.len()]);
            ui.selectable_value(&mut self.tab, Tab::Attachments, RichText::new(attachments).strong());
            ui.selectable_value(&mut self.tab, Tab::Metadata, RichText::new(t("Metadatos")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = if self.show_player { t("Ocultar el reproductor") } else { t("Mostrar el reproductor") };
                if ui.toggle_value(&mut self.show_player, t("📺 Reproductor")).on_hover_text(hint).changed()
                    && !self.show_player
                {
                    self.player.set_paused(true);
                }
                let current = i18n::current();
                let mut chosen = current;
                egui::ComboBox::from_id_salt("ui_language")
                    .selected_text(format!("🌐 {}", current.native_name()))
                    .show_ui(ui, |ui| {
                        for lang in Lang::ALL {
                            ui.selectable_value(&mut chosen, lang, lang.native_name());
                        }
                    })
                    .response
                    .on_hover_text(t("Idioma de la interfaz"));
                if chosen != current {
                    self.set_language(chosen);
                }
            });
        });
        ui.separator();
        match self.tab {
            Tab::Tracks => self.tracks_ui(ui),
            Tab::Attachments => {
                if self.attachments_tab.show(ui, &mut self.project) {
                    self.browse_attachments();
                }
            }
            Tab::Metadata => metadata_tab::show(ui, &mut self.project),
            Tab::Chapters => {
                if let Some(action) = self.chapters_tab.show(ui, &mut self.project) {
                    match action {
                        ChapterAction::Import => self.import_chapters(),
                        ChapterAction::Export => self.export_chapters(),
                    }
                }
            }
        }
    }

    fn import_chapters(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title(t("Importar capítulos"))
            .add_filter(t("Capítulos y vídeos"), &[&["txt", "ffmetadata", "ffmeta"], media::VIDEO_EXTENSIONS].concat())
            .add_filter(t("Todos los archivos"), &["*"]);
        if let Some(dir) = self.current_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            // OGM se interpreta aquí; el resto (vídeos, FFMETADATA) lo lee ffprobe.
            let result = match std::fs::read_to_string(&path) {
                Ok(text) if chapters::is_ogm(&text) => Ok(chapters::parse_ogm(&text)),
                _ => media::probe_chapters(&path).map_err(|e| format!("{e:#}")),
            };
            let _ = tx.send(Message::ChaptersImported { path, result });
            ctx.request_repaint();
        });
    }

    fn export_chapters(&mut self) {
        let stem = self.project.main.as_ref().and_then(|m| m.path.file_stem()).map(|s| s.to_string_lossy().into_owned());
        let mut dialog = rfd::FileDialog::new()
            .set_title(t("Exportar capítulos"))
            .set_file_name(format!("{}.chapters.txt", stem.unwrap_or_else(|| t("capitulos").into())))
            .add_filter(t("OGM (texto)"), &["txt"])
            .add_filter("FFMETADATA", &["ffmetadata"]);
        if let Some(dir) = self.current_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else { return };
        let ffmetadata = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ffmetadata"));
        let mut list = self.project.chapters.clone();
        chapters::normalize(&mut list);
        let text = if ffmetadata {
            chapters::to_ffmetadata(&list, self.project.output_duration())
        } else {
            chapters::to_ogm(&list)
        };
        match std::fs::write(&path, text) {
            Ok(()) => self.set_status(StatusKind::Success, tf("Capítulos exportados: {0}", &[&path.display()])),
            Err(err) => self.set_status(StatusKind::Error, tf("No se pudo guardar: {0}", &[&err])),
        }
    }

    fn tracks_ui(&mut self, ui: &mut egui::Ui) {
        let any_selected = !self.selection.is_empty();
        let extractable = self.extractable_selection().len();

        ui.horizontal(|ui| {
            if ui
                .button(t("➕ Añadir pistas…"))
                .on_hover_text(t("Añade las pistas de otros archivos (también puedes soltarlos en la ventana)"))
                .clicked()
            {
                self.browse_add_tracks();
            }
            ui.add_enabled_ui(any_selected, |ui| {
                if ui.button(t("➖ Quitar")).on_hover_text("Supr").clicked() {
                    self.remove_selected();
                }
                if ui.button(t("⬆ Subir")).on_hover_text("Alt+↑").clicked() {
                    self.move_selected(-1);
                }
                if ui.button(t("⬇ Bajar")).on_hover_text("Alt+↓").clicked() {
                    self.move_selected(1);
                }
            });
            ui.add_enabled_ui(extractable > 0, |ui| {
                let hint = if extractable > 1 {
                    t("Guarda cada pista seleccionada en un archivo aparte, en la carpeta que elijas")
                } else {
                    t("Guarda la pista seleccionada en un archivo aparte")
                };
                if ui.button(t("📤 Extraer…")).on_hover_text(hint).clicked() {
                    self.extract_selected();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let total = self.project.tracks.len();
                let enabled = self.project.enabled_tracks().count();
                let mut summary = tf("{0} pistas · {1} incluidas", &[&total, &enabled]);
                if self.selection.len() > 1 {
                    summary.push_str(&tf(" · {0} seleccionadas", &[&self.selection.len()]));
                }
                ui.label(RichText::new(summary).weak())
                    .on_hover_text(t("Ctrl+clic o Mayús+clic para seleccionar varias; ↑/↓ para moverse; Ctrl+A todas"));
            });
        });
        ui.separator();

        if self.project.tracks.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(t("Suelta aquí un archivo de vídeo para empezar")).size(20.0).weak());
            });
        } else {
            track_table::show(ui, &mut self.project, &mut self.selection);
        }
    }

    fn output_ui(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        ui.add_space(6.0);
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                ui.label(t("Destino:"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t("💾 Examinar…")).clicked() {
                        self.browse_output();
                    }
                    let current = self.project.output_format();
                    let current_index = current.and_then(|c| formats::ALL.iter().position(|&f| formats::same(c, f)));
                    let id = egui::Id::new("output_format");
                    let keys: Vec<Vec<String>> =
                        formats::ALL.iter().map(|f| vec![type_ahead::fold(f.name())]).collect();
                    let response = egui::ComboBox::from_id_salt(id)
                        .selected_text(current.map_or("?", |f| f.name()))
                        .show_ui(ui, |ui| {
                            let jump = type_ahead::pick(ui, id, &keys, current_index);
                            for (i, &format) in formats::ALL.iter().enumerate() {
                                let is_current = current_index == Some(i);
                                if ui.selectable_label(is_current, format.name()).clicked() || jump == Some(i) {
                                    self.project.set_output_format(format);
                                }
                            }
                        });
                    if response.inner.is_none()
                        && response.response.has_focus()
                        && let Some(i) = type_ahead::pick(ui, id, &keys, current_index)
                    {
                        self.project.set_output_format(formats::ALL[i]);
                    }
                    response.response.on_hover_text(t("Formato de salida (teclea su nombre para elegirlo)"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.project.output)
                            .desired_width(f32::INFINITY)
                            .hint_text(t("Ruta del archivo nuevo")),
                    );
                });
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if let Some(job) = &self.job {
                if ui.button(RichText::new(t("⏹ Cancelar")).size(16.0)).clicked() {
                    job.handle.cancel();
                }
                ui.add(egui::ProgressBar::new(job.progress).show_percentage().animate(true));
            } else {
                let can_start = !self.project.tracks.is_empty() && self.probing == 0;
                let start = egui::Button::new(RichText::new(t("▶ Iniciar")).size(16.0).strong())
                    .min_size(egui::vec2(120.0, 30.0));
                if ui.add_enabled(can_start, start).clicked() {
                    self.start_mux();
                }
                self.warnings_ui(ui);
                self.status_ui(ui);
            }
        });

        egui::CollapsingHeader::new(t("Registro de ffmpeg"))
            .default_open(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for line in &self.log {
                            ui.label(RichText::new(line).monospace().size(11.0));
                        }
                    });
            });
        ui.add_space(4.0);
    }

    /// Avisos de la comprobación previa, resumidos (la lista completa al pasar el ratón).
    fn warnings_ui(&self, ui: &mut egui::Ui) {
        if self.project.tracks.is_empty() {
            return;
        }
        let warnings = checks::review(&self.project);
        if warnings.is_empty() {
            return;
        }
        let text = match warnings.len() {
            1 => t("⚠ 1 aviso").to_string(),
            n => tf("⚠ {0} avisos", &[&n]),
        };
        ui.label(RichText::new(text).color(Color32::from_rgb(210, 160, 40)))
            .on_hover_text(warnings.iter().map(|w| format!("• {w}")).collect::<Vec<_>>().join("\n"));
        ui.separator();
    }

    fn status_ui(&mut self, ui: &mut egui::Ui) {
        let Some(status) = &self.status else { return };
        let color = match status.kind {
            StatusKind::Info => ui.visuals().text_color(),
            StatusKind::Success => Color32::from_rgb(80, 180, 100),
            StatusKind::Error => Color32::from_rgb(230, 90, 70),
        };
        let icon = match status.kind {
            StatusKind::Info => "ℹ",
            StatusKind::Success => "✔",
            StatusKind::Error => "⚠",
        };
        ui.label(RichText::new(format!("{icon} {}", status.text)).color(color));
        if status.kind == StatusKind::Success
            && let Some(output) = &self.last_output
            && ui.button(t("📁 Mostrar en carpeta")).clicked()
        {
            reveal_in_folder(output);
        }
    }

    /// Pide permiso para descargar lo que falta (explicando para qué sirve) y muestra el avance.
    fn download_dialog(&mut self, ctx: &egui::Context) {
        if let Some(d) = &self.downloading {
            egui::Modal::new(egui::Id::new("downloading")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.heading(t("Descargando componentes"));
                ui.add_space(6.0);
                ui.label(&d.step);
                ui.add(egui::ProgressBar::new(d.progress).show_percentage());
            });
            return;
        }
        let Some(offer) = &mut self.offer_download else { return };
        let mut answer = None;
        let response = egui::Modal::new(egui::Id::new("offer_download")).show(ctx, |ui| {
            ui.set_max_width(620.0);
            ui.heading(t("Faltan componentes"));
            ui.add_space(4.0);
            ui.label(t("MuxForge usa programas libres externos que no se incluyen con la aplicación. ¿Quieres descargarlos ahora desde sus publicaciones oficiales en GitHub?"));
            ui.add_space(8.0);
            for (component, selected) in offer.iter_mut() {
                let (title, purpose) = match component {
                    Component::Ffmpeg => (
                        "ffmpeg.exe + ffprobe.exe",
                        t("Imprescindibles: ffprobe analiza los archivos y ffmpeg genera el archivo nuevo y extrae pistas. Sin ellos MuxForge no puede trabajar."),
                    ),
                    Component::Mpv => (
                        "libmpv-2.dll",
                        t("Opcional: solo para el reproductor de vista previa (ver el vídeo y ajustar retrasos en vivo)."),
                    ),
                };
                ui.checkbox(selected, RichText::new(tf("{0} (~{1} MB)", &[&title, &component.approx_mb()])).strong());
                ui.indent(component.repository(), |ui| {
                    ui.label(purpose);
                    ui.label(RichText::new(component.url()).weak().small());
                });
                ui.add_space(4.0);
            }
            ui.add_space(4.0);
            let folder = download::target_dir().map(|d| d.display().to_string()).unwrap_or_default();
            ui.label(RichText::new(tf("Se guardarán en {0}. Del zip solo se extraen esos archivos y después se borra.", &[&folder])).weak());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let any = offer.iter().any(|(_, selected)| *selected);
                if ui.add_enabled(any, egui::Button::new(t("⬇ Descargar"))).clicked() {
                    answer = Some(true);
                }
                if ui.button(t("Ahora no")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if response.should_close() && answer.is_none() {
            answer = Some(false);
        }
        if let Some(accepted) = answer {
            let offer = self.offer_download.take().unwrap_or_default();
            if accepted {
                self.start_download(offer.into_iter().filter(|(_, s)| *s).map(|(c, _)| c).collect());
            }
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else { return };
        let mut confirmed = None;
        let response = egui::Modal::new(egui::Id::new("confirm_start")).show(ctx, |ui| {
            ui.set_max_width(640.0);
            let accept = match pending {
                Pending::Review { warnings, .. } => {
                    ui.heading(t("Revisa antes de generar"));
                    ui.add_space(4.0);
                    for warning in warnings {
                        ui.label(format!("⚠ {warning}"));
                    }
                    t("Generar de todos modos")
                }
                Pending::Overwrite { jobs, .. } => {
                    let existing: Vec<_> = jobs.iter().filter(|job| job.output.exists()).collect();
                    ui.heading(if existing.len() == 1 {
                        t("El archivo de destino ya existe")
                    } else {
                        t("Los archivos de destino ya existen")
                    });
                    ui.add_space(4.0);
                    for job in existing {
                        ui.label(job.output.display().to_string());
                    }
                    t("Sobrescribir")
                }
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(accept).clicked() {
                    confirmed = Some(true);
                }
                if ui.button(t("Cancelar")).clicked() {
                    confirmed = Some(false);
                }
            });
        });
        if response.should_close() && confirmed.is_none() {
            confirmed = Some(false);
        }
        match (confirmed, self.pending.take()) {
            (Some(true), Some(Pending::Review { job, .. })) => self.confirm_overwrite(job),
            (Some(true), Some(Pending::Overwrite { kind, jobs })) => self.run_jobs(kind, jobs),
            (None, pending) => self.pending = pending,
            (Some(false), _) | (_, None) => {}
        }
    }

    fn drop_overlay(&self, ctx: &egui::Context) {
        if self.busy() || ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_overlay")));
        let rect = ctx.content_rect();
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(190));
        let text = if self.project.main.is_none() {
            t("Suelta para cargar el archivo")
        } else {
            t("Suelta para añadir sus pistas\n(con Mayús: reemplazar el archivo principal)")
        };
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(24.0),
            Color32::WHITE,
        );
    }
}

impl MuxForgeApp {
    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        // No se usa `ViewportCommand::Fullscreen`: con OpenGL, una ventana que cubre exactamente
        // el monitor deja de presentarse en este equipo (la imagen se congela). Se simula con una
        // ventana sin bordes maximizada.
        if on {
            self.was_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.was_maximized));
        }
        // Sin esto el primer fotograma tras el cambio no llega hasta que se mueva el ratón.
        ctx.request_repaint();
    }
}

impl eframe::App for MuxForgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_messages();
        self.project.sync_format();
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);

        let busy = self.busy();
        if self.fullscreen {
            self.player.update(&ctx, frame, &self.project);
            if player_panel::show_fullscreen(&ctx, ui, &self.player, &mut self.project) || !self.show_player {
                self.set_fullscreen(&ctx, false);
            }
            self.confirm_dialog(&ctx);
            return;
        }
        egui::Panel::top("main_file").show(ui, |ui| {
            ui.add_enabled_ui(!busy, |ui| self.main_file_ui(ui));
        });
        egui::Panel::bottom("output").show(ui, |ui| self.output_ui(ui));
        if self.show_player {
            self.player.update(&ctx, frame, &self.project);
            egui::Panel::right("player").resizable(true).default_size(480.0).show(ui, |ui| {
                let outcome = ui.add_enabled_ui(!busy, |ui| player_panel::show(ui, &mut self.player, &mut self.project)).inner;
                if outcome.download {
                    self.offer_download = Some(vec![(Component::Mpv, true)]);
                }
                if outcome.toggle_fullscreen {
                    self.set_fullscreen(&ctx, true);
                }
            });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_enabled_ui(!busy, |ui| self.central_ui(ui));
        });

        self.confirm_dialog(&ctx);
        self.download_dialog(&ctx);
        self.drop_overlay(&ctx);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn reveal_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    }
}
