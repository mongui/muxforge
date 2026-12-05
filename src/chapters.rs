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

/// Margen para considerar que una posición está en el inicio de un capítulo (los saltos de mpv no
/// caen siempre en el milisegundo exacto).
const EPSILON: f64 = 0.05;

/// Índice del capítulo que contiene `position` (lista ordenada), o `None` antes del primero.
pub fn current(chapters: &[Chapter], position: f64) -> Option<usize> {
    chapters.iter().rposition(|c| c.start <= position + EPSILON)
}

/// Destino de "capítulo anterior": el inicio del actual si ya se han visto más de 2 s de él
/// (como en los reproductores), si no el del anterior.
pub fn previous_start(chapters: &[Chapter], position: f64) -> Option<f64> {
    let i = current(chapters, position)?;
    if position - chapters[i].start > 2.0 || i == 0 {
        Some(chapters[i].start)
    } else {
        Some(chapters[i - 1].start)
    }
}

/// Inicio del capítulo siguiente a `position`, si lo hay.
pub fn next_start(chapters: &[Chapter], position: f64) -> Option<f64> {
    chapters.iter().map(|c| c.start).find(|&start| start > position + EPSILON)
}

/// Añade un capítulo en `start` ("Capítulo N" según su posición) y devuelve su índice. Si ya hay
/// uno en ese instante no añade nada.
pub fn insert_at(chapters: &mut Vec<Chapter>, start: f64) -> usize {
    if let Some(i) = chapters.iter().position(|c| (c.start - start).abs() < 0.0005) {
        return i;
    }
    let i = chapters.iter().position(|c| c.start > start).unwrap_or(chapters.len());
    chapters.insert(i, Chapter { start, title: tf("Capítulo {0}", &[&(i + 1)]) });
    i
}

/// Margen mínimo entre capítulos al mover uno, para no dejar capítulos de duración cero.
const MIN_GAP: f64 = 0.1;

/// Mueve el inicio del capítulo `i` a `start`. Como el final de cada capítulo es el inicio del
/// siguiente, esto ajusta también su duración y la del anterior. Solo se permite entre el
/// capítulo anterior y el siguiente (para no cambiar el orden); devuelve si se movió.
pub fn move_start(chapters: &mut [Chapter], i: usize, start: f64) -> bool {
    if !can_move(chapters, i, start) {
        return false;
    }
    chapters[i].start = (start.max(0.0) * 1000.0).round() / 1000.0;
    true
}

pub fn can_move(chapters: &[Chapter], i: usize, start: f64) -> bool {
    let Some(_) = chapters.get(i) else { return false };
    let after_previous = i == 0 || start >= chapters[i - 1].start + MIN_GAP;
    let before_next = chapters.get(i + 1).is_none_or(|next| start <= next.start - MIN_GAP);
    start >= 0.0 && after_previous && before_next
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
    fn navigation() {
        let list = vec![ch(0.0, "a"), ch(60.0, "b"), ch(120.0, "c")];
        assert_eq!(current(&list, 59.0), Some(0));
        assert_eq!(current(&list, 59.98), Some(1));
        assert_eq!(next_start(&list, 60.0), Some(120.0));
        assert_eq!(next_start(&list, 130.0), None);
        assert_eq!(previous_start(&list, 61.0), Some(0.0));
        assert_eq!(previous_start(&list, 70.0), Some(60.0));
        assert_eq!(previous_start(&list, 1.0), Some(0.0));
        assert_eq!(current(&[ch(10.0, "x")], 5.0), None);
    }

    #[test]
    fn move_start_stays_between_neighbours() {
        let mut list = vec![ch(0.0, "a"), ch(60.0, "b"), ch(120.0, "c")];
        assert!(move_start(&mut list, 1, 55.5));
        assert_eq!(list[1].start, 55.5);
        assert!(!move_start(&mut list, 1, 130.0));
        assert!(!move_start(&mut list, 1, 0.0));
        assert!(move_start(&mut list, 0, 10.0));
        assert!(move_start(&mut list, 2, 500.0));
        assert!(!move_start(&mut list, 3, 1.0));
    }

    #[test]
    fn insert_keeps_order() {
        let mut list = vec![ch(0.0, "a"), ch(60.0, "b")];
        assert_eq!(insert_at(&mut list, 30.0), 1);
        assert_eq!(list[1].start, 30.0);
        assert_eq!(insert_at(&mut list, 30.0), 1);
        assert_eq!(list.len(), 3);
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
