//! MPEG-TS (emisiones de TV, Blu-ray). Sin capítulos ni adjuntos; los subtítulos han de ser DVB.

use super::{CodecSupport, ContainerFormat};
use crate::media::TrackKind;

pub struct Ts;

impl ContainerFormat for Ts {
    fn name(&self) -> &'static str {
        "TS"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ts"]
    }

    fn muxer(&self) -> &'static str {
        "mpegts"
    }

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport {
        use CodecSupport::*;
        match kind {
            TrackKind::Video => match codec {
                "h264" | "hevc" | "vvc" | "mpeg2video" | "mpeg1video" | "mpeg4" => Copy,
                _ => Unsupported("Códec de vídeo no admitido en TS"),
            },
            TrackKind::Audio => match codec {
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "dts" | "truehd" | "opus" => Copy,
                _ => Unsupported("Códec de audio no admitido en TS"),
            },
            TrackKind::Subtitle => match codec {
                "dvb_subtitle" | "dvb_teletext" => Copy,
                _ => Unsupported("TS solo admite subtítulos DVB"),
            },
            TrackKind::Data | TrackKind::Attachment => Unsupported("TS no admite esta pista"),
        }
    }

    // TS guarda el idioma, pero no títulos de pista.
    fn track_title_tags(&self) -> &'static [&'static str] {
        &[]
    }

    fn supports_chapters(&self) -> bool {
        false
    }

    fn supports_global_metadata(&self) -> bool {
        false
    }
}
