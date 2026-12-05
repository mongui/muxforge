//! Metadatos generales del archivo (título, fecha, serie/temporada/episodio...).

use std::collections::{BTreeMap, HashMap};

pub struct Field {
    /// Clave de ffmpeg (`-metadata clave=valor`).
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// Etiqueta de iTunes: solo la guardan MP4 y M4A.
    pub itunes: bool,
}

const fn field(key: &'static str, label: &'static str, hint: &'static str, itunes: bool) -> Field {
    Field { key, label, hint, itunes }
}

pub static FIELDS: &[Field] = &[
    field("title", "Título", "Título general del archivo", false),
    field("artist", "Artista / Autor", "", false),
    field("date", "Fecha / Año", "2024 o 2024-05-31", false),
    field("genre", "Género", "", false),
    field("comment", "Comentario", "", false),
    field("description", "Descripción", "", false),
    field("copyright", "Copyright", "", false),
    field("show", "Serie", "Nombre de la serie", true),
    field("season_number", "Temporada", "1", true),
    field("episode_sort", "Episodio", "1", true),
    field("episode_id", "Id. de episodio", "S01E01", true),
    field("network", "Cadena", "", true),
];

/// Valores editables, indexados por la clave de [`FIELDS`].
pub type Metadata = BTreeMap<&'static str, String>;

/// Toma los valores conocidos de las etiquetas del archivo (claves ya en minúsculas).
pub fn from_tags(tags: &HashMap<String, String>) -> Metadata {
    FIELDS
        .iter()
        .map(|f| (f.key, tags.get(f.key).cloned().unwrap_or_default()))
        .collect()
}

pub fn get<'a>(metadata: &'a Metadata, key: &str) -> &'a str {
    metadata.get(key).map_or("", |v| v.trim())
}
