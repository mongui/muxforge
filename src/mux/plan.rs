//! Construcción del comando ffmpeg que genera el archivo de salida a partir del proyecto.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{FfmpegJob, PushArgs, base_args, input_path, temp_file_path};
use crate::chapters;
use crate::formats::{self, AttachmentMode, CodecSupport};
use crate::language;
use crate::metadata;
use crate::media::TrackKind;
use crate::project::{Project, Track};
use crate::i18n::{t, tf};

/// Valida el proyecto y genera el trabajo. Si hay problemas, devuelve la lista de errores.
pub fn build(project: &Project) -> Result<FfmpegJob, Vec<String>> {
    let output = PathBuf::from(project.output.trim());
    let tracks: Vec<&Track> = project.enabled_tracks().collect();
    let mut errors = Vec::new();

    let format = project.output_format();
    if output.as_os_str().is_empty() {
        errors.push(t("Indica la ruta de destino.").to_string());
    } else if format.is_none() {
        let available: Vec<String> =
            formats::ALL.iter().map(|f| f.extensions().join(", ")).collect();
        errors.push(tf("Formato de destino no soportado. Extensiones disponibles: {0}.", &[&available.join(", ")]));
    } else if !output.parent().is_some_and(|dir| dir.as_os_str().is_empty() || dir.is_dir()) {
        errors.push(t("La carpeta de destino no existe.").to_string());
    }
    if tracks.is_empty() {
        errors.push(t("No hay ninguna pista marcada para incluir.").to_string());
    }
    let sources = project.main.iter().map(|m| m.path.as_path()).chain(tracks.iter().map(|t| t.path.as_path()));
    if sources.into_iter().any(|source| same_file(source, &output)) {
        errors.push(t("El destino no puede ser uno de los archivos de origen.").to_string());
    }
    if let Some(format) = format {
        for (number, track) in tracks.iter().enumerate() {
            if let CodecSupport::Unsupported(reason) =
                format.stream_support(&track.stream)
            {
                errors.push(tf(
                    "Pista #{0} ({1}, {2}): {3}.",
                    &[&(number + 1), &track.stream.kind_label(), &track.stream.codec, &t(reason)],
                ));
            }
        }
    }
    let Some(format) = format.filter(|_| errors.is_empty()) else {
        return Err(errors);
    };

    // Una entrada por cada (archivo, retraso): `-itsoffset` afecta a toda la entrada, así que una
    // pista retrasada del mismo archivo necesita abrirlo otra vez. El principal va siempre primero
    // (entrada 0) para poder copiar de él los capítulos y metadatos generales.
    let mut inputs: Vec<(&Path, i64)> = Vec::new();
    if let Some(main) = &project.main {
        inputs.push((&main.path, 0));
    }
    let track_inputs: Vec<usize> = tracks
        .iter()
        .map(|track| input_index(&mut inputs, &track.path, track.delay_ms))
        .collect();

    let duration = project.output_duration();

    // Capítulos: se escriben en un archivo FFMETADATA temporal que se añade como última entrada.
    let mut files = Vec::new();
    let chapters_file = (project.include_chapters
        && format.supports_chapters()
        && !project.chapters.is_empty())
    .then(|| {
        let path = temp_file_path("ffmetadata");
        files.push((path.clone(), chapters::to_ffmetadata(&project.chapters, duration)));
        path
    });

    // Carátula (MP4/MOV/M4A): la primera imagen JPEG/PNG entra como una pista más.
    let cover = match format.attachment_mode() {
        AttachmentMode::CoverArt => project.attachments.iter().find(|a| a.is_cover_image()),
        _ => None,
    };

    let mut args = base_args();
    for (path, delay_ms) in &inputs {
        if *delay_ms != 0 {
            args.push_args(["-itsoffset".to_string(), format!("{:.3}", *delay_ms as f64 / 1000.0)]);
        }
        args.push_args([OsString::from("-i"), input_path(path, &mut files)]);
    }
    let mut extra_inputs = inputs.len();
    let cover_input = cover.map(|cover| {
        args.push_args([OsString::from("-i"), cover.path.as_os_str().to_owned()]);
        extra_inputs += 1;
        extra_inputs - 1
    });
    if let Some(path) = &chapters_file {
        args.push_args([OsString::from("-i"), path.as_os_str().to_owned()]);
    }

    for (out, (track, input)) in tracks.iter().zip(&track_inputs).enumerate() {
        let codec = match format.stream_support(&track.stream) {
            CodecSupport::Copy => "copy",
            CodecSupport::Convert(codec) => codec,
            CodecSupport::Unsupported(_) => unreachable!("validado arriba"),
        };
        let language = match track.language.trim() {
            "" => language::UNDEFINED,
            code => code,
        };
        args.push_args(["-map".to_string(), format!("{input}:{}", track.stream.index)]);
        args.push_args([format!("-c:{out}"), codec.to_string()]);
        if codec == "copy"
            && let Some(filter) = format.bitstream_filter(track.kind(), &track.stream.codec)
        {
            args.push_args([format!("-bsf:{out}"), filter.to_string()]);
        }
        if track.kind() == TrackKind::Subtitle
            && let Some(time_base) = format.subtitle_time_base()
        {
            args.push_args([format!("-time_base:{out}"), time_base.to_string()]);
        }
        if format.supports_track_metadata() {
            args.push_args([format!("-metadata:s:{out}"), format!("language={language}")]);
            for tag in format.track_title_tags() {
                args.push_args([format!("-metadata:s:{out}"), format!("{tag}={}", track.title.trim())]);
            }
            args.push_args([format!("-disposition:{out}"), disposition(track)]);
        }
    }

    if let Some(input) = cover_input {
        let out = tracks.len();
        args.push_args(["-map".to_string(), format!("{input}:0")]);
        args.push_args([format!("-c:{out}"), "copy".to_string()]);
        args.push_args([format!("-disposition:{out}"), "attached_pic".to_string()]);
    }
    if format.attachment_mode() == AttachmentMode::Files {
        // Los adjuntos copiados del origen van antes en la numeración de adjuntos (`s:t:N`).
        let copied = tracks.iter().filter(|t| t.kind() == TrackKind::Attachment).count();
        for (i, attachment) in project.attachments.iter().enumerate() {
            let spec = format!("-metadata:s:t:{}", copied + i);
            args.push_args([OsString::from("-attach"), attachment.path.as_os_str().to_owned()]);
            args.push_args([spec.clone(), format!("mimetype={}", attachment.mime.trim())]);
            args.push_args([spec, format!("filename={}", attachment.name.trim())]);
        }
    }

    let metadata_from = if project.keep_metadata && project.main.is_some() { "0" } else { "-1" };
    args.push_args(["-map_metadata", metadata_from]);
    let chapters_from = match chapters_file {
        Some(_) => extra_inputs.to_string(),
        None => "-1".to_string(),
    };
    args.push_args(["-map_chapters".to_string(), chapters_from]);
    // Se escriben los campos con valor y se vacían los que el usuario borró del original.
    let original = project.main.as_ref().map(|m| &m.tags);
    for field in metadata::FIELDS {
        if !format.supports_global_metadata() || field.itunes && !format.itunes_tags() {
            continue;
        }
        let value = metadata::get(&project.metadata, field.key);
        let existed = project.keep_metadata && original.is_some_and(|tags| tags.contains_key(field.key));
        if !value.is_empty() || existed {
            args.push_args(["-metadata".to_string(), format!("{}={value}", field.key)]);
        }
    }
    if format.itunes_tags() && !metadata::get(&project.metadata, "show").is_empty() {
        // Tipo "Serie de TV" para que iTunes/Apple TV lo clasifiquen como episodio.
        args.push_args(["-metadata", "media_type=10"]);
    }
    args.push_args(format.extra_output_args().iter().copied());
    args.push_args(["-f", format.muxer()]);
    args.push(output.clone().into_os_string());

    Ok(FfmpegJob { args, duration, output, files })
}

fn input_index<'a>(inputs: &mut Vec<(&'a Path, i64)>, path: &'a Path, delay_ms: i64) -> usize {
    match inputs.iter().position(|&(p, d)| p == path && d == delay_ms) {
        Some(index) => index,
        None => {
            inputs.push((path, delay_ms));
            inputs.len() - 1
        }
    }
}

fn disposition(track: &Track) -> String {
    let mut flags = Vec::new();
    if track.default {
        flags.push("default");
    }
    if track.forced && track.kind() == TrackKind::Subtitle {
        flags.push("forced");
    }
    if track.stream.cover {
        flags.push("attached_pic");
    }
    if flags.is_empty() { "0".to_string() } else { flags.join("+") }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::sample_project;

    fn project_with_output() -> Project {
        let mut project = sample_project();
        project.output = std::env::temp_dir().join("muxforge-test-salida.mp4").display().to_string();
        project
    }

    #[test]
    fn builds_remux_command() {
        let job = build(&project_with_output()).unwrap();
        let cmd = job.command_line();
        assert!(cmd.contains("-i C:/v/peli.mp4 -i C:/v/peli.es.forced.srt -i C:/v/doblaje.mkv "), "{cmd}");
        assert!(cmd.contains("-map 0:0 -c:0 copy -metadata:s:0 language=und"), "{cmd}");
                assert!(cmd.contains("-c:2 mov_text -time_base:2 1/1000 -metadata:s:2 language=spa"), "{cmd}");
        assert!(cmd.contains("-disposition:2 forced"), "{cmd}");
        assert!(cmd.contains("-map 2:1 -c:3 copy"), "{cmd}");
        assert!(cmd.contains("-map_metadata 0 -map_chapters 3 -metadata title=Título"), "{cmd}");
        assert!(cmd.contains(&format!("-i {} -map 0:0", job.files[0].0.display())), "{cmd}");
        assert!(job.files[0].1.contains("title=Inicio"));
        assert!(cmd.ends_with(&format!("-f mp4 {}", job.output.display())), "{cmd}");
        assert!(!cmd.contains("-map 0:2"), "la pista de datos está desmarcada: {cmd}");
        assert_eq!(job.duration, Some(10.0));
    }

    #[test]
    fn delayed_track_gets_its_own_input() {
        let mut project = project_with_output();
        project.tracks[1].delay_ms = -1500;
        let job = build(&project).unwrap();
        let cmd = job.command_line();
        assert!(cmd.contains("-itsoffset -1.500 -i C:/v/peli.mp4"), "{cmd}");
        assert!(cmd.contains("-map 1:1 -c:1 copy"), "{cmd}");
        assert!(cmd.contains("-map 0:0 -c:0 copy"), "{cmd}");
    }

    #[test]
    fn avi_gets_bitstream_filter_and_no_track_metadata() {
        let mut project = project_with_output();
        project.output = project.output.replace(".mp4", ".avi");
        project.sync_format();
        let job = build(&project).unwrap();
        let cmd = job.command_line();
        assert!(cmd.contains("-map 0:0 -c:0 copy -bsf:0 h264_mp4toannexb -map"), "{cmd}");
        assert!(!cmd.contains("language=") && !cmd.contains("-disposition"), "{cmd}");
        assert!(cmd.contains("-map_chapters -1") && job.files.is_empty(), "{cmd}");
        assert!(cmd.ends_with(&format!("-f avi {}", job.output.display())), "{cmd}");
    }

    #[test]
    fn cover_art_and_attachments() {
        let mut project = project_with_output();
        project.add_attachment("C:/v/cover.jpg".into());
        project.add_attachment("C:/v/Fuente.ttf".into());
        project.metadata.insert("show", "Serie".into());
        let cmd = build(&project).unwrap().command_line();
        // MP4: la imagen entra como entrada 3 (antes que los capítulos) y la fuente se ignora.
        assert!(cmd.contains("-i C:/v/cover.jpg -i"), "{cmd}");
        assert!(cmd.contains("-map 3:0 -c:4 copy -disposition:4 attached_pic"), "{cmd}");
        assert!(cmd.contains("-map_chapters 4"), "{cmd}");
        assert!(!cmd.contains("Fuente.ttf"), "{cmd}");
        assert!(cmd.contains("-metadata show=Serie -metadata media_type=10"), "{cmd}");

        project.output = project.output.replace(".mp4", ".mkv");
        project.sync_format();
        let cmd = build(&project).unwrap().command_line();
        assert!(cmd.contains("-attach C:/v/Fuente.ttf -metadata:s:t:1 mimetype=application/x-truetype-font -metadata:s:t:1 filename=Fuente.ttf"), "{cmd}");
        assert!(!cmd.contains("attached_pic") && !cmd.contains("media_type"), "{cmd}");
    }

    #[test]
    fn rejects_invalid_projects() {
        let mut project = project_with_output();
        project.tracks[4].enabled = true; // TrueHD
        let errors = build(&project).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("TrueHD"));

        project.output = "salida.xyz".into();
        project.tracks.iter_mut().for_each(|t| t.enabled = false);
        let errors = build(&project).unwrap_err();
        assert_eq!(errors.len(), 2, "{errors:?}");
    }
}
