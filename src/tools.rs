//! Localización y lanzamiento de las herramientas externas (ffmpeg / ffprobe).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use anyhow::{Result, anyhow};

#[derive(Clone, Copy, Debug)]
pub enum Tool {
    Ffmpeg,
    Ffprobe,
}

impl Tool {
    pub fn file_name(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Tool::Ffmpeg, true) => "ffmpeg.exe",
            (Tool::Ffmpeg, false) => "ffmpeg",
            (Tool::Ffprobe, true) => "ffprobe.exe",
            (Tool::Ffprobe, false) => "ffprobe",
        }
    }

    /// Ruta de la herramienta. Se cachea cuando se encuentra; si no, se vuelve a buscar en la
    /// siguiente llamada (puede haberse descargado mientras tanto).
    pub fn path(self) -> Option<&'static Path> {
        static FFMPEG: OnceLock<PathBuf> = OnceLock::new();
        static FFPROBE: OnceLock<PathBuf> = OnceLock::new();
        let cell = match self {
            Tool::Ffmpeg => &FFMPEG,
            Tool::Ffprobe => &FFPROBE,
        };
        if let Some(path) = cell.get() {
            return Some(path);
        }
        let found = locate(self.file_name())?;
        Some(cell.get_or_init(|| found))
    }

    /// Prepara un `Command` sin ventana de consola y con la entrada estándar cerrada.
    pub fn command(self) -> Result<Command> {
        let path = self.path().ok_or_else(|| {
            anyhow!("{}", crate::i18n::tf("No se encuentra {0}. Colócalo junto a MuxForge o en el PATH.", &[&self.file_name()]))
        })?;
        let mut cmd = Command::new(path);
        cmd.stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        Ok(cmd)
    }
}

/// Busca junto al ejecutable y en sus carpetas padre (con `cargo run` el binario está en
/// `target/debug`, y las herramientas en la raíz del proyecto), en el directorio actual y en el PATH.
pub fn locate(name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        candidates.extend(exe.ancestors().skip(1).take(4).map(|dir| dir.join(name)));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(name));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&paths).map(|dir| dir.join(name)));
    }
    candidates.into_iter().find(|path| path.is_file())
}
