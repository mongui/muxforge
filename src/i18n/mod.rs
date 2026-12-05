//! Idiomas de la interfaz. El texto en español es la clave: `t("Quitar")` devuelve su
//! traducción al idioma actual (o el propio español si falta). Con argumentos, `tf` sustituye
//! `{0}`, `{1}`… en la traducción, que puede reordenarlos.
//!
//! Las traducciones están en `texts.rs`; un test comprueba que todo `t("…")`/`tf("…")` del
//! código tiene su fila y que cada fila conserva los mismos `{n}`.

mod texts;

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
    De,
    Fr,
    It,
    Zh,
    Ja,
}

impl Lang {
    /// Orden de las columnas de `texts::TEXTS`.
    pub const ALL: [Lang; 7] = [Lang::Es, Lang::En, Lang::De, Lang::Fr, Lang::It, Lang::Zh, Lang::Ja];

    /// Código ISO 639-1 (el que se guarda en la configuración).
    pub fn code(self) -> &'static str {
        ["es", "en", "de", "fr", "it", "zh", "ja"][self as usize]
    }

    /// Nombre del idioma en su propio idioma, para el selector.
    pub fn native_name(self) -> &'static str {
        ["Español", "English", "Deutsch", "Français", "Italiano", "中文", "日本語"][self as usize]
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        let code = code.trim().to_ascii_lowercase();
        let primary = code.split(['-', '_']).next().unwrap_or("");
        Lang::ALL.into_iter().find(|l| l.code() == primary)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::Es as u8);

pub fn current() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize]
}

pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

static INDEX: LazyLock<HashMap<&'static str, &'static [&'static str; 7]>> =
    LazyLock::new(|| texts::TEXTS.iter().map(|row| (row[0], row)).collect());

/// Traducción de `es` al idioma actual.
pub fn t(es: &'static str) -> &'static str {
    translate(current(), es)
}

fn translate(lang: Lang, es: &'static str) -> &'static str {
    if lang == Lang::Es {
        return es;
    }
    match INDEX.get(es) {
        Some(row) if !row[lang as usize].is_empty() => row[lang as usize],
        _ => es,
    }
}

/// Todas las traducciones de `es` (para buscar al teclear en cualquier idioma).
pub fn all_translations(es: &'static str) -> Vec<&'static str> {
    INDEX.get(es).map_or_else(|| vec![es], |row| row.to_vec())
}

/// Traducción con argumentos `{0}`, `{1}`…
pub fn tf(es: &'static str, args: &[&dyn Display]) -> String {
    format_in(current(), es, args)
}

fn format_in(lang: Lang, es: &'static str, args: &[&dyn Display]) -> String {
    let mut text = translate(lang, es).to_string();
    for (i, arg) in args.iter().enumerate() {
        text = text.replace(&format!("{{{i}}}"), &arg.to_string());
    }
    text
}

/// Idioma del sistema (Windows), si es uno de los disponibles.
pub fn system_lang() -> Option<Lang> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultLocaleName(buffer: *mut u16, len: i32) -> i32;
        }
        let mut buffer = [0u16; 85];
        // SAFETY: el búfer tiene la longitud indicada.
        let len = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
        if len > 1 {
            return Lang::from_code(&String::from_utf16_lossy(&buffer[..len as usize - 1]));
        }
        None
    }
    #[cfg(not(windows))]
    {
        std::env::var("LANG").ok().and_then(|l| Lang::from_code(&l))
    }
}

/// Añade fuentes del sistema con ideogramas (las de egui no los traen). Con japonés va primero
/// una fuente japonesa, para que los kanji tengan la forma japonesa.
pub fn install_fonts(ctx: &egui::Context, lang: Lang) {
    fn load(name: &str) -> Option<&'static [u8]> {
        let dir = std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from);
        std::fs::read(dir.join("Fonts").join(name)).ok().map(|bytes| &*Box::leak(bytes.into_boxed_slice()))
    }
    static CHINESE: LazyLock<Option<&'static [u8]>> = LazyLock::new(|| load("msyh.ttc").or_else(|| load("simsun.ttc")));
    static JAPANESE: LazyLock<Option<&'static [u8]>> =
        LazyLock::new(|| load("YuGothM.ttc").or_else(|| load("meiryo.ttc")).or_else(|| load("msgothic.ttc")));

    let mut fonts = egui::FontDefinitions::default();
    let mut extra = Vec::new();
    if lang == Lang::Ja
        && let Some(bytes) = *JAPANESE
    {
        extra.push(("cjk_ja", bytes));
    }
    if let Some(bytes) = *CHINESE {
        extra.push(("cjk_zh", bytes));
    }
    for (name, bytes) in extra {
        fonts.font_data.insert(name.to_owned(), egui::FontData::from_static(bytes).into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Literales de `t("…")` y `tf("…"` en el código fuente.
    fn keys_in_source() -> Vec<(String, String)> {
        let mut keys = Vec::new();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut dirs = vec![root];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("texts.rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    for marker in ["t(\"", "tf(\""] {
                        for (pos, _) in source.match_indices(marker) {
                            // Que sea la función y no el final de otro nombre (`print(`, `set(`).
                            let before = source[..pos].chars().last().unwrap_or(' ');
                            if before.is_alphanumeric() || before == '_' {
                                continue;
                            }
                            // Ni en comentarios.
                            let line_start = source[..pos].rfind('\n').map_or(0, |i| i + 1);
                            if source[line_start..pos].trim_start().starts_with("//") {
                                continue;
                            }
                            let rest = &source[pos + marker.len()..];
                            let mut literal = String::new();
                            let mut chars = rest.chars();
                            while let Some(c) = chars.next() {
                                match c {
                                    '"' => break,
                                    '\\' => match chars.next() {
                                        Some('n') => literal.push('\n'),
                                        Some(other) => literal.push(other),
                                        None => {}
                                    },
                                    _ => literal.push(c),
                                }
                            }
                            keys.push((literal, path.display().to_string()));
                        }
                    }
                }
            }
        }
        keys
    }

    fn placeholders(text: &str) -> Vec<String> {
        let mut found: Vec<String> = (0..9).map(|i| format!("{{{i}}}")).filter(|p| text.contains(p.as_str())).collect();
        found.sort();
        found
    }

    #[test]
    fn every_key_is_translated() {
        let missing: Vec<String> = keys_in_source()
            .into_iter()
            .filter(|(key, _)| !INDEX.contains_key(key.as_str()))
            .map(|(key, file)| format!("{file}: {key:?}"))
            .collect();
        assert!(missing.is_empty(), "Sin traducción:\n{}", missing.join("\n"));
    }

    #[test]
    fn rows_are_complete_and_keep_placeholders() {
        for row in texts::TEXTS {
            let expected = placeholders(row[0]);
            for (i, text) in row.iter().enumerate() {
                assert!(!text.is_empty(), "Fila {:?} vacía en la columna {i}", row[0]);
                assert_eq!(placeholders(text), expected, "Fila {:?}, columna {i}: {text:?}", row[0]);
            }
        }
        let mut seen = std::collections::HashSet::new();
        for row in texts::TEXTS {
            assert!(seen.insert(row[0]), "Fila repetida: {:?}", row[0]);
        }
    }

    #[test]
    fn translates_with_arguments() {
        // Sin tocar el idioma global: los tests corren en paralelo.
        assert_eq!(translate(Lang::En, "➖ Quitar"), "➖ Remove");
        assert_eq!(format_in(Lang::En, "{0} pistas añadidas", &[&3]), "3 tracks added");
        assert_eq!(translate(Lang::En, "texto sin traducir"), "texto sin traducir");
        assert_eq!(Lang::from_code("de-DE"), Some(Lang::De));
    }
}
