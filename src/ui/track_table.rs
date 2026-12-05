//! Tabla de pistas de salida.

use std::collections::HashSet;
use std::sync::LazyLock;

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use crate::formats::CodecSupport;
use crate::language;
use crate::media::TrackKind;
use crate::project::{Origin, Project};
use crate::i18n::{t, tf};

use super::type_ahead;

/// Textos por los que se busca cada idioma al teclear en su combo: código y nombre.
static LANGUAGE_KEYS: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| {
    // Código y nombre en todos los idiomas de la interfaz.
    language::LANGUAGES
        .iter()
        .map(|l| {
            let mut keys = vec![l.code.to_string()];
            keys.extend(crate::i18n::all_translations(l.name).iter().map(|name| type_ahead::fold(name)));
            keys
        })
        .collect()
});

const HEADERS: [(&str, &str); 12] = [
    ("", "Incluir la pista en el archivo nuevo"),
    ("#", "Posición en el archivo nuevo"),
    ("Tipo", ""),
    ("Códec", ""),
    ("Idioma", ""),
    ("Título", "Nombre de la pista"),
    ("Pred.", "Pista predeterminada (una por tipo)"),
    ("Forz.", "Subtítulos forzados"),
    ("Retraso", "Desplazamiento de la pista en milisegundos (negativo = adelantar)"),
    ("Salida", "Qué se hará con la pista en el formato de destino"),
    ("Detalles", ""),
    ("Origen", "Archivo del que procede la pista"),
];

/// Pistas seleccionadas. Clic: solo esa; Ctrl+clic: añadir/quitar; Mayús+clic o Mayús+flecha:
/// rango desde el ancla. `cursor` es la última pista tocada, la que mueven las flechas.
#[derive(Default)]
pub struct Selection {
    pub ids: HashSet<u64>,
    anchor: Option<u64>,
    cursor: Option<u64>,
    /// Fila a la que hay que desplazar la tabla en el próximo frame (tras usar el teclado).
    scroll_to: Option<usize>,
}

impl Selection {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Selecciona solo esta pista (o nada).
    pub fn set_single(&mut self, id: Option<u64>) {
        self.ids = id.into_iter().collect();
        self.anchor = id;
        self.cursor = id;
    }

    /// Ids seleccionados en el orden de la tabla.
    pub fn ordered(&self, project: &Project) -> Vec<u64> {
        project.tracks.iter().map(|t| t.id).filter(|id| self.ids.contains(id)).collect()
    }

    /// Hace visible la pista del cursor (p. ej. después de moverla).
    pub fn reveal(&mut self, project: &Project) {
        self.scroll_to = self.cursor.and_then(|id| project.position(id));
    }

    fn click(&mut self, project: &Project, id: u64, modifiers: egui::Modifiers) {
        if modifiers.shift {
            self.select_range(project, id);
        } else if modifiers.command {
            if !self.ids.remove(&id) {
                self.ids.insert(id);
            }
            self.anchor = Some(id);
            self.cursor = Some(id);
        } else {
            self.set_single(Some(id));
        }
    }

    fn select_range(&mut self, project: &Project, id: u64) {
        let anchor = self.anchor.and_then(|a| project.position(a));
        match (anchor, project.position(id)) {
            (Some(a), Some(b)) => {
                self.ids = project.tracks[a.min(b)..=a.max(b)].iter().map(|t| t.id).collect();
                self.cursor = Some(id);
            }
            _ => self.set_single(Some(id)),
        }
    }

    /// Flecha arriba (`-1`) o abajo (`1`); con `extend` amplía el rango desde el ancla.
    pub fn step(&mut self, project: &Project, delta: isize, extend: bool) {
        let len = project.tracks.len();
        if len == 0 {
            return;
        }
        let target = match self.cursor.and_then(|id| project.position(id)) {
            Some(i) => i.saturating_add_signed(delta).min(len - 1),
            None if delta < 0 => len - 1,
            None => 0,
        };
        let id = project.tracks[target].id;
        if extend { self.select_range(project, id) } else { self.set_single(Some(id)) }
        self.scroll_to = Some(target);
    }

    pub fn select_all(&mut self, project: &Project) {
        self.ids = project.tracks.iter().map(|t| t.id).collect();
    }

    /// Descarta las pistas que ya no existen.
    fn retain(&mut self, project: &Project) {
        let exists = |id: &u64| project.position(*id).is_some();
        self.ids.retain(exists);
        self.anchor = self.anchor.filter(exists);
        self.cursor = self.cursor.filter(exists);
    }
}

pub fn show(ui: &mut egui::Ui, project: &mut Project, selection: &mut Selection) {
    selection.retain(project);
    let format = project.output_format();
    let row_height = ui.spacing().interact_size.y + 6.0;

    // Número de cada pista en la salida (solo las incluidas).
    let mut next = 0;
    let numbers: Vec<Option<usize>> = project
        .tracks
        .iter()
        .map(|t| {
            t.enabled.then(|| {
                next += 1;
                next
            })
        })
        .collect();

    let mut clicked = None;
    let mut default_change = None;

    // Las etiquetas seleccionables capturan el clic y la fila no llegaría a seleccionarse.
    ui.style_mut().interaction.selectable_labels = false;

    let mut table = TableBuilder::new(ui);
    if let Some(row) = selection.scroll_to.take() {
        table = table.scroll_to_row(row, None);
    }
    table
        .striped(true)
        .resizable(true)
        .sense(egui::Sense::click())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::exact(22.0))
        .column(Column::exact(26.0))
        .column(Column::initial(80.0).at_least(60.0))
        .column(Column::initial(80.0).at_least(55.0))
        .column(Column::initial(150.0).at_least(110.0))
        .column(Column::initial(170.0).at_least(80.0))
        .column(Column::exact(38.0))
        .column(Column::exact(38.0))
        .column(Column::initial(80.0).at_least(70.0))
        .column(Column::initial(120.0).at_least(80.0))
        .column(Column::initial(210.0).at_least(80.0).clip(true))
        .column(Column::remainder().at_least(120.0).clip(true))
        .header(22.0, |mut header| {
            for (title, tooltip) in HEADERS {
                header.col(|ui| {
                    let response = ui.strong(t(title));
                    if !tooltip.is_empty() {
                        response.on_hover_text(t(tooltip));
                    }
                });
            }
        })
        .body(|body| {
            body.rows(row_height, project.tracks.len(), |mut row| {
                let index = row.index();
                let track = &mut project.tracks[index];
                let support = format.map(|f| f.stream_support(&track.stream));
                let supported = support.is_none_or(CodecSupport::is_supported);
                let weak = !track.enabled;
                let text = |s: &str| if weak { RichText::new(s).weak() } else { RichText::new(s) };

                row.set_selected(selection.ids.contains(&track.id));

                row.col(|ui| {
                    let response =
                        ui.add_enabled(supported, egui::Checkbox::without_text(&mut track.enabled));
                    if let Some(CodecSupport::Unsupported(reason)) = support {
                        response.on_disabled_hover_text(t(reason));
                    }
                });
                row.col(|ui| {
                    if let Some(n) = numbers[index] {
                        ui.label(n.to_string());
                    }
                });
                row.col(|ui| {
                    ui.label(text(track.stream.kind_label()));
                });
                row.col(|ui| {
                    ui.label(text(&track.stream.codec)).on_hover_text(&track.stream.codec_long);
                });
                row.col(|ui| {
                    let id = egui::Id::new(("language", track.id));
                    let current = language::LANGUAGES.iter().position(|l| l.code == track.language);
                    let response = egui::ComboBox::from_id_salt(id)
                        .selected_text(text(&language::display(&track.language)))
                        .width(ui.available_width())
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            let jump = type_ahead::pick(ui, id, &LANGUAGE_KEYS, current);
                            for (i, lang) in language::LANGUAGES.iter().enumerate() {
                                if jump == Some(i) {
                                    track.language = lang.code.to_string();
                                }
                                let item = ui.selectable_value(
                                    &mut track.language,
                                    lang.code.to_string(),
                                    format!("{} — {}", lang.code, t(lang.name)),
                                );
                                if jump == Some(i) {
                                    item.scroll_to_me(Some(egui::Align::Center));
                                }
                            }
                        });
                    // Cerrado y con el foco: teclear también cambia el idioma.
                    if response.inner.is_none()
                        && response.response.has_focus()
                        && let Some(i) = type_ahead::pick(ui, id, &LANGUAGE_KEYS, current)
                    {
                        track.language = language::LANGUAGES[i].code.to_string();
                    }
                });
                row.col(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut track.title)
                            .desired_width(f32::INFINITY)
                            .hint_text(t("Sin título")),
                    );
                });
                row.col(|ui| {
                    let mut default = track.default;
                    if ui.add(egui::Checkbox::without_text(&mut default)).changed() {
                        default_change = Some((track.id, default));
                    }
                });
                row.col(|ui| {
                    if track.kind() == TrackKind::Subtitle {
                        ui.add(egui::Checkbox::without_text(&mut track.forced));
                    }
                });
                row.col(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut track.delay_ms)
                            .speed(10.0)
                            .range(-3_600_000..=3_600_000)
                            .suffix(" ms"),
                    );
                });
                row.col(|ui| match (support, track.enabled) {
                    (None, _) => {
                        ui.label(RichText::new("—").weak());
                    }
                    (Some(CodecSupport::Unsupported(reason)), _) => {
                        ui.label(RichText::new(t("⚠ No compatible")).color(Color32::from_rgb(220, 90, 70)))
                            .on_hover_text(t(reason));
                    }
                    (Some(_), false) => {
                        ui.label(RichText::new(t("Omitida")).weak());
                    }
                    (Some(CodecSupport::Copy), true) => {
                        ui.label(t("Copiar"));
                    }
                    (Some(CodecSupport::Convert(codec)), true) => {
                        ui.label(RichText::new(tf("Convertir a {0}", &[&codec])).color(Color32::from_rgb(210, 160, 40)))
                            .on_hover_text(t("El formato de destino no admite el códec original; se convierte sin pérdida de contenido (los estilos ASS se pierden)."));
                    }
                });
                row.col(|ui| {
                    ui.add(egui::Label::new(text(&track.stream.details)).truncate());
                });
                row.col(|ui| {
                    let origin = match track.origin {
                        Origin::Main => t("Principal").to_string(),
                        Origin::External => track.path.display().to_string(),
                    };
                    ui.add(egui::Label::new(text(&origin)).truncate())
                        .on_hover_text(track.path.display().to_string());
                });

                if row.response().clicked() {
                    clicked = Some(track.id);
                }
            });
        });

    if let Some(id) = clicked {
        let modifiers = ui.input(|i| i.modifiers);
        selection.click(project, id, modifiers);
    }
    if let Some((id, value)) = default_change {
        project.set_default(id, value);
    }
}
