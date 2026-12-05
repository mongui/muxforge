//! Panel lateral del reproductor: vídeo, elección de audio y subtítulo (con su retraso editable
//! en vivo), barra de tiempo con marcas de capítulo, reproducir/pausa, parar, velocidad,
//! navegación por capítulos y pantalla completa.
//!
//! Los capítulos se toman del proyecto (los de la pestaña Capítulos, ya editados), no de mpv: así
//! se ven al momento al cambiarlos, sin recargar el archivo.

use eframe::egui::{self, RichText};

use crate::chapters::{self, Chapter};
use crate::download::Component;
use crate::media::{TrackKind, format_duration};
use crate::player::Player;
use crate::project::{Project, Track};
use crate::i18n::{t, tf};

use super::type_ahead;

const SPEEDS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 4.0];

/// Lo que el panel pide a la ventana principal.
#[derive(Default)]
pub struct Outcome {
    /// Descargar libmpv.
    pub download: bool,
    /// Entrar o salir de pantalla completa.
    pub toggle_fullscreen: bool,
}

pub fn show(ui: &mut egui::Ui, player: &mut Player, project: &mut Project) -> Outcome {
    let mut outcome = Outcome::default();
    if let Some(error) = &player.error {
        ui.add_space(8.0);
        ui.label(RichText::new(tf("⚠ Reproductor no disponible: {0}", &[error])).color(egui::Color32::from_rgb(230, 90, 70)));
        ui.add_space(8.0);
        outcome.download = Component::Mpv.missing() && ui.button(t("⬇ Descargar el reproductor…")).clicked();
        return outcome;
    }
    if project.main.is_none() {
        ui.centered_and_justified(|ui| ui.label(RichText::new(t("Carga un vídeo para verlo aquí")).weak()));
        return outcome;
    }

    let height = ui.available_height() * 0.7;
    outcome.toggle_fullscreen |= video(ui, player, height, false);
    ui.add_space(4.0);
    outcome.toggle_fullscreen |= controls(ui, player, &mut project.chapters, false);
    ui.separator();
    track_pickers(ui, player, project);
    outcome
}

/// Vista a pantalla completa: el vídeo ocupa todo y los controles quedan abajo. Devuelve `true`
/// si hay que salir (botón, Esc o doble clic en el vídeo).
pub fn show_fullscreen(ctx: &egui::Context, root: &mut egui::Ui, player: &Player, project: &mut Project) -> bool {
    let mut exit = false;
    egui::Panel::bottom("fullscreen_controls").show(root, |ui| {
        ui.add_space(4.0);
        exit |= controls(ui, player, &mut project.chapters, true);
        ui.add_space(2.0);
    });
    egui::CentralPanel::default().frame(egui::Frame::new().fill(egui::Color32::BLACK)).show(root, |ui| {
        let height = ui.available_height();
        exit |= video(ui, player, height, true);
    });
    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
            exit = true;
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::Space)
            && let Some(status) = player.status()
        {
            player.set_paused(!status.paused);
        }
    });
    exit
}

/// Dibuja el fotograma con como mucho `max_height` de alto. Devuelve `true` con doble clic.
fn video(ui: &mut egui::Ui, player: &Player, max_height: f32, fullscreen: bool) -> bool {
    let width = ui.available_width();
    let Some((texture, size)) = player.texture() else {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, (width * 9.0 / 16.0).min(max_height)), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        ui.put(rect, egui::Spinner::new());
        return false;
    };
    let height = (width * size.y / size.x).min(max_height);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
    // Encajar conservando la proporción.
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let image = egui::Rect::from_center_size(rect.center(), size * scale);
    // mpv sin FLIP_Y ya deja la imagen con el origen arriba, como espera egui.
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture, image, uv, egui::Color32::WHITE);
    let hint = if fullscreen { t("Doble clic: salir de pantalla completa") } else { t("Doble clic: pantalla completa") };
    response.on_hover_text(hint).double_clicked()
}

/// Barra de tiempo, botones y fila de capítulos. Devuelve `true` si se pulsa pantalla completa.
fn controls(ui: &mut egui::Ui, player: &Player, chapter_list: &mut Vec<Chapter>, fullscreen: bool) -> bool {
    let mut toggle_fullscreen = false;
    let Some(status) = player.status() else { return false };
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
            chapter_marks(ui, &slider, chapter_list, duration);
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
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (icon, hint) = if fullscreen {
                ("🗗", t("Salir de pantalla completa (Esc)"))
            } else {
                ("⛶", t("Pantalla completa (doble clic en el vídeo)"))
            };
            toggle_fullscreen = ui.button(icon).on_hover_text(hint).clicked();
        });
    });

    chapter_row(ui, player, chapter_list, status.position);
    toggle_fullscreen
}

/// Una marca vertical sobre la barra de tiempo en el inicio de cada capítulo; al pasar el ratón
/// cerca de una se muestra su título.
fn chapter_marks(ui: &egui::Ui, slider: &egui::Response, chapter_list: &[Chapter], duration: f64) {
    if duration <= 0.0 || chapter_list.is_empty() {
        return;
    }
    // El recorrido del tirador deja medio tirador libre a cada lado.
    let margin = ui.spacing().interact_size.y / 2.0;
    let track = slider.rect.shrink2(egui::vec2(margin, 0.0));
    let x_of = |start: f64| track.left() + (start / duration).clamp(0.0, 1.0) as f32 * track.width();
    let color = egui::Color32::from_rgb(210, 160, 40);
    let painter = ui.painter();
    for chapter in chapter_list {
        let x = x_of(chapter.start);
        painter.line_segment(
            [egui::pos2(x, slider.rect.top() + 2.0), egui::pos2(x, slider.rect.bottom() - 2.0)],
            egui::Stroke::new(2.0, color),
        );
    }
    if let Some(pointer) = slider.hover_pos()
        && let Some(chapter) = chapter_list.iter().find(|c| (x_of(c.start) - pointer.x).abs() <= 4.0)
    {
        slider.clone().on_hover_text_at_pointer(format!("{} · {}", chapters::format_time(chapter.start), chapter.title));
    }
}

/// Anterior/siguiente, capítulo actual (para saltar), "Añadir capítulo aquí" y "Mover el inicio
/// aquí". El capítulo que se mueve es el último elegido (combo, ⏪/⏩ o ➕), no el de la posición:
/// así se puede saltar a un capítulo, retroceder un poco con la barra y fijar su inicio ahí.
fn chapter_row(ui: &mut egui::Ui, player: &Player, chapter_list: &mut Vec<Chapter>, position: f64) {
    ui.horizontal(|ui| {
        ui.label(t("Capítulo:"));
        let previous = chapters::previous_start(chapter_list, position);
        if ui.add_enabled(previous.is_some(), egui::Button::new("⏪")).on_hover_text(t("Capítulo anterior")).clicked()
            && let Some(start) = previous
        {
            player.seek(start);
            player.chapter_target.set(chapter_list.iter().position(|c| c.start == start));
        }
        let next = chapters::next_start(chapter_list, position);
        if ui.add_enabled(next.is_some(), egui::Button::new("⏩")).on_hover_text(t("Capítulo siguiente")).clicked()
            && let Some(start) = next
        {
            player.seek(start);
            player.chapter_target.set(chapter_list.iter().position(|c| c.start == start));
        }

        let current = chapters::current(chapter_list, position);
        let label = |i: usize, c: &Chapter| format!("{}. {} · {}", i + 1, c.title, chapters::format_time(c.start));
        let text = match current {
            Some(i) => label(i, &chapter_list[i]),
            None if chapter_list.is_empty() => t("Sin capítulos").to_string(),
            None => "—".to_string(),
        };
        ui.add_enabled_ui(!chapter_list.is_empty(), |ui| {
            egui::ComboBox::from_id_salt("player_chapter")
                .selected_text(text)
                .width(ui.available_width().min(260.0) - 40.0)
                .show_ui(ui, |ui| {
                    for (i, chapter) in chapter_list.iter().enumerate() {
                        if ui.selectable_label(current == Some(i), label(i, chapter)).clicked() {
                            player.seek(chapter.start);
                            player.chapter_target.set(Some(i));
                        }
                    }
                });
        });
        if ui.button("➕").on_hover_text(t("Añadir un capítulo en la posición actual")).clicked() {
            let i = chapters::insert_at(chapter_list, (position * 1000.0).round() / 1000.0);
            player.chapter_target.set(Some(i));
        }

        // Capítulo a mover: el último elegido si sigue existiendo; si no, el de la posición.
        let target = player.chapter_target.get().filter(|&i| i < chapter_list.len()).or(current);
        let movable = target.is_some_and(|i| chapters::can_move(chapter_list, i, position));
        let hint = match target {
            Some(i) if movable => tf(
                "Mover el inicio de «{0}» a {1} (ajusta su duración y la del capítulo anterior)",
                &[&chapter_list[i].title, &chapters::format_time(position)],
            ),
            Some(i) => tf(
                "«{0}» solo puede empezar entre el capítulo anterior y el siguiente",
                &[&chapter_list[i].title],
            ),
            None => t("Elige un capítulo para mover su inicio aquí").to_string(),
        };
        let button = ui.add_enabled(movable, egui::Button::new("📍"));
        if button.on_hover_text(&hint).on_disabled_hover_text(&hint).clicked()
            && let Some(i) = target
        {
            chapters::move_start(chapter_list, i, position);
        }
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
