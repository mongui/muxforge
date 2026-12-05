//! Configuración persistente en `muxforge.ini`, junto al ejecutable (aplicación portable: nada
//! en `%APPDATA%`). Formato `clave=valor`, una por línea. Si la carpeta no admite escritura, la
//! configuración simplemente no se guarda.

use std::path::PathBuf;

#[derive(Default)]
pub struct Config {
    /// Código del idioma de la interfaz (`es`, `en`…). Sin valor: el del sistema.
    pub language: Option<String>,
}

fn path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("muxforge.ini"))
}

impl Config {
    pub fn load() -> Self {
        let mut config = Config::default();
        let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return config;
        };
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                match key.trim() {
                    "language" => config.language = Some(value.trim().to_string()).filter(|v| !v.is_empty()),
                    _ => {}
                }
            }
        }
        config
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = path() else { return Ok(()) };
        let mut text = String::from("# Configuración de MuxForge\n");
        if let Some(language) = &self.language {
            text.push_str(&format!("language={language}\n"));
        }
        std::fs::write(path, text)
    }
}
