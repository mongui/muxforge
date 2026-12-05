//! MP4 (MPEG-4 Part 14).

use super::{AttachmentMode, CodecSupport, ContainerFormat};
use crate::media::TrackKind;

pub struct Mp4;

impl ContainerFormat for Mp4 {
    fn name(&self) -> &'static str {
        "MP4"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["mp4", "m4v"]
    }

    fn muxer(&self) -> &'static str {
        "mp4"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video => match codec {
                "h264" | "hevc" | "vvc" | "av1" | "vp9" | "mpeg4" | "mpeg2video" | "mpeg1video"
                | "mjpeg" | "png" => Copy,
                _ => Unsupported("Códec de vídeo no admitido en MP4"),
            },
            TrackKind::Audio => match codec {
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "dts" | "flac" | "opus" | "vorbis"
                | "alac" => Copy,
                c if c.starts_with("pcm_") => Copy,
                "truehd" => Unsupported("TrueHD en MP4 es experimental en ffmpeg"),
                _ => Unsupported("Códec de audio no admitido en MP4"),
            },
            TrackKind::Subtitle => match codec {
                "mov_text" | "dvd_subtitle" => Copy,
                // MP4 solo admite subtítulos de texto como mov_text (se pierden los estilos ASS).
                "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "text" => Convert("mov_text"),
                "hdmv_pgs_subtitle" | "dvb_subtitle" => {
                    Unsupported("MP4 no admite subtítulos de imagen PGS/DVB")
                }
                _ => Unsupported("Formato de subtítulos no admitido en MP4"),
            },
            TrackKind::Data => Unsupported("Las pistas de datos no se copian a MP4"),
            TrackKind::Attachment => Unsupported("MP4 no admite adjuntos"),
        }
    }

    fn bitstream_filter(&self, kind: TrackKind, codec: &str) -> Option<&'static str> {
        (kind == TrackKind::Subtitle && codec == "mov_text").then_some(super::DROP_EMPTY_MOV_TEXT)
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

    // Muchos reproductores leen el nombre de la pista MP4 de `handler_name`.
    fn track_title_tags(&self) -> &'static [&'static str] {
        &["title", "handler_name"]
    }

    // Índice al principio del archivo: permite empezar a reproducir sin leerlo entero.
    fn extra_output_args(&self) -> &'static [&'static str] {
        &["-movflags", "+faststart"]
    }
}
