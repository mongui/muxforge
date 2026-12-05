//! Capítulos: formato de tiempos, lectura/escritura de archivos de capítulos y generación.
//!
//! Formatos de archivo admitidos:
//! - OGM (texto simple, el de MKVToolNix y muchos rippers):
//!   `CHAPTER01=00:00:00.000` / `CHAPTER01NAME=Título`
//! - FFMETADATA (el de ffmpeg): se lee con ffprobe y se escribe aquí para inyectar los capítulos.

use std::fmt::Write as _;

use crate::i18n::tf;

#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// Inicio en segundos. El final es el inicio del siguiente (o el final del archivo).
    pub start: f64,
    pub title: String,
}

/// 3725.5 → "01:02:05.500"
pub fn format_time(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, ms) = (millis / 3_600_000, millis / 60_000 % 60, millis / 1000 % 60, millis % 1000);
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// Acepta "1:02:05.5", "62:05", "3725", "00:00:01,250"...
pub fn parse_time(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        return None;
    }
    let mut seconds = 0.0;
    for part in text.split(':') {
        let value: f64 = part.trim().parse().ok()?;
        if value < 0.0 {
            return None;
        }
        seconds = seconds * 60.0 + value;
    }
    Some(seconds)
}

/// Ordena por inicio y quita duplicados exactos de tiempo.
pub fn normalize(chapters: &mut Vec<Chapter>) {
    chapters.sort_by(|a, b| a.start.total_cmp(&b.start));
    chapters.dedup_by(|b, a| (a.start - b.start).abs() < 0.0005);
}

/// Un capítulo cada `interval` segundos hasta `duration`.
pub fn generate(interval: f64, duration: f64) -> Vec<Chapter> {
    if interval <= 0.0 {
        return Vec::new();
    }
    let count = (duration / interval).ceil().max(1.0) as usize;
    (0..count)
        .map(|i| Chapter { start: i as f64 * interval, title: tf("Capítulo {0}", &[&(i + 1)]) })
        .collect()
}

pub fn renumber(chapters: &mut [Chapter]) {
    for (i, chapter) in chapters.iter_mut().enumerate() {
        chapter.title = tf("Capítulo {0}", &[&(i + 1)]);
    }
}

pub fn is_ogm(text: &str) -> bool {
    text.lines().any(|line| line.trim_start().to_ascii_uppercase().starts_with("CHAPTER"))
        && !text.trim_start().starts_with(";FFMETADATA")
}

pub fn parse_ogm(text: &str) -> Vec<Chapter> {
    use std::collections::BTreeMap;
    let mut by_number: BTreeMap<String, (Option<f64>, String)> = BTreeMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once('=') else { continue };
        let key = key.trim().to_ascii_uppercase();
        let Some(rest) = key.strip_prefix("CHAPTER") else { continue };
        if let Some(number) = rest.strip_suffix("NAME") {
            by_number.entry(number.to_string()).or_default().1 = value.trim().to_string();
        } else {
            by_number.entry(rest.to_string()).or_default().0 = parse_time(value);
        }
    }
    let mut chapters: Vec<Chapter> = by_number
        .into_values()
        .filter_map(|(start, title)| Some(Chapter { start: start?, title }))
        .collect();
    normalize(&mut chapters);
    chapters
}

pub fn to_ogm(chapters: &[Chapter]) -> String {
    let mut out = String::new();
    for (i, chapter) in chapters.iter().enumerate() {
        let n = i + 1;
        let _ = writeln!(out, "CHAPTER{n:02}={}", format_time(chapter.start));
        let _ = writeln!(out, "CHAPTER{n:02}NAME={}", chapter.title);
    }
    out
}

/// Archivo FFMETADATA con los capítulos. `duration` se usa como final del último.
pub fn to_ffmetadata(chapters: &[Chapter], duration: Option<f64>) -> String {
    let mut sorted = chapters.to_vec();
    normalize(&mut sorted);
    let mut out = String::from(";FFMETADATA1\n");
    for (i, chapter) in sorted.iter().enumerate() {
        let start = (chapter.start * 1000.0).round() as u64;
        let end = match sorted.get(i + 1) {
            Some(next) => (next.start * 1000.0).round() as u64,
            None => duration.map_or(start + 1000, |d| ((d * 1000.0).round() as u64).max(start + 1)),
        };
        let _ = write!(
            out,
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={start}\nEND={end}\ntitle={}\n",
            escape_ffmetadata(&chapter.title)
        );
    }
    out
}

fn escape_ffmetadata(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '=' | ';' | '#' | '\\' | '\n') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(start: f64, title: &str) -> Chapter {
        Chapter { start, title: title.into() }
    }

    #[test]
    fn times() {
        assert_eq!(format_time(3725.5), "01:02:05.500");
        assert_eq!(parse_time("1:02:05.5"), Some(3725.5));
        assert_eq!(parse_time("62:05"), Some(3725.0));
        assert_eq!(parse_time("00:00:01,250"), Some(1.25));
        assert_eq!(parse_time("abc"), None);
    }

    #[test]
    fn ogm_round_trip() {
        let chapters = vec![ch(0.0, "Intro"), ch(90.25, "Parte = 2")];
        let text = to_ogm(&chapters);
        assert!(is_ogm(&text));
        assert_eq!(parse_ogm(&text), chapters);
    }

    #[test]
    fn ffmetadata_output() {
        let text = to_ffmetadata(&[ch(10.0, "B;c"), ch(0.0, "A")], Some(20.0));
        assert_eq!(
            text,
            ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=10000\ntitle=A\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=10000\nEND=20000\ntitle=B\\;c\n"
        );
    }

    #[test]
    fn generates_chapters() {
        let chapters = generate(300.0, 1288.0);
        assert_eq!(chapters.len(), 5);
        assert_eq!(chapters[4], ch(1200.0, "Capítulo 5"));
    }
}
