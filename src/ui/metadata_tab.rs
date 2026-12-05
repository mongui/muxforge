//! Pestaña de metadatos generales del archivo.

use eframe::egui::{self, RichText};

use crate::metadata::FIELDS;
use crate::project::Project;
use crate::i18n::{t, tf};

pub fn show(ui: &mut egui::Ui, project: &mut Project) {
    let itunes = project.output_format().is_some_and(|f| f.itunes_tags());
    if let Some(format) = project.output_format()
        && !format.supports_global_metadata()
    {
        ui.label(
            RichText::new(tf("⚠ {0} no guarda metadatos generales; no se escribirán.", &[&format.name()]))
                .color(egui::Color32::from_rgb(210, 160, 40)),
        );
    }

    ui.checkbox(&mut project.keep_metadata, t("Conservar el resto de metadatos del archivo principal"))
        .on_hover_text(t("Copia también las etiquetas que no aparecen aquí (codificador, fechas de creación…)"));
    ui.add_space(6.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("metadata_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            let mut itunes_header = false;
            for field in FIELDS {
                if field.itunes && !itunes_header {
                    itunes_header = true;
                    ui.label("");
                    let note = if itunes {
                        t("Serie de TV (etiquetas de iTunes / Apple TV)")
                    } else {
                        t("Serie de TV: solo se guardan en MP4 y M4A")
                    };
                    ui.label(RichText::new(note).strong());
                    ui.end_row();
                }
                ui.label(t(field.label));
                let value = project.metadata.entry(field.key).or_default();
                ui.add_enabled(
                    !field.itunes || itunes,
                    egui::TextEdit::singleline(value).desired_width(420.0).hint_text(t(field.hint)),
                );
                ui.end_row();
            }
        });
    });
}
