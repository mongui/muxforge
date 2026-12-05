//! Idiomas de pista (códigos ISO 639-2, que es lo que usan ffmpeg y los contenedores).

use std::path::Path;

pub struct Language {
    /// Código ISO 639-2/B que se escribe en el archivo.
    pub code: &'static str,
    pub name: &'static str,
    /// Otras formas de referirse al idioma (ISO 639-1, ISO 639-2/T, nombres en inglés y español),
    /// en minúsculas y sin tildes. Sirven para reconocer códigos y adivinar el idioma por el nombre de archivo.
    aliases: &'static [&'static str],
}

const fn lang(
    code: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
) -> Language {
    Language { code, name, aliases }
}

pub const UNDEFINED: &str = "und";

pub static LANGUAGES: &[Language] = &[
    lang("und", "Indeterminado", &[]),
    lang("spa", "Español", &["es", "esp", "spanish", "espanol", "castellano", "cas"]),
    lang("eng", "Inglés", &["en", "english", "ingles"]),
    lang("cat", "Catalán", &["ca", "catalan", "catala"]),
    lang("glg", "Gallego", &["gl", "galician", "gallego", "galego"]),
    lang("baq", "Euskera", &["eu", "eus", "basque", "euskera", "euskara"]),
    lang("fre", "Francés", &["fr", "fra", "french", "frances"]),
    lang("ger", "Alemán", &["de", "deu", "german", "aleman"]),
    lang("ita", "Italiano", &["it", "italian", "italiano"]),
    lang("por", "Portugués", &["pt", "portuguese", "portugues"]),
    lang("jpn", "Japonés", &["ja", "japanese", "japones"]),
    lang("kor", "Coreano", &["ko", "korean", "coreano"]),
    lang("chi", "Chino", &["zh", "zho", "chinese", "chino"]),
    lang("rus", "Ruso", &["ru", "russian", "ruso"]),
    lang("ara", "Árabe", &["ar", "arabic", "arabe"]),
    lang("hin", "Hindi", &["hi", "hindi"]),
    lang("dut", "Neerlandés", &["nl", "nld", "dutch", "neerlandes", "holandes"]),
    lang("pol", "Polaco", &["pl", "polish", "polaco"]),
    lang("swe", "Sueco", &["sv", "swedish", "sueco"]),
    lang("nor", "Noruego", &["no", "nb", "nob", "norwegian", "noruego"]),
    lang("dan", "Danés", &["da", "danish", "danes"]),
    lang("fin", "Finés", &["fi", "finnish", "fines", "finlandes"]),
    lang("ice", "Islandés", &["isl", "icelandic", "islandes"]),
    lang("tur", "Turco", &["tr", "turkish", "turco"]),
    lang("gre", "Griego", &["el", "ell", "greek", "griego"]),
    lang("heb", "Hebreo", &["he", "hebrew", "hebreo"]),
    lang("cze", "Checo", &["cs", "ces", "czech", "checo"]),
    lang("hun", "Húngaro", &["hu", "hungarian", "hungaro"]),
    lang("rum", "Rumano", &["ro", "ron", "romanian", "rumano"]),
    lang("ukr", "Ucraniano", &["uk", "ukrainian", "ucraniano"]),
    lang("tha", "Tailandés", &["th", "thai", "tailandes"]),
    lang("vie", "Vietnamita", &["vi", "vietnamese", "vietnamita"]),
    lang("ind", "Indonesio", &["id", "indonesian", "indonesio"]),
];

/// Busca un idioma por código o alias (sin distinguir mayúsculas).
pub fn find(code: &str) -> Option<&'static Language> {
    let code = code.trim().to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|lang| lang.code == code || lang.aliases.contains(&code.as_str()))
}

/// Texto para mostrar: "spa — Español", o el código tal cual si no se conoce.
pub fn display(code: &str) -> String {
    match find(code) {
        Some(lang) => format!("{} — {}", code, crate::i18n::t(lang.name)),
        None if code.is_empty() => UNDEFINED.to_string(),
        None => code.to_string(),
    }
}

/// Lo que se deduce del nombre de un archivo externo (p. ej. `Pelicula.es.forced.srt`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileNameHints {
    pub language: Option<&'static str>,
    pub forced: bool,
}

/// Examina solo los últimos segmentos separados por puntos del nombre, para no confundir
/// palabras del título (p. ej. "It") con códigos de idioma.
pub fn hints_from_path(path: &Path) -> FileNameHints {
    let mut hints = FileNameHints::default();
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return hints;
    };
    let segments: Vec<&str> = stem.split('.').collect();
    let tail = &segments[segments.len().saturating_sub(3).max(1).min(segments.len())..];
    for token in tail
        .iter()
        .rev()
        .flat_map(|segment| segment.split(['_', '-', ' ', '[', ']', '(', ')']))
    {
        let token = token.to_lowercase();
        if matches!(token.as_str(), "forced" | "forzados" | "forzado" | "forzosos") {
            hints.forced = true;
        } else if hints.language.is_none()
            && token != UNDEFINED
            && let Some(lang) = find(&token)
        {
            hints.language = Some(lang.code);
        }
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_alias() {
        assert_eq!(find("ES").map(|l| l.code), Some("spa"));
        assert_eq!(find("fra").map(|l| l.code), Some("fre"));
        assert!(find("xx").is_none());
    }

    #[test]
    fn hints_from_file_name() {
        let hints = hints_from_path(Path::new("C:/videos/Pelicula.2020.es.forced.srt"));
        assert_eq!(hints, FileNameHints { language: Some("spa"), forced: true });

        let hints = hints_from_path(Path::new("Serie - 1x01.eng.srt"));
        assert_eq!(hints.language, Some("eng"));

        // Una sola parte en el nombre: no se adivina nada ("It" no es italiano aquí).
        assert_eq!(hints_from_path(Path::new("It.srt")), FileNameHints::default());
    }
}
