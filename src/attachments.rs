//! Archivos adjuntos añadidos por el usuario (fuentes para subtítulos ASS, carátulas...).

use std::path::{Path, PathBuf};

/// Extensiones que, al soltarlas o añadirlas, se tratan como adjuntos y no como pistas.
pub const EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "woff", "woff2", "jpg", "jpeg", "png", "webp"];

#[derive(Clone, Debug)]
pub struct Attachment {
    pub id: u64,
    pub path: PathBuf,
    /// Nombre con el que se guarda dentro del contenedor.
    pub name: String,
    pub mime: String,
    pub size: Option<u64>,
}

impl Attachment {
    pub fn from_path(id: u64, path: PathBuf) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Attachment {
            id,
            mime: mime_for(&path).to_string(),
            size: std::fs::metadata(&path).ok().map(|m| m.len()),
            name,
            path,
        }
    }

    /// JPEG o PNG: se puede usar como carátula en MP4/MOV/M4A.
    pub fn is_cover_image(&self) -> bool {
        matches!(self.mime.as_str(), "image/jpeg" | "image/png")
    }
}

pub fn is_attachment_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn mime_for(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        // Tipos clásicos: los reconocen ffmpeg, mpv/libass, VLC y MKVToolNix.
        "ttf" | "ttc" => "application/x-truetype-font",
        "otf" => "application/vnd.ms-opentype",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "txt" | "nfo" => "text/plain",
        "xml" => "application/xml",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_types() {
        assert_eq!(mime_for(Path::new("Arial.TTF")), "application/x-truetype-font");
        assert!(is_attachment_path(Path::new("cover.JPG")));
        assert!(!is_attachment_path(Path::new("subs.srt")));
        let cover = Attachment::from_path(1, "no-existe/cover.png".into());
        assert!(cover.is_cover_image() && cover.size.is_none() && cover.name == "cover.png");
    }
}
