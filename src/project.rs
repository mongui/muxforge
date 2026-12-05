//! Estado editable: archivo principal, lista de pistas de salida y opciones.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::attachments::Attachment;
use crate::chapters::Chapter;
use crate::formats::{self, ContainerFormat};
use crate::language;
use crate::metadata::{self, Metadata};
use crate::media::{MediaInfo, StreamInfo, TrackKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Pista del archivo principal.
    Main,
    /// Pista de otro archivo.
    External,
}

/// Una pista en la lista de salida, con los valores que el usuario puede editar.
#[derive(Clone, Debug)]
pub struct Track {
    pub id: u64,
    pub origin: Origin,
    pub path: PathBuf,
    /// Duración del archivo de origen (para la barra de progreso).
    pub file_duration: Option<f64>,
    pub stream: StreamInfo,
    pub enabled: bool,
    pub language: String,
    pub title: String,
    pub default: bool,
    pub forced: bool,
    pub delay_ms: i64,
}

impl Track {
    pub fn kind(&self) -> TrackKind {
        self.stream.kind
    }
}

#[derive(Default)]
pub struct Project {
    pub main: Option<MediaInfo>,
    pub tracks: Vec<Track>,
    /// Metadatos generales (título, fecha, serie...).
    pub metadata: Metadata,
    /// Archivos adjuntos añadidos por el usuario.
    pub attachments: Vec<Attachment>,
    /// Capítulos del archivo nuevo (se cargan del principal y se pueden editar).
    pub chapters: Vec<Chapter>,
    pub include_chapters: bool,
    pub keep_metadata: bool,
    pub output: String,
    next_id: u64,
    /// Formato de salida con el que se calcularon las pistas incluidas (ver [`Project::sync_format`]).
    synced_format: Option<&'static str>,
}

impl Project {
    pub fn new() -> Self {
        Self {
            include_chapters: true,
            keep_metadata: true,
            metadata: metadata::from_tags(&Default::default()),
            ..Default::default()
        }
    }

    /// Formato de salida según la extensión del destino.
    pub fn output_format(&self) -> Option<&'static dyn ContainerFormat> {
        formats::for_path(Path::new(self.output.trim()))
    }

    /// Carga un nuevo archivo principal. Si ya había uno, empieza un proyecto nuevo; si no,
    /// conserva las pistas externas (detrás de las del principal) y los adjuntos añadidos antes.
    pub fn load_main(&mut self, info: MediaInfo) {
        let (externals, attachments) = if self.main.is_none() {
            (std::mem::take(&mut self.tracks), std::mem::take(&mut self.attachments))
        } else {
            Default::default()
        };
        *self = Self {
            metadata: metadata::from_tags(&info.tags),
            output: default_output_path(&info.path).display().to_string(),
            chapters: info.chapters.clone(),
            include_chapters: self.include_chapters,
            keep_metadata: self.keep_metadata,
            next_id: self.next_id,
            ..Default::default()
        };
        self.synced_format = self.output_format().map(|f| f.name());
        self.push_tracks(&info, Origin::Main);
        self.tracks.extend(externals);
        self.attachments = attachments;
        self.main = Some(info);
    }

    /// Añade todas las pistas de un archivo externo.
    pub fn add_external(&mut self, info: &MediaInfo) {
        let first_new = self.tracks.len();
        self.push_tracks(info, Origin::External);

        let hints = language::hints_from_path(&info.path);
        for i in first_new..self.tracks.len() {
            let kind = self.tracks[i].kind();
            let has_default = self.tracks[..first_new]
                .iter()
                .any(|t| t.enabled && t.default && t.kind() == kind);
            let track = &mut self.tracks[i];
            if let Some(lang) = hints.language
                && track.language == language::UNDEFINED
            {
                track.language = lang.to_string();
            }
            if hints.forced && kind == TrackKind::Subtitle {
                track.forced = true;
            }
            // No robar el "predeterminado" a una pista que ya lo tiene.
            if has_default {
                track.default = false;
            }
        }
    }

    fn push_tracks(&mut self, info: &MediaInfo, origin: Origin) {
        let format = self.output_format().unwrap_or_else(formats::default_format);
        for stream in &info.streams {
            self.next_id += 1;
            self.tracks.push(Track {
                id: self.next_id,
                origin,
                path: info.path.clone(),
                file_duration: info.duration,
                enabled: format.stream_support(stream).is_supported(),
                language: stream.language.clone(),
                title: stream.title.clone(),
                default: stream.default,
                forced: stream.forced,
                delay_ms: 0,
                stream: stream.clone(),
            });
        }
    }

    pub fn add_attachment(&mut self, path: PathBuf) {
        self.next_id += 1;
        self.attachments.push(Attachment::from_path(self.next_id, path));
    }

    pub fn position(&self, id: u64) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// Quita varias pistas y devuelve el id de la que queda donde estaba la primera quitada.
    pub fn remove_many(&mut self, ids: &HashSet<u64>) -> Option<u64> {
        let first = self.tracks.iter().position(|t| ids.contains(&t.id))?;
        self.tracks.retain(|t| !ids.contains(&t.id));
        let next = first.min(self.tracks.len().checked_sub(1)?);
        Some(self.tracks[next].id)
    }

    /// Mueve varias pistas una posición arriba (`-1`) o abajo (`1`). Un bloque que ya está en el
    /// extremo no se mueve; el resto de la selección sí, como en MKVToolNix.
    pub fn move_many(&mut self, ids: &HashSet<u64>, offset: isize) {
        let len = self.tracks.len();
        let selected = |tracks: &[Track], i: usize| ids.contains(&tracks[i].id);
        if offset < 0 {
            for i in 1..len {
                if selected(&self.tracks, i) && !selected(&self.tracks, i - 1) {
                    self.tracks.swap(i, i - 1);
                }
            }
        } else {
            for i in (0..len.saturating_sub(1)).rev() {
                if selected(&self.tracks, i) && !selected(&self.tracks, i + 1) {
                    self.tracks.swap(i, i + 1);
                }
            }
        }
    }

    /// Marca o desmarca una pista como predeterminada; solo puede haber una por tipo.
    pub fn set_default(&mut self, id: u64, value: bool) {
        let Some(kind) = self.position(id).map(|i| self.tracks[i].kind()) else {
            return;
        };
        for track in self.tracks.iter_mut().filter(|t| t.kind() == kind) {
            track.default = if value { track.id == id } else { track.default && track.id != id };
        }
    }

    pub fn enabled_tracks(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| t.enabled)
    }

    /// Si el formato de salida ha cambiado, desmarca las pistas que el nuevo no admite y vuelve a
    /// marcar las que solo estaban desmarcadas por no ser compatibles con el anterior.
    pub fn sync_format(&mut self) {
        let new = self.output_format();
        let new_name = new.map(|f| f.name());
        if new_name == self.synced_format {
            return;
        }
        let old = self.synced_format.and_then(formats::by_name);
        self.synced_format = new_name;
        let Some(new) = new else { return };
        for track in &mut self.tracks {
            let supported = |f: &dyn ContainerFormat| f.stream_support(&track.stream).is_supported();
            if !supported(new) {
                track.enabled = false;
            } else if old.is_some_and(|old| !supported(old)) {
                track.enabled = true;
            }
        }
    }

    /// Duración del resultado (la mayor de las pistas incluidas, contando su retraso).
    pub fn output_duration(&self) -> Option<f64> {
        self.enabled_tracks()
            .filter_map(|t| t.file_duration.map(|d| d + t.delay_ms as f64 / 1000.0))
            .reduce(f64::max)
            .or_else(|| self.main.as_ref()?.duration)
    }

    /// Cambia la extensión del destino a la del formato elegido.
    pub fn set_output_format(&mut self, format: &dyn ContainerFormat) {
        let output = self.output.trim();
        let path = if output.is_empty() {
            match &self.main {
                Some(main) => default_output_path(&main.path),
                None => return,
            }
        } else {
            PathBuf::from(output)
        };
        self.output = path.with_extension(format.default_extension()).display().to_string();
    }
}

/// `C:\videos\peli.mp4` → `C:\videos\peli-new.mp4`. Si la extensión del original no es un formato
/// de salida disponible, se usa la del formato predeterminado.
pub fn default_output_path(input: &Path) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let extension = input
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| formats::by_extension(e).is_some())
        .map(str::to_string)
        .unwrap_or_else(|| formats::default_format().default_extension().to_string());
    input.with_file_name(format!("{stem}-new.{extension}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn stream(index: usize, kind: TrackKind, codec: &str, default: bool) -> StreamInfo {
        StreamInfo {
            index,
            kind,
            codec: codec.into(),
            codec_long: String::new(),
            details: String::new(),
            language: "und".into(),
            title: String::new(),
            default,
            forced: false,
            cover: false,
        }
    }

    fn media(path: &str, streams: Vec<StreamInfo>) -> MediaInfo {
        MediaInfo {
            path: path.into(),
            format_long_name: String::new(),
            duration: Some(10.0),
            size: None,
            tags: [("title".to_string(), "Título".to_string())].into(),
            chapters: vec![Chapter { start: 0.0, title: "Inicio".into() }],
            streams,
        }
    }

    pub fn sample_project() -> Project {
        let mut project = Project::new();
        project.load_main(media(
            "C:/v/peli.mp4",
            vec![
                stream(0, TrackKind::Video, "h264", true),
                stream(1, TrackKind::Audio, "aac", true),
                stream(2, TrackKind::Data, "bin_data", false),
            ],
        ));
        project.add_external(&media(
            "C:/v/peli.es.forced.srt",
            vec![stream(0, TrackKind::Subtitle, "subrip", false)],
        ));
        project.add_external(&media(
            "C:/v/doblaje.mkv",
            vec![stream(0, TrackKind::Audio, "truehd", true), stream(1, TrackKind::Audio, "ac3", true)],
        ));
        project
    }

    #[test]
    fn output_path_gets_suffix() {
        assert_eq!(default_output_path(Path::new("C:/v/peli.mp4")), Path::new("C:/v/peli-new.mp4"));
        assert_eq!(default_output_path(Path::new("C:/v/peli.mkv")), Path::new("C:/v/peli-new.mkv"));
        assert_eq!(default_output_path(Path::new("C:/v/peli.flv")), Path::new("C:/v/peli-new.mp4"));
    }

    #[test]
    fn format_change_toggles_incompatible_tracks() {
        let mut project = sample_project();
        let enabled = |p: &Project| p.tracks.iter().map(|t| t.enabled).collect::<Vec<_>>();
        project.output = "C:/v/peli-new.avi".into();
        project.sync_format();
        // AVI: sin subtítulos; TrueHD sigue sin admitirse.
        assert_eq!(enabled(&project), [true, true, false, false, false, true]);
        project.output = "C:/v/peli-new.mkv".into();
        project.sync_format();
        // MKV: vuelven los subtítulos y se marca TrueHD (solo estaba desmarcado por incompatible).
        assert_eq!(enabled(&project), [true, true, false, true, true, true]);
    }

    #[test]
    fn loads_tracks_with_defaults() {
        let project = sample_project();
        assert_eq!(metadata::get(&project.metadata, "title"), "Título");
        let enabled: Vec<bool> = project.tracks.iter().map(|t| t.enabled).collect();
        // Datos y TrueHD no son compatibles con MP4.
        assert_eq!(enabled, [true, true, false, true, false, true]);

        let subs = &project.tracks[3];
        assert_eq!((subs.language.as_str(), subs.forced), ("spa", true));
        // El audio externo no quita el predeterminado al audio principal.
        assert!(project.tracks[1].default && !project.tracks[5].default);
    }

    #[test]
    fn default_is_exclusive_per_kind() {
        let mut project = sample_project();
        let ac3 = project.tracks[5].id;
        project.set_default(ac3, true);
        assert!(project.tracks[5].default && !project.tracks[1].default);
        assert!(project.tracks[0].default, "el vídeo no se toca");
        project.set_default(ac3, false);
        assert!(!project.tracks[5].default);
    }

    #[test]
    fn moves_and_removes() {
        let mut project = sample_project();
        let ids: Vec<u64> = project.tracks.iter().map(|t| t.id).collect();
        // Seleccionadas la 1.ª y la 3.ª: al subir, la 1.ª se queda arriba y la 3.ª sube.
        let selection = HashSet::from([ids[0], ids[2]]);
        project.move_many(&selection, -1);
        let order: Vec<u64> = project.tracks.iter().map(|t| t.id).collect();
        assert_eq!(&order[..3], &[ids[0], ids[2], ids[1]]);
        project.move_many(&selection, 1);
        assert_eq!(project.position(ids[0]), Some(1));
        let next = project.remove_many(&selection);
        assert_eq!(project.tracks.len(), ids.len() - 2);
        assert_eq!(next, Some(project.tracks[1].id));
    }
}
