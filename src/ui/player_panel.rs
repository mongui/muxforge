//! Panel lateral del reproductor: vídeo, elección de audio y subtítulo (con su retraso editable
//! en vivo), barra de tiempo, reproducir/pausa, parar y velocidad.

use eframe::egui::{self, RichText};

use crate::download::Component;
use crate::media::{TrackKind, format_duration};
use crate::player::Player;
use crate::project::{Project, Track};
use crate::i18n::{t, tf};

use super::type_ahead;

const SPEEDS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 4.0];

/// Devuelve `true` si el usuario pide descargar libmpv.
pub fn show(ui: &mut egui::Ui, player: &mut Player, project: &mut Project) -> bool {
    if let Some(error) = &player.error {
        ui.add_space(8.0);
        ui.label(RichText::new(tf("⚠ Reproductor no disponible: {0}", &[error])).color(egui::Color32::from_rgb(230, 90, 70)));
        ui.add_space(8.0);
        return Component::Mpv.missing() && ui.button(t("⬇ Descargar el reproductor…")).clicked();
    }
    if project.main.is_none() {
        ui.centered_and_justified(|ui| ui.label(RichText::new(t("Carga un vídeo para verlo aquí")).weak()));
        return false;
    }

    video(ui, player);
    ui.add_space(4.0);
    controls(ui, player);
    ui.separator();
    track_pickers(ui, player, project);
    false
}

fn video(ui: &mut egui::Ui, player: &Player) {
    let width = ui.available_width();
    let Some((texture, size)) = player.texture() else {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, width * 9.0 / 16.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        ui.put(rect, egui::Spinner::new());
        return;
    };
    let height = (width * size.y / size.x).min(ui.available_height() * 0.7);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
    // Encajar conservando la proporción.
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let image = egui::Rect::from_center_size(rect.center(), size * scale);
    // mpv sin FLIP_Y ya deja la imagen con el origen arriba, como espera egui.
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture, image, uv, egui::Color32::WHITE);
}

fn controls(ui: &mut egui::Ui, player: &Player) {
    let Some(status) = player.status() else { return };
    if !status.paused {
        // Mantener al día la barra de tiempo mientras reproduce.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    let duration = status.duration.max(0.0);

    ui.horizontal(|ui| {
        ui.label(format_time(status.position));
        let remaining = format!("-{}", format_time((duration - status.position).max(0.0)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(remaining);
            let mut position = status.position;
            ui.spacing_mut().slider_width = ui.available_width();
            let slider = ui.add_enabled(
                duration > 0.0,
                egui::Slider::new(&mut position, 0.0..=duration.max(0.001)).show_value(false),
            );
            if slider.changed() {
                player.seek(position);
            }
        });
    });

    ui.horizontal(|ui| {
        let (icon, hint) = if status.paused { ("▶", t("Reproducir")) } else { ("⏸", t("Pausa")) };
        if ui.button(icon).on_hover_text(hint).clicked() {
            // Al final del vídeo, reproducir vuelve a empezar.
            if status.paused && duration > 0.0 && status.position >= duration - 0.1 {
                player.seek(0.0);
            }
            player.set_paused(!status.paused);
        }
        if ui.button("⏹").on_hover_text(t("Parar y volver al principio")).clicked() {
            player.stop();
        }
        if ui.button("⏮").on_hover_text(t("Fotograma anterior")).clicked() {
            player.frame_step(false);
        }
        if ui.button("⏭").on_hover_text(t("Fotograma siguiente")).clicked() {
            player.frame_step(true);
        }
        ui.label(t("Velocidad:"));
        egui::ComboBox::from_id_salt("player_speed")
            .selected_text(format_speed(status.speed))
            .width(70.0)
            .show_ui(ui, |ui| {
                for speed in SPEEDS {
                    if ui.selectable_label((status.speed - speed).abs() < 0.001, format_speed(speed)).clicked() {
                        player.set_speed(speed);
                    }
                }
            });
    });
}

fn track_pickers(ui: &mut egui::Ui, player: &mut Player, project: &mut Project) {
    egui::Grid::new("player_tracks").num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label(t("Audio:"));
        track_combo(ui, "player_audio", project, TrackKind::Audio, &mut player.audio, false);
        delay_editor(ui, project, player.audio);
        ui.end_row();

        ui.label(t("Subtítulos:"));
        track_combo(ui, "player_subtitle", project, TrackKind::Subtitle, &mut player.subtitle, true);
        delay_editor(ui, project, player.subtitle);
        ui.end_row();
    });
    ui.label(
        RichText::new(t("El retraso se aplica al momento y es el mismo que el de la tabla de pistas.")).weak().small(),
    );
}

fn track_combo(ui: &mut egui::Ui, id: &str, project: &Project, kind: TrackKind, selected: &mut Option<u64>, allow_none: bool) {
    let tracks: Vec<&Track> = project.tracks.iter().filter(|t| t.kind() == kind && !t.stream.cover).collect();
    let current = selected.and_then(|id| tracks.iter().position(|t| t.id == id));
    let text = current.map_or_else(|| t("Ninguno").to_string(), |i| track_label(project, tracks[i]));
    // Opciones (None = t("Ninguno")) y sus textos de búsqueda al teclear.
    let mut options: Vec<(Option<u64>, String)> = Vec::new();
    if allow_none {
        options.push((None, t("Ninguno").to_string()));
    }
    options.extend(tracks.iter().map(|t| (Some(t.id), track_label(project, t))));
    // Se reconoce por la etiqueta entera ("#4 · spa…") o sin el número ("spa · subrip…").
    let keys: Vec<Vec<String>> = options
        .iter()
        .map(|(_, label)| {
            let rest = label.split_once(" · ").map_or(label.as_str(), |(_, rest)| rest);
            vec![type_ahead::fold(label), type_ahead::fold(rest)]
        })
        .collect();
    let current_option = options.iter().position(|(id, _)| id == selected);
    let combo_id = egui::Id::new(id);
    let response = egui::ComboBox::from_id_salt(combo_id).selected_text(text).width(ui.available_width().min(260.0)).show_ui(
        ui,
        |ui| {
            let jump = type_ahead::pick(ui, combo_id, &keys, current_option);
            for (i, (value, label)) in options.iter().enumerate() {
                if jump == Some(i) {
                    *selected = *value;
                }
                let item = ui.selectable_value(selected, *value, label);
                if jump == Some(i) {
                    item.scroll_to_me(Some(egui::Align::Center));
                }
            }
        },
    );
    if response.inner.is_none()
        && response.response.has_focus()
        && let Some(i) = type_ahead::pick(ui, combo_id, &keys, current_option)
    {
        *selected = options[i].0;
    }
}

fn delay_editor(ui: &mut egui::Ui, project: &mut Project, id: Option<u64>) {
    match id.and_then(|id| project.tracks.iter_mut().find(|t| t.id == id)) {
        Some(track) => {
            ui.add(egui::DragValue::new(&mut track.delay_ms).speed(10.0).range(-3_600_000..=3_600_000).suffix(" ms"))
                .on_hover_text(t("Retraso de la pista (arrastra o escribe; negativo = adelantar)"));
        }
        None => {
            ui.label("");
        }
    }
}

/// "#2 · spa · Título · (archivo externo)".
fn track_label(project: &Project, track: &Track) -> String {
    let number = project.tracks.iter().position(|t| t.id == track.id).map_or(0, |i| i + 1);
    let mut parts = vec![format!("#{number}"), track.language.clone(), track.stream.codec.clone()];
    if !track.title.trim().is_empty() {
        parts.push(track.title.trim().to_string());
    }
    if let Some(name) = track.path.file_name().filter(|_| track.origin == crate::project::Origin::External) {
        parts.push(name.to_string_lossy().into_owned());
    }
    parts.join(" · ")
}

fn format_time(seconds: f64) -> String {
    format_duration(seconds)
}

fn format_speed(speed: f64) -> String {
    format!("{}×", format!("{speed}").replace('.', ","))
}
