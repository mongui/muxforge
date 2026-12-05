//! Matroska (MKV / MKA / MKS). Admite casi cualquier códec, adjuntos (fuentes) y capítulos.

use super::{AttachmentMode, CodecSupport, ContainerFormat};
use crate::media::TrackKind;

pub struct Mkv;

impl ContainerFormat for Mkv {
    fn name(&self) -> &'static str {
        "MKV"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["mkv", "mka", "mks"]
    }

    fn muxer(&self) -> &'static str {
        "matroska"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video | TrackKind::Audio => match codec {
                "?" => Unsupported("Códec desconocido"),
                _ => Copy,
            },
            TrackKind::Subtitle => match codec {
                // Los subtítulos de MP4 no existen en Matroska: se pasan a SRT sin pérdida.
                "mov_text" => Convert("srt"),
                "eia_608" => Unsupported("Subtítulos CEA-608 no admitidos en MKV"),
                _ => Copy,
            },
            TrackKind::Attachment => Copy,
            TrackKind::Data => Unsupported("Las pistas de datos no se copian a MKV"),
        }
    }

    fn attachment_mode(&self) -> AttachmentMode {
        AttachmentMode::Files
    }
}
