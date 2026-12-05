//! M4A / M4B: MP4 solo de audio (iTunes), con carátula y capítulos (audiolibros).

use super::{AttachmentMode, CodecSupport, ContainerFormat};
use crate::media::{StreamInfo, TrackKind};

pub struct M4a;

impl ContainerFormat for M4a {
    fn name(&self) -> &'static str {
        "M4A"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["m4a", "m4b"]
    }

    fn muxer(&self) -> &'static str {
        "ipod"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video => Unsupported("M4A es solo de audio (admite carátula)"),
            TrackKind::Audio => match codec {
                "aac" | "alac" | "ac3" => Copy,
                _ => Unsupported("M4A solo admite audio AAC, ALAC o AC-3"),
            },
            TrackKind::Subtitle => match codec {
                "mov_text" => Copy,
                "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "text" => Convert("mov_text"),
                _ => Unsupported("Formato de subtítulos no admitido en M4A"),
            },
            TrackKind::Data | TrackKind::Attachment => Unsupported("M4A no admite esta pista"),
        }
    }

    fn stream_support(&self, stream: &StreamInfo) -> CodecSupport {
        match (stream.cover, stream.codec.as_str()) {
            (true, "mjpeg" | "png") => CodecSupport::Copy,
            _ => self.codec_support(stream.kind, &stream.codec),
        }
    }

    fn track_title_tags(&self) -> &'static [&'static str] {
        &["title", "handler_name"]
    }

    fn extra_output_args(&self) -> &'static [&'static str] {
        &["-movflags", "+faststart"]
    }

    fn attachment_mode(&self) -> AttachmentMode {
        AttachmentMode::CoverArt
    }

    fn itunes_tags(&self) -> bool {
        true
    }

    // Los mov_text salen con base 1/1000000 y ffmpeg genera entonces una pista de capítulos
    // QuickTime inválida ("Referenced QT chapter track not found"). Con 1/1000 queda bien.
    fn subtitle_time_base(&self) -> Option<&'static str> {
        Some("1/1000")
    }
}
