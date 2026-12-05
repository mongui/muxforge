//! Extracción de una pista a un archivo independiente.

use std::ffi::OsString;
use std::path::PathBuf;

use super::{FfmpegJob, PushArgs, base_args, input_path};
use crate::language;
use crate::media::TrackKind;
use crate::project::Track;

/// Cómo se guarda una pista extraída.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtractTarget {
    pub extension: &'static str,
    /// Muxer de ffmpeg (`-f`), para no depender de que adivine por la extensión.
    pub muxer: &'static str,
    /// Códec de conversión; `None` copia la pista tal cual.
    pub codec: Option<&'static str>,
}

const fn target(extension: &'static str, muxer: &'static str) -> Option<ExtractTarget> {
    Some(ExtractTarget { extension, muxer, codec: None })
}

/// `None` si la pista no se puede extraer (datos, adjuntos).
pub fn target_for(track: &Track) -> Option<ExtractTarget> {
    let codec = track.stream.codec.as_str();
    match track.kind() {
        TrackKind::Video if track.stream.cover => match codec {
            "png" => target("png", "image2"),
            _ => target("jpg", "image2"),
        },
        TrackKind::Video => match codec {
            "h264" => target("h264", "h264"),
            "hevc" => target("h265", "hevc"),
            "vvc" => target("h266", "vvc"),
            "mpeg1video" => target("m1v", "mpeg1video"),
            "mpeg2video" => target("m2v", "mpeg2video"),
            "mpeg4" => target("m4v", "m4v"),
            "av1" | "vp8" | "vp9" => target("ivf", "ivf"),
            _ => target("mkv", "matroska"),
        },
        TrackKind::Audio => match codec {
            "aac" => target("aac", "adts"),
            "mp3" => target("mp3", "mp3"),
            "mp2" => target("mp2", "mp2"),
            "ac3" => target("ac3", "ac3"),
            "eac3" => target("eac3", "eac3"),
            "dts" => target("dts", "dts"),
            "truehd" => target("thd", "truehd"),
            "flac" => target("flac", "flac"),
            "opus" => target("opus", "opus"),
            "vorbis" => target("ogg", "ogg"),
            "alac" => target("m4a", "ipod"),
            c if c.starts_with("pcm_") => target("wav", "wav"),
            _ => target("mka", "matroska"),
        },
        TrackKind::Subtitle => match codec {
            // mov_text no tiene formato de archivo propio: se convierte a SRT.
            "mov_text" => Some(ExtractTarget { extension: "srt", muxer: "srt", codec: Some("srt") }),
            "subrip" | "srt" => target("srt", "srt"),
            "ass" | "ssa" => target("ass", "ass"),
            "webvtt" => target("vtt", "webvtt"),
            "hdmv_pgs_subtitle" => target("sup", "sup"),
            _ => target("mks", "matroska"),
        },
        TrackKind::Data | TrackKind::Attachment => None,
    }
}

/// `Pelicula.mp4`, pista 3 en español → `Pelicula.pista3.spa.srt`
pub fn suggested_file_name(track: &Track, target: &ExtractTarget) -> String {
    let stem = track.path.file_stem().unwrap_or_default().to_string_lossy();
    let mut name = format!("{stem}.pista{}", track.stream.index);
    let lang = track.language.trim();
    if !lang.is_empty() && lang != language::UNDEFINED {
        name.push('.');
        name.push_str(lang);
    }
    format!("{name}.{}", target.extension)
}

pub fn build(track: &Track, target: &ExtractTarget, output: PathBuf) -> FfmpegJob {
    let mut args = base_args();
    let mut files = Vec::new();
    args.push_args([OsString::from("-i"), input_path(&track.path, &mut files)]);
    args.push_args(["-map".to_string(), format!("0:{}", track.stream.index)]);
    args.push_args(["-c", target.codec.unwrap_or("copy")]);
    args.push_args(["-map_chapters", "-1"]);
    if target.muxer == "image2" {
        args.push_args(["-update", "1", "-frames:v", "1"]);
    }
    // Si el usuario cambió la extensión en el diálogo, que ffmpeg elija el formato por ella.
    let same_extension = output
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(target.extension));
    if same_extension {
        args.push_args(["-f", target.muxer]);
    }
    args.push(output.clone().into_os_string());
    FfmpegJob { args, duration: track.file_duration, output, files }
}
