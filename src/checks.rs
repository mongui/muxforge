//! Comprobación previa: avisos que no impiden generar el archivo pero conviene revisar.

use crate::chapters;
use crate::formats::{AttachmentMode, CodecSupport};
use crate::language;
use crate::media::{TrackKind, format_duration};
use crate::metadata;
use crate::project::{Project, Track};
use crate::i18n::{t, tf};

/// Margen antes de avisar de que una pista dura más que el vídeo.
const DURATION_TOLERANCE: f64 = 2.0;

pub fn review(project: &Project) -> Vec<String> {
    let mut warnings = Vec::new();
    let Some(format) = project.output_format() else { return warnings };
    let tracks: Vec<(usize, &Track)> = project.enabled_tracks().enumerate().map(|(i, t)| (i + 1, t)).collect();
    let label = |n: usize, t: &Track| tf("Pista #{0} ({1})", &[&n, &t.stream.kind_label()]);

    // Pistas sin idioma.
    if format.supports_track_metadata() {
        let unnamed: Vec<String> = tracks
            .iter()
            .filter(|(_, t)| matches!(t.kind(), TrackKind::Audio | TrackKind::Subtitle))
            .filter(|(_, t)| matches!(t.language.trim(), "" | language::UNDEFINED))
            .map(|(n, _)| format!("#{n}"))
            .collect();
        if !unnamed.is_empty() {
            warnings.push(tf("Pistas de audio/subtítulos sin idioma: {0}.", &[&unnamed.join(", ")]));
        }

        // Varias predeterminadas del mismo tipo.
        for kind in [TrackKind::Video, TrackKind::Audio, TrackKind::Subtitle] {
            let defaults: Vec<String> = tracks
                .iter()
                .filter(|(_, t)| t.kind() == kind && t.default && !t.stream.cover)
                .map(|(n, _)| format!("#{n}"))
                .collect();
            if defaults.len() > 1 {
                warnings.push(tf(
                    "Varias pistas de {0} predeterminadas ({1}); los reproductores elegirán una cualquiera.",
                    &[&kind.label().to_lowercase(), &defaults.join(", ")],
                ));
            }
        }
    } else if tracks.iter().any(|(_, t)| !t.title.trim().is_empty() || t.language != language::UNDEFINED) {
        warnings.push(tf("{0} no guarda idioma ni título de las pistas; se perderán.", &[&format.name()]));
    }

    // Duraciones respecto al vídeo.
    let video_duration = tracks
        .iter()
        .find(|(_, t)| t.kind() == TrackKind::Video && !t.stream.cover)
        .and_then(|(_, t)| t.file_duration.map(|d| d + t.delay_ms as f64 / 1000.0));
    match video_duration {
        None if project.main.as_ref().is_some_and(|m| m.has_video()) => {
            warnings.push(t("No hay ninguna pista de vídeo incluida.").to_string());
        }
        Some(video) => {
            for (n, track) in &tracks {
                if let Some(duration) = track.file_duration.map(|d| d + track.delay_ms as f64 / 1000.0)
                    && track.kind() != TrackKind::Video
                    && duration > video + DURATION_TOLERANCE
                {
                    warnings.push(tf(
                        "{0} dura {1} y el vídeo {2}: ¿retraso o archivo equivocado?",
                        &[&label(*n, track), &format_duration(duration), &format_duration(video)],
                    ));
                }
            }
        }
        None => {}
    }

    // Conversiones con pérdida de estilos.
    for (n, track) in &tracks {
        if let CodecSupport::Convert(target) = format.stream_support(&track.stream)
            && matches!(track.stream.codec.as_str(), "ass" | "ssa")
        {
            warnings.push(tf("{0}: los estilos ASS se pierden al convertir a {1}.", &[&label(*n, track), &target]));
        }
    }

    // Capítulos.
    if project.include_chapters && !project.chapters.is_empty() {
        if !format.supports_chapters() {
            warnings.push(tf("{0} no admite capítulos; no se incluirán.", &[&format.name()]));
        } else {
            let mut sorted = project.chapters.clone();
            chapters::normalize(&mut sorted);
            if sorted.len() < project.chapters.len() {
                warnings.push(t("Hay capítulos con el mismo inicio; solo se guardará uno.").to_string());
            } else if sorted != project.chapters {
                warnings.push(t("Los capítulos no están en orden; se ordenarán por tiempo.").to_string());
            }
            if let Some(duration) = project.output_duration()
                && let Some(last) = sorted.last()
                && last.start >= duration
            {
                warnings.push(tf(
                    "El capítulo \"{0}\" empieza después del final del archivo ({1}).",
                    &[&last.title, &format_duration(duration)],
                ));
            }
        }
    }

    // Adjuntos.
    if !project.attachments.is_empty() {
        match format.attachment_mode() {
            AttachmentMode::Files => {}
            AttachmentMode::None => {
                warnings.push(tf("{0} no admite adjuntos; no se incluirán.", &[&format.name()]));
            }
            AttachmentMode::CoverArt => {
                let covers = project.attachments.iter().filter(|a| a.is_cover_image()).count();
                if covers < project.attachments.len() {
                    warnings.push(tf(
                        "{0} solo admite una carátula JPEG/PNG; el resto de adjuntos no se incluirán.",
                        &[&format.name()],
                    ));
                } else if covers > 1 {
                    warnings.push(t("Solo se usará la primera imagen como carátula.").to_string());
                }
                if covers > 0 && tracks.iter().any(|(_, t)| t.stream.cover) {
                    warnings.push(t("Ya hay una carátula entre las pistas; quedarán dos.").to_string());
                }
            }
        }
    }

    // Metadatos que el formato no guarda.
    if !format.supports_global_metadata() {
        if metadata::FIELDS.iter().any(|f| !metadata::get(&project.metadata, f.key).is_empty()) {
            warnings.push(tf("{0} no guarda metadatos generales (título, fecha…).", &[&format.name()]));
        }
    } else if !format.itunes_tags() {
        let lost: Vec<&str> = metadata::FIELDS
            .iter()
            .filter(|f| f.itunes && !metadata::get(&project.metadata, f.key).is_empty())
            .map(|f| t(f.label))
            .collect();
        if !lost.is_empty() {
            warnings.push(tf("{0} no guarda: {1}.", &[&format.name(), &lost.join(", ")]));
        }
    }

    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::sample_project;

    #[test]
    fn reports_common_problems() {
        let mut project = sample_project();
        project.output = "C:/v/salida.mp4".into();
        project.tracks[5].default = true; // segunda pista de audio predeterminada
        project.metadata.insert("show", "Serie".into());
        let warnings = review(&project);
        assert!(warnings.iter().any(|w| w.contains("sin idioma: #2, #4")), "{warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("audio predeterminadas (#2, #4)")), "{warnings:?}");
        assert!(!warnings.iter().any(|w| w.contains("no guarda")), "{warnings:?}");

        project.output = "C:/v/salida.mkv".into();
        project.sync_format();
        let warnings = review(&project);
        assert!(warnings.iter().any(|w| w.contains("MKV no guarda: Serie")), "{warnings:?}");
    }
}
