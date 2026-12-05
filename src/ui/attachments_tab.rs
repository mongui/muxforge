//! Pestaña de adjuntos: fuentes, carátulas y otros archivos que se incrustan en el contenedor.

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use crate::formats::AttachmentMode;
use crate::media::format_size;
use crate::project::Project;
use crate::i18n::{t, tf};

#[derive(Default)]
pub struct AttachmentsTab {
    selected: Option<u64>,
}

impl AttachmentsTab {
    /// Devuelve `true` si se ha pulsado "Añadir…" (el diálogo lo abre la ventana principal).
    pub fn show(&mut self, ui: &mut egui::Ui, project: &mut Project) -> bool {
        let mut add = false;
        ui.horizontal(|ui| {
            add = ui
                .button(t("➕ Añadir…"))
                .on_hover_text(t("Fuentes (.ttf, .otf), imágenes de carátula (.jpg, .png)… También puedes soltarlos en la ventana"))
                .clicked();
            ui.add_enabled_ui(self.selected.is_some(), |ui| {
                if ui.button(t("➖ Quitar")).clicked() {
                    project.attachments.retain(|a| Some(a.id) != self.selected);
                    self.selected = None;
                }
            });
        });

        let (text, warn) = match project.output_format().map(|f| (f.name(), f.attachment_mode())) {
            Some((_, AttachmentMode::Files)) => {
                (t("Se incrustan como adjuntos (p. ej. fuentes para subtítulos ASS).").to_string(), false)
            }
            Some((name, AttachmentMode::CoverArt)) => {
                (tf("{0} solo admite una carátula: se usará la primera imagen JPEG/PNG.", &[&name]), false)
            }
            Some((name, AttachmentMode::None)) => (tf("{0} no admite adjuntos; no se incluirán.", &[&name]), true),
            None => (String::new(), false),
        };
        let text = RichText::new(text);
        ui.label(if warn { text.color(Color32::from_rgb(210, 160, 40)) } else { text.weak() });
        ui.separator();

        if project.attachments.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(t("Sin adjuntos. Suelta aquí fuentes o una imagen de carátula.")).size(18.0).weak());
            });
            return add;
        }

        ui.style_mut().interaction.selectable_labels = false;
        let row_height = ui.spacing().interact_size.y + 6.0;
        let mut clicked = None;
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(220.0).at_least(120.0))
            .column(Column::initial(160.0).at_least(100.0))
            .column(Column::initial(80.0).at_least(60.0))
            .column(Column::remainder().at_least(150.0).clip(true))
            .header(22.0, |mut header| {
                for (title, tooltip) in [
                    ("Nombre", "Nombre del archivo dentro del contenedor"),
                    ("Tipo MIME", "Tipo de contenido (font/ttf, image/jpeg…)"),
                    ("Tamaño", ""),
                    ("Archivo", ""),
                ] {
                    header.col(|ui| {
                        let response = ui.strong(t(title));
                        if !tooltip.is_empty() {
                            response.on_hover_text(t(tooltip));
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, project.attachments.len(), |mut row| {
                    let attachment = &mut project.attachments[row.index()];
                    row.set_selected(self.selected == Some(attachment.id));
                    row.col(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut attachment.name).desired_width(f32::INFINITY));
                    });
                    row.col(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut attachment.mime).desired_width(f32::INFINITY));
                    });
                    row.col(|ui| {
                        ui.label(attachment.size.map_or("—".to_string(), format_size));
                    });
                    row.col(|ui| {
                        let path = attachment.path.display().to_string();
                        ui.add(egui::Label::new(RichText::new(&path).weak()).truncate()).on_hover_text(path);
                    });
                    if row.response().clicked() {
                        clicked = Some(attachment.id);
                    }
                });
            });
        if clicked.is_some() {
            self.selected = clicked;
        }
        add
    }
}
