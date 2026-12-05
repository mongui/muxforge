//! QuickTime MOV. Como MP4, más ProRes, DNxHD y PCM; subtítulos como mov_text. Sin carátula ni
//! etiquetas de iTunes.

use super::{CodecSupport, ContainerFormat};
use crate::media::TrackKind;

pub struct Mov;

impl ContainerFormat for Mov {
    fn name(&self) -> &'static str {
        "MOV"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["mov"]
    }

    fn muxer(&self) -> &'static str {
        "mov"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video => match codec {
                "h264" | "hevc" | "mpeg4" | "mpeg2video" | "mpeg1video" | "mjpeg" | "png" | "prores"
                | "dnxhd" => Copy,
                _ => Unsupported("Códec de vídeo no admitido en MOV"),
            },
            TrackKind::Audio => match codec {
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "dts" | "alac" | "vorbis" => Copy,
                c if c.starts_with("pcm_") => Copy,
                _ => Unsupported("Códec de audio no admitido en MOV"),
            },
            TrackKind::Subtitle => match codec {
                "mov_text" => Copy,
                "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "text" => Convert("mov_text"),
                _ => Unsupported("Formato de subtítulos no admitido en MOV"),
            },
            TrackKind::Data | TrackKind::Attachment => Unsupported("MOV no admite esta pista"),
        }
    }

    fn track_title_tags(&self) -> &'static [&'static str] {
        &["title", "handler_name"]
    }

    fn extra_output_args(&self) -> &'static [&'static str] {
        &["-movflags", "+faststart"]
    }

    // En modo MOV ffmpeg no escribe carátula ni etiquetas de iTunes (solo en MP4/M4A).

    fn bitstream_filter(&self, kind: TrackKind, codec: &str) -> Option<&'static str> {
        (kind == TrackKind::Subtitle && codec == "mov_text").then_some(super::DROP_EMPTY_MOV_TEXT)
    }

    // Los mov_text salen con base 1/1000000 y ffmpeg genera entonces una pista de capítulos
    // QuickTime inválida ("Referenced QT chapter track not found"). Con 1/1000 queda bien.
    fn subtitle_time_base(&self) -> Option<&'static str> {
        Some("1/1000")
    }
}
