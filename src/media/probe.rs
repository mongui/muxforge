//! Lectura de archivos con `ffprobe -print_format json`.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::{MediaInfo, StreamInfo, TrackKind};
use crate::chapters::Chapter;
use crate::language;
use crate::tools::Tool;
use crate::i18n::{t, tf};

pub fn probe(path: &Path) -> Result<MediaInfo> {
    let info = probe_any(path)?;
    if info.streams.is_empty() {
        bail!("{}", t("El archivo no contiene pistas"));
    }
    Ok(info)
}

/// Lee los capítulos de cualquier archivo que entienda ffprobe (vídeo, FFMETADATA...).
pub fn probe_chapters(path: &Path) -> Result<Vec<Chapter>> {
    Ok(probe_any(path)?.chapters)
}

fn probe_any(path: &Path) -> Result<MediaInfo> {
    let output = Tool::Ffprobe
        .command()?
        .args(["-v", "error", "-print_format", "json"])
        .args(["-show_format", "-show_streams", "-show_chapters"])
        .arg(path)
        .output()
        .context(t("No se pudo ejecutar ffprobe"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("{}", tf("ffprobe no pudo leer el archivo: {0}", &[&stderr.trim()]));
    }
    parse(path, &output.stdout)
}

#[derive(Deserialize)]
struct RawOutput {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
    #[serde(default)]
    chapters: Vec<RawChapter>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawChapter {
    start_time: Option<String>,
    tags: HashMap<String, String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawStream {
    index: usize,
    codec_type: Option<String>,
    codec_name: Option<String>,
    codec_long_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    channels: Option<u32>,
    channel_layout: Option<String>,
    sample_rate: Option<String>,
    bit_rate: Option<String>,
    tags: HashMap<String, String>,
    disposition: HashMap<String, i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawFormat {
    format_long_name: Option<String>,
    duration: Option<String>,
    size: Option<String>,
    tags: HashMap<String, String>,
}

fn parse(path: &Path, json: &[u8]) -> Result<MediaInfo> {
    let raw: RawOutput =
        serde_json::from_slice(json).context(t("Respuesta de ffprobe no válida"))?;
    let format = raw.format.unwrap_or_default();
    let format_tags = lowercase_keys(format.tags);
    Ok(MediaInfo {
        path: path.to_path_buf(),
        format_long_name: format.format_long_name.unwrap_or_default(),
        duration: format.duration.and_then(|d| d.parse().ok()),
        size: format.size.and_then(|s| s.parse().ok()),
        tags: format_tags,
        chapters: raw
            .chapters
            .into_iter()
            .filter_map(|c| {
                let start = c.start_time?.parse().ok()?;
                let title = lowercase_keys(c.tags).remove("title").unwrap_or_default();
                Some(Chapter { start, title })
            })
            .collect(),
        streams: raw.streams.into_iter().map(stream_info).collect(),
    })
}

fn stream_info(raw: RawStream) -> StreamInfo {
    let kind = TrackKind::from_codec_type(raw.codec_type.as_deref().unwrap_or_default());
    let flag = |name: &str| raw.disposition.get(name).is_some_and(|&v| v != 0);
    let cover = kind == TrackKind::Video && flag("attached_pic");
    let codec = raw.codec_name.clone().unwrap_or_else(|| "?".into());
    let codec_long = raw.codec_long_name.clone().unwrap_or_default();
    let details = details(kind, cover, &raw, &codec_long);
    let tags = lowercase_keys(raw.tags);

    let language = tags
        .get("language")
        .filter(|l| !l.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| language::UNDEFINED.into());
    // En MP4 el nombre de la pista suele ir en `handler_name`; se ignoran los genéricos.
    let title = tags
        .get("title")
        .or_else(|| tags.get("handler_name").filter(|h| !is_generic_handler(h)))
        .cloned()
        .unwrap_or_default();

    StreamInfo {
        index: raw.index,
        kind,
        details,
        codec,
        codec_long,
        language,
        title,
        default: flag("default"),
        forced: flag("forced"),
        cover,
    }
}

fn details(kind: TrackKind, cover: bool, raw: &RawStream, codec_long: &str) -> String {
    let mut parts = Vec::new();
    match kind {
        TrackKind::Video => {
            if let (Some(w), Some(h)) = (raw.width, raw.height) {
                parts.push(format!("{w}×{h}"));
            }
            if !cover {
                let fps = [&raw.avg_frame_rate, &raw.r_frame_rate]
                    .into_iter()
                    .flatten()
                    .find_map(|rate| parse_rate(rate));
                if let Some(fps) = fps {
                    parts.push(format!("{} fps", trim_number(fps, 3)));
                }
            }
        }
        TrackKind::Audio => {
            if let Some(channels) = raw.channels {
                parts.push(match (channels, &raw.channel_layout) {
                    (1, Some(layout)) => tf("1 canal ({0})", &[&layout]),
                    (1, None) => t("1 canal").to_string(),
                    (_, Some(layout)) => tf("{0} canales ({1})", &[&channels, &layout]),
                    (_, None) => tf("{0} canales", &[&channels]),
                });
            }
            if let Some(rate) = raw.sample_rate.as_deref().and_then(|r| r.parse::<f64>().ok()) {
                parts.push(format!("{} kHz", trim_number(rate / 1000.0, 1)));
            }
        }
        TrackKind::Subtitle | TrackKind::Data | TrackKind::Attachment => {
            parts.push(codec_long.to_string());
        }
    }
    if matches!(kind, TrackKind::Video | TrackKind::Audio)
        && let Some(bitrate) = raw.bit_rate.as_deref().and_then(|b| b.parse::<f64>().ok())
    {
        parts.push(format!("{} kb/s", (bitrate / 1000.0).round()));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

/// "24000/1001" → 23.976
fn parse_rate(rate: &str) -> Option<f64> {
    let (num, den) = rate.split_once('/')?;
    let (num, den): (f64, f64) = (num.parse().ok()?, den.parse().ok()?);
    (num > 0.0 && den > 0.0).then(|| num / den)
}

fn trim_number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    text.replace('.', ",")
}

fn is_generic_handler(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    name.is_empty()
        || name.ends_with("handler")
        || name.starts_with("core media")
        || name.contains("iso media")
        || name.contains("l-smash")
}

fn lowercase_keys(map: HashMap<String, String>) -> HashMap<String, String> {
    map.into_iter().map(|(k, v)| (k.to_lowercase(), v)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "streams": [
            { "index": 0, "codec_name": "h264", "codec_type": "video", "width": 1920, "height": 1080,
              "avg_frame_rate": "24000/1001", "bit_rate": "5000000",
              "disposition": { "default": 1, "forced": 0, "attached_pic": 0 },
              "tags": { "language": "und", "handler_name": "VideoHandler" } },
            { "index": 1, "codec_name": "aac", "codec_type": "audio", "channels": 6,
              "channel_layout": "5.1", "sample_rate": "48000",
              "disposition": { "default": 0 },
              "tags": { "LANGUAGE": "spa", "handler_name": "Surround 5.1" } },
            { "index": 2, "codec_name": "mov_text", "codec_type": "subtitle",
              "codec_long_name": "MOV text", "disposition": { "forced": 1 } }
        ],
        "format": { "format_long_name": "QuickTime / MOV", "duration": "1288.042667",
                    "size": "805294874", "tags": { "title": "Limbo" } },
        "chapters": [ { "start_time": "0.000000", "tags": { "title": "Uno" } },
                      { "start_time": "60.500000" } ]
    }"#;

    #[test]
    fn parses_ffprobe_output() {
        let info = parse(Path::new("x.mp4"), SAMPLE.as_bytes()).unwrap();
        assert_eq!(info.tags["title"], "Limbo");
        assert_eq!(info.chapters.len(), 2);
        assert_eq!(info.chapters[1], Chapter { start: 60.5, title: String::new() });
        assert_eq!(info.duration, Some(1288.042667));

        let video = &info.streams[0];
        assert_eq!((video.kind, video.default, video.title.as_str()), (TrackKind::Video, true, ""));
        assert_eq!(video.details, "1920×1080 · 23,976 fps · 5000 kb/s");

        let audio = &info.streams[1];
        assert_eq!((audio.language.as_str(), audio.title.as_str()), ("spa", "Surround 5.1"));
        assert_eq!(audio.details, "6 canales (5.1) · 48 kHz");

        let subs = &info.streams[2];
        assert_eq!((subs.language.as_str(), subs.forced), ("und", true));
    }
}
