//! WebM: subconjunto de Matroska para la web (VP8/VP9/AV1, Opus/Vorbis, WebVTT).

use super::{CodecSupport, ContainerFormat};
use crate::media::TrackKind;

pub struct Webm;

impl ContainerFormat for Webm {
    fn name(&self) -> &'static str {
        "WebM"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["webm"]
    }

    fn muxer(&self) -> &'static str {
        "webm"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video => match codec {
                "vp8" | "vp9" | "av1" => Copy,
                _ => Unsupported("WebM solo admite vídeo VP8, VP9 o AV1"),
            },
            TrackKind::Audio => match codec {
                "opus" | "vorbis" => Copy,
                _ => Unsupported("WebM solo admite audio Opus o Vorbis"),
            },
            TrackKind::Subtitle => match codec {
                "webvtt" => Copy,
                "subrip" | "srt" | "ass" | "ssa" | "mov_text" | "text" => Convert("webvtt"),
                _ => Unsupported("WebM solo admite subtítulos WebVTT"),
            },
            TrackKind::Data | TrackKind::Attachment => Unsupported("WebM no admite esta pista"),
        }
    }
}
