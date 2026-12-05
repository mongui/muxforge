//! AVI. Contenedor antiguo: sin subtítulos, sin capítulos y sin idioma por pista.

use super::{CodecSupport, ContainerFormat};
use crate::media::TrackKind;

pub struct Avi;

impl ContainerFormat for Avi {
    fn name(&self) -> &'static str {
        "AVI"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["avi"]
    }

    fn muxer(&self) -> &'static str {
        "avi"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video => match codec {
                "h264" | "hevc" | "mpeg4" | "msmpeg4v3" | "mpeg2video" | "mpeg1video" | "mjpeg" => {
                    Copy
                }
                _ => Unsupported("Códec de vídeo no admitido en AVI"),
            },
            TrackKind::Audio => match codec {
                "mp3" | "mp2" | "ac3" | "eac3" | "dts" | "aac" | "flac" | "vorbis" => Copy,
                c if c.starts_with("pcm_") => Copy,
                _ => Unsupported("Códec de audio no admitido en AVI"),
            },
            TrackKind::Subtitle => Unsupported("AVI no admite subtítulos"),
            TrackKind::Data | TrackKind::Attachment => Unsupported("AVI no admite esta pista"),
        }
    }

    // AVI usa H.264/H.265 en formato "Annex B"; los de MP4/MKV hay que convertirlos al copiar.
    fn bitstream_filter(&self, kind: TrackKind, codec: &str) -> Option<&'static str> {
        match (kind, codec) {
            (TrackKind::Video, "h264") => Some("h264_mp4toannexb"),
            (TrackKind::Video, "hevc") => Some("hevc_mp4toannexb"),
            _ => None,
        }
    }

    fn supports_chapters(&self) -> bool {
        false
    }

    fn supports_track_metadata(&self) -> bool {
        false
    }
}
