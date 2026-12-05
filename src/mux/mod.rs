//! Trabajos de ffmpeg: generar el archivo nuevo (remux) y extraer pistas.

pub mod extract;
pub mod plan;
pub mod runner;

use std::ffi::OsString;
use std::path::PathBuf;

/// Una invocación de ffmpeg lista para ejecutar.
#[derive(Clone, Debug)]
pub struct FfmpegJob {
    pub args: Vec<OsString>,
    /// Duración esperada de la salida, para calcular el progreso.
    pub duration: Option<f64>,
    pub output: PathBuf,
    /// Archivos auxiliares (p. ej. capítulos) que se escriben antes de lanzar ffmpeg y se borran
    /// al terminar.
    pub files: Vec<(PathBuf, String)>,
}

impl FfmpegJob {
    /// Línea de comando legible para el registro.
    pub fn command_line(&self) -> String {
        let args = self.args.iter().map(|arg| {
            let arg = arg.to_string_lossy();
            if arg.is_empty() || arg.contains([' ', '"']) {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.into_owned()
            }
        });
        std::iter::once("ffmpeg".to_string()).chain(args).collect::<Vec<_>>().join(" ")
    }
}

/// Ruta única en la carpeta temporal para archivos auxiliares de un trabajo.
fn temp_file_path(extension: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("muxforge-{}-{n}.{extension}", std::process::id()))
}

/// Ruta que se pasa a ffmpeg con `-i`. Los WebVTT con cabeceras `Region:` (sintaxis antigua que
/// usan YouTube, 3Cat…) hacen que el demuxer de ffmpeg no lea ninguna cue: se pasa una copia
/// temporal sin esas líneas, que se añade a `files`.
fn input_path(path: &std::path::Path, files: &mut Vec<(PathBuf, String)>) -> OsString {
    let is_vtt = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt"));
    if is_vtt
        && let Ok(text) = std::fs::read_to_string(path)
        && let Some(clean) = strip_webvtt_regions(&text)
    {
        let temp = temp_file_path("vtt");
        files.push((temp.clone(), clean));
        return temp.into_os_string();
    }
    path.as_os_str().to_owned()
}

/// Quita las líneas `Region:` de la cabecera (antes de la primera cue). `None` si no hay ninguna.
pub fn strip_webvtt_regions(text: &str) -> Option<String> {
    let header_end = text.find("-->").map_or(text.len(), |i| text[..i].rfind('\n').map_or(0, |n| n + 1));
    let (header, body) = text.split_at(header_end);
    let kept: String = header.split_inclusive('\n').filter(|line| !line.starts_with("Region:")).collect();
    (kept.len() != header.len()).then(|| kept + body)
}

/// Argumentos comunes: sin preguntas, solo avisos en stderr y progreso legible por stdout.
fn base_args() -> Vec<OsString> {
    ["-hide_banner", "-nostdin", "-y", "-v", "warning", "-nostats", "-progress", "pipe:1"]
        .into_iter()
        .map(OsString::from)
        .collect()
}

/// Ayuda para construir listas de argumentos mezclando textos y rutas.
trait PushArgs {
    fn push_args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>;
}

impl PushArgs for Vec<OsString> {
    fn push_args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.extend(args.into_iter().map(Into::into));
    }
}

/// Pruebas con ffmpeg real sobre un archivo de muestra. Se lanzan a mano:
/// `$env:MUXFORGE_SAMPLE="C:\ruta\video.mp4"; cargo test -- --ignored --nocapture`
/// Escriben `<video>-new.mp4` (y lo sobrescriben en cada ejecución) y archivos pequeños en la
/// carpeta temporal.
#[cfg(test)]
mod tests {
    #[test]
    fn strips_webvtt_region_headers() {
        let vtt = "WEBVTT\r\n\r\nRegion: id=r1 width=100%\r\nRegion: id=r2\r\n\r\n1\r\n00:00:01.000 --> 00:00:02.000 region:r1\r\nRegion: texto\r\n";
        let clean = super::strip_webvtt_regions(vtt).unwrap();
        assert_eq!(clean, "WEBVTT\r\n\r\n\r\n1\r\n00:00:01.000 --> 00:00:02.000 region:r1\r\nRegion: texto\r\n");
        assert!(super::strip_webvtt_regions("WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHola\n").is_none());
    }
}

#[cfg(test)]
mod e2e {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;

    use super::runner::{self, JobEvent};
    use super::{FfmpegJob, extract, plan};
    use crate::media::{self, TrackKind};
    use crate::project::{Project, default_output_path};

    fn sample() -> PathBuf {
        std::env::var_os("MUXFORGE_SAMPLE").expect("define MUXFORGE_SAMPLE").into()
    }

    fn run(job: &FfmpegJob) {
        let (tx, rx) = mpsc::channel();
        runner::spawn(job, move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        let mut last_progress = 0.0;
        for event in rx {
            match event {
                JobEvent::Progress(p) => last_progress = p,
                JobEvent::Log(line) => println!("ffmpeg: {line}"),
                JobEvent::Finished(result) => {
                    result.unwrap();
                    break;
                }
            }
        }
        assert_eq!(last_progress, 1.0);
    }

    fn write_srt(path: &Path) {
        std::fs::write(path, "1\n00:00:01,000 --> 00:00:03,000\nHola\n").unwrap();
    }

    #[test]
    #[ignore]
    fn remux_sample() {
        let sample = sample();
        let srt = std::env::temp_dir().join("muxforge-e2e.es.forced.srt");
        write_srt(&srt);

        let mut project = Project::new();
        project.load_main(media::probe(&sample).unwrap());
        project.add_external(&media::probe(&srt).unwrap());
        let main_tracks = project.tracks.len() - 1;

        // Quitar la última pista del principal, retrasar el primer audio, renombrar y poner el
        // subtítulo externo primero entre los subtítulos y como predeterminado.
        let last = project.tracks[main_tracks - 1].id;
        project.remove_many(&std::collections::HashSet::from([last]));
        let audio = project.tracks.iter().position(|t| t.kind() == TrackKind::Audio).unwrap();
        project.tracks[audio].delay_ms = 500;
        project.tracks[audio].title = "Audio principal".into();
        let srt_id = project.tracks.last().unwrap().id;
        project.set_default(srt_id, true);
        project.metadata.insert("title", "Prueba MuxForge".into());

        let job = plan::build(&project).unwrap();
        assert_eq!(job.output, default_output_path(&sample));
        println!("{}", job.command_line());
        run(&job);

        let result = media::probe(&job.output).unwrap();
        assert_eq!(result.tags["title"], "Prueba MuxForge");
        assert_eq!(result.streams.len(), project.enabled_tracks().count());
        let out_audio = &result.streams[audio];
        assert_eq!(out_audio.title, "Audio principal");
        let out_srt = result.streams.last().unwrap();
        assert_eq!((out_srt.codec.as_str(), out_srt.language.as_str()), ("mov_text", "spa"));
        assert!(out_srt.default);
        for stream in &result.streams {
            println!("{:?} {} {} '{}' default={} forced={}", stream.kind, stream.codec, stream.language, stream.title, stream.default, stream.forced);
        }
    }

    /// Remux a MKV y AVI con capítulos generados. Borra cada salida tras comprobarla.
    #[test]
    #[ignore]
    fn remux_sample_other_formats() {
        let sample = sample();
        for (extension, expect_chapters, expect_subs) in [("mkv", true, true), ("avi", false, false)] {
            let mut project = Project::new();
            project.load_main(media::probe(&sample).unwrap());
            project.output = sample.with_file_name(format!("muxforge-e2e.{extension}")).display().to_string();
            project.sync_format();
            project.chapters = crate::chapters::generate(300.0, project.output_duration().unwrap());
            project.chapters[0].title = "Intro = ñ".into();

            let job = plan::build(&project).unwrap();
            println!("{}", job.command_line());
            run(&job);
            let result = media::probe(&job.output);
            std::fs::remove_file(&job.output).unwrap();
            let result = result.unwrap();
            for stream in &result.streams {
                println!("  {:?} {} {} default={}", stream.kind, stream.codec, stream.language, stream.default);
            }
            assert_eq!(result.streams.len(), project.enabled_tracks().count());
            assert_eq!(result.streams[0].codec, "h264");
            let subs = result.streams.iter().any(|s| s.kind == TrackKind::Subtitle);
            assert_eq!(subs, expect_subs);
            if expect_chapters {
                assert_eq!(result.chapters.len(), 5);
                assert_eq!(result.chapters[0].title, "Intro = ñ");
                assert!(result.streams.iter().any(|s| s.codec == "subrip"));
            } else {
                assert!(result.chapters.is_empty());
            }
        }
    }

    /// Carátula, adjuntos, metadatos y el resto de formatos. Requiere `MUXFORGE_COVER` (jpg) y
    /// `MUXFORGE_FONT` (ttf).
    #[test]
    #[ignore]
    fn remux_sample_extras() {
        let sample = sample();
        let cover: PathBuf = std::env::var_os("MUXFORGE_COVER").expect("MUXFORGE_COVER").into();
        let font: PathBuf = std::env::var_os("MUXFORGE_FONT").expect("MUXFORGE_FONT").into();
        for extension in ["mp4", "mkv", "mov", "ts", "m4a"] {
            let mut project = Project::new();
            project.load_main(media::probe(&sample).unwrap());
            project.output = sample.with_file_name(format!("muxforge-e2e.{extension}")).display().to_string();
            project.sync_format();
            project.add_attachment(cover.clone());
            project.add_attachment(font.clone());
            project.metadata.insert("show", "Belzebubs".into());
            project.metadata.insert("season_number", "1".into());
            project.metadata.insert("date", "2019".into());
            project.chapters = crate::chapters::generate(600.0, 1288.0);

            let job = plan::build(&project).unwrap();
            println!("{}", job.command_line());
            run(&job);
            let result = media::probe(&job.output);
            std::fs::remove_file(&job.output).unwrap();
            let result = result.unwrap();
            let summary: Vec<String> = result.streams.iter().map(|s| format!("{:?}:{}{}", s.kind, s.codec, if s.cover { "(carátula)" } else { "" })).collect();
            println!("  {extension}: {} | capítulos={} | date={:?} show={:?}", summary.join(" "), result.chapters.len(), result.tags.get("date"), result.tags.get("show"));
            let expected_date = (extension != "ts").then_some("2019");
            assert_eq!(result.tags.get("date").map(String::as_str), expected_date, "{extension}");
            match extension {
                "mp4" | "m4a" => {
                    assert!(result.streams.iter().any(|s| s.cover), "{extension}: sin carátula");
                    assert_eq!(result.tags.get("show").map(String::as_str), Some("Belzebubs"));
                    assert_eq!(result.chapters.len(), 3, "{extension}");
                }
                "mkv" => {
                    assert!(result.streams.iter().any(|s| s.kind == TrackKind::Attachment && s.codec == "ttf"), "mkv: sin fuente");
                    assert_eq!(result.chapters.len(), 3);
                }
                "mov" => assert_eq!(result.chapters.len(), 3),
                _ => assert!(result.chapters.is_empty()),
            }
        }
    }

    #[test]
    #[ignore]
    fn extract_sample_tracks() {
        let mut project = Project::new();
        project.load_main(media::probe(&sample()).unwrap());
        for kind in [TrackKind::Audio, TrackKind::Subtitle] {
            let track = project.tracks.iter().find(|t| t.kind() == kind).unwrap();
            let target = extract::target_for(track).unwrap();
            let output = std::env::temp_dir().join(extract::suggested_file_name(track, &target));
            run(&extract::build(track, &target, output.clone()));
            let info = media::probe(&output).unwrap();
            println!("{} -> {} ({})", output.display(), info.streams[0].codec, info.format_long_name);
            std::fs::remove_file(output).unwrap();
        }
    }
}
