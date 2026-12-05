//! Pestaña de capítulos: tabla editable y herramientas.

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use crate::chapters::{self, Chapter};
use crate::project::Project;
use crate::i18n::{t, tf};

/// Acciones que necesitan diálogos o hilos y las resuelve la ventana principal.
pub enum ChapterAction {
    Import,
    Export,
}

pub struct ChaptersTab {
    selected: Option<usize>,
    /// Intervalo para t("Generar"), en minutos.
    interval_minutes: f64,
}

impl Default for ChaptersTab {
    fn default() -> Self {
        Self { selected: None, interval_minutes: 5.0 }
    }
}

impl ChaptersTab {
    pub fn reset_selection(&mut self) {
        self.selected = None;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project) -> Option<ChapterAction> {
        let mut action = None;
        let duration = project.output_duration();
        self.selected = self.selected.filter(|&i| i < project.chapters.len());

        ui.horizontal(|ui| {
            if ui.button(t("➕ Añadir")).clicked() {
                self.add(project, duration);
            }
            ui.add_enabled_ui(self.selected.is_some(), |ui| {
                if ui.button(t("➖ Quitar")).clicked()
                    && let Some(i) = self.selected
                {
                    project.chapters.remove(i);
                    self.selected = i.checked_sub(1).or((!project.chapters.is_empty()).then_some(0));
                }
            });
            if ui.button(t("⇅ Ordenar")).on_hover_text(t("Ordena por tiempo de inicio")).clicked() {
                chapters::normalize(&mut project.chapters);
                self.selected = None;
            }
            if ui.button(t("🔢 Renumerar")).on_hover_text(t("Títulos \"Capítulo 1\", \"Capítulo 2\"…")).clicked() {
                chapters::renumber(&mut project.chapters);
            }
            ui.separator();
            ui.label(t("Cada"));
            ui.add(egui::DragValue::new(&mut self.interval_minutes).range(0.5..=120.0).speed(0.5).suffix(" min"));
            let can_generate = duration.is_some();
            if ui
                .add_enabled(can_generate, egui::Button::new(t("Generar")))
                .on_hover_text(t("Sustituye los capítulos por uno cada N minutos"))
                .on_disabled_hover_text(t("Hace falta un archivo con duración conocida"))
                .clicked()
                && let Some(duration) = duration
            {
                project.chapters = chapters::generate(self.interval_minutes * 60.0, duration);
                self.selected = None;
            }
            ui.separator();
            if ui.button(t("📥 Importar…")).on_hover_text(t("Desde un vídeo, un archivo OGM (.txt) o FFMETADATA")).clicked() {
                action = Some(ChapterAction::Import);
            }
            ui.add_enabled_ui(!project.chapters.is_empty(), |ui| {
                if ui.button(t("💾 Exportar…")).on_hover_text(t("A OGM (.txt) o FFMETADATA")).clicked() {
                    action = Some(ChapterAction::Export);
                }
                if ui.button(t("🗑 Borrar todos")).clicked() {
                    project.chapters.clear();
                    self.selected = None;
                }
            });
        });

        ui.horizontal(|ui| {
            ui.checkbox(&mut project.include_chapters, t("Incluir capítulos en el archivo nuevo"));
            if let Some(format) = project.output_format()
                && !format.supports_chapters()
                && !project.chapters.is_empty()
            {
                ui.label(
                    RichText::new(tf("⚠ {0} no admite capítulos; no se incluirán.", &[&format.name()]))
                        .color(Color32::from_rgb(210, 160, 40)),
                );
            }
        });
        ui.separator();

        if project.chapters.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(t("Sin capítulos. Añádelos, impórtalos o genéralos.")).size(18.0).weak());
            });
        } else {
            self.table(ui, project, duration);
        }
        action
    }

    fn add(&mut self, project: &mut Project, duration: Option<f64>) {
        let base = self.selected.or(project.chapters.len().checked_sub(1)).map(|i| project.chapters[i].start);
        let mut start = base.map_or(0.0, |s| s + 60.0);
        if let Some(duration) = duration {
            start = start.min(duration.max(0.0));
        }
        let title = tf("Capítulo {0}", &[&(project.chapters.len() + 1)]);
        project.chapters.push(Chapter { start, title });
        chapters::normalize(&mut project.chapters);
        self.selected = project.chapters.iter().position(|c| (c.start - start).abs() < 0.0005);
    }

    fn table(&mut self, ui: &mut egui::Ui, project: &mut Project, duration: Option<f64>) {
        ui.style_mut().interaction.selectable_labels = false;
        let row_height = ui.spacing().interact_size.y + 6.0;
        let max_start = duration.unwrap_or(f64::MAX);
        let mut clicked = None;
        let starts: Vec<f64> = project.chapters.iter().map(|c| c.start).collect();

        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(30.0))
            .column(Column::initial(130.0).at_least(110.0))
            .column(Column::initial(110.0).at_least(80.0))
            .column(Column::remainder().at_least(150.0))
            .header(22.0, |mut header| {
                for title in ["#", t("Inicio"), t("Duración"), t("Título")] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, project.chapters.len(), |mut row| {
                    let i = row.index();
                    row.set_selected(self.selected == Some(i));
                    let chapter = &mut project.chapters[i];
                    let unsorted = i > 0 && starts[i] < starts[i - 1];
                    row.col(|ui| {
                        ui.label((i + 1).to_string());
                    });
                    row.col(|ui| {
                        let response = ui.add(
                            egui::DragValue::new(&mut chapter.start)
                                .range(0.0..=max_start)
                                .speed(0.1)
                                .custom_formatter(|v, _| chapters::format_time(v))
                                .custom_parser(chapters::parse_time),
                        );
                        if unsorted {
                            response.on_hover_text(t("Empieza antes que el anterior: se ordenará al generar"));
                        }
                    });
                    row.col(|ui| {
                        let end = starts.get(i + 1).copied().or(duration);
                        let text = match end {
                            Some(end) if end >= starts[i] => crate::media::format_duration(end - starts[i]),
                            _ => "—".to_string(),
                        };
                        let color = if unsorted { Color32::from_rgb(220, 90, 70) } else { ui.visuals().weak_text_color() };
                        ui.label(RichText::new(text).color(color));
                    });
                    row.col(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut chapter.title)
                                .desired_width(f32::INFINITY)
                                .hint_text(t("Sin título")),
                        );
                    });
                    if row.response().clicked() {
                        clicked = Some(i);
                    }
                });
            });

        if clicked.is_some() {
            self.selected = clicked;
        }
    }
}
