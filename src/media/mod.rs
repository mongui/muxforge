//! Información de archivos multimedia tal como la devuelve ffprobe.

mod probe;

use std::collections::HashMap;
use std::path::PathBuf;

use crate::chapters::Chapter;
use crate::i18n::t;

pub use probe::{probe, probe_chapters};

/// Extensiones que se ofrecen en los diálogos de apertura (ffprobe puede leer muchas más).
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "m2ts", "mts", "mpg", "mpeg", "vob", "flv",
    "wmv", "ogv", "3gp",
];
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "m4a", "aac", "ac3", "eac3", "dts", "thd", "mp3", "mp2", "flac", "opus", "ogg", "wav", "mka",
    "wma", "alac",
];
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sup", "mks", "ttml"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
    Data,
    Attachment,
}

impl TrackKind {
    fn from_codec_type(codec_type: &str) -> Self {
        match codec_type {
            "video" => TrackKind::Video,
            "audio" => TrackKind::Audio,
            "subtitle" => TrackKind::Subtitle,
            "attachment" => TrackKind::Attachment,
            _ => TrackKind::Data,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrackKind::Video => t("Vídeo"),
            TrackKind::Audio => t("Audio"),
            TrackKind::Subtitle => t("Subtítulos"),
            TrackKind::Data => t("Datos"),
            TrackKind::Attachment => t("Adjunto"),
        }
    }
}

/// Una pista (stream) de un archivo.
#[derive(Clone, Debug)]
pub struct StreamInfo {
    /// Índice del stream dentro de su archivo (el que usa `-map archivo:índice`).
    pub index: usize,
    pub kind: TrackKind,
    /// Nombre corto del códec según ffmpeg (`h264`, `aac`, `mov_text`...).
    pub codec: String,
    pub codec_long: String,
    /// Resumen legible: resolución, fps, canales, frecuencia...
    pub details: String,
    pub language: String,
    pub title: String,
    pub default: bool,
    pub forced: bool,
    /// Imagen de carátula (vídeo con disposición `attached_pic`).
    pub cover: bool,
}

impl StreamInfo {
    pub fn kind_label(&self) -> &'static str {
        if self.cover { t("Carátula") } else { self.kind.label() }
    }
}

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub format_long_name: String,
    pub duration: Option<f64>,
    pub size: Option<u64>,
    /// Etiquetas generales del archivo, con las claves en minúsculas.
    pub tags: HashMap<String, String>,
    pub chapters: Vec<Chapter>,
    pub streams: Vec<StreamInfo>,
}

impl MediaInfo {
    pub fn has_video(&self) -> bool {
        self.streams
            .iter()
            .any(|s| s.kind == TrackKind::Video && !s.cover)
    }

    pub fn summary(&self) -> String {
        let mut parts = vec![self.format_long_name.clone()];
        if let Some(duration) = self.duration {
            parts.push(format_duration(duration));
        }
        if let Some(size) = self.size {
            parts.push(format_size(size));
        }
        parts.push(match self.streams.len() {
            1 => crate::i18n::t("1 pista").to_string(),
            n => crate::i18n::tf("{0} pistas", &[&n]),
        });
        if !self.chapters.is_empty() {
            parts.push(match self.chapters.len() {
            1 => crate::i18n::t("1 capítulo").to_string(),
            n => crate::i18n::tf("{0} capítulos", &[&n]),
        });
        }
        parts.join(" · ")
    }
}

pub fn format_duration(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let number = if unit == 0 { format!("{value}") } else { format!("{value:.1}") };
    format!("{} {}", number.replace('.', ","), UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_values() {
        assert_eq!(format_duration(1288.04), "21:28");
        assert_eq!(format_duration(3725.0), "1:02:05");
        assert_eq!(format_size(805_294_874), "768,0 MB");
        assert_eq!(format_size(512), "512 B");
    }
}
