//! Descarga de los componentes externos (ffmpeg/ffprobe y libmpv) desde sus publicaciones de
//! GitHub, siempre con el permiso previo del usuario.
//!
//! Se usan `curl.exe` y `tar.exe` de Windows (incluidos desde Windows 10 1803): sin dependencias
//! nuevas. Del zip solo se extraen los archivos necesarios, que quedan junto al ejecutable; el
//! zip y la carpeta temporal se borran al terminar (también si falla).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    /// ffmpeg genera los archivos y ffprobe los analiza: imprescindibles.
    Ffmpeg,
    /// libmpv: solo para el reproductor de vista previa.
    Mpv,
}

impl Component {
    pub fn repository(self) -> &'static str {
        match self {
            Component::Ffmpeg => "FFmpeg-Builds/FFmpeg-Builds",
            Component::Mpv => "mpv-player/mpv",
        }
    }

    pub fn url(self) -> String {
        format!("https://github.com/{}/releases/latest", self.repository())
    }

    /// Archivos que se extraen del zip.
    pub fn files(self) -> &'static [&'static str] {
        match self {
            Component::Ffmpeg => &["ffmpeg.exe", "ffprobe.exe"],
            Component::Mpv => &["libmpv-2.dll"],
        }
    }

    /// Tamaño aproximado de la descarga, para avisar antes de empezar.
    pub fn approx_mb(self) -> u32 {
        match self {
            Component::Ffmpeg => 190,
            Component::Mpv => 62,
        }
    }

    /// ¿Falta alguno de sus archivos?
    pub fn missing(self) -> bool {
        match self {
            Component::Ffmpeg => {
                crate::tools::Tool::Ffmpeg.path().is_none() || crate::tools::Tool::Ffprobe.path().is_none()
            }
            Component::Mpv => crate::player::mpv::dll_path().is_none(),
        }
    }

    /// Elige el zip de Windows para esta arquitectura entre los de la publicación.
    fn pick_asset<'a>(self, assets: &'a [Asset]) -> Option<&'a Asset> {
        let arm = cfg!(target_arch = "aarch64");
        match self {
            Component::Ffmpeg => {
                // La versión estable más alta (`ffmpeg-n8.1-latest-win64-gpl-8.1.zip`); si no hay,
                // la de desarrollo (`ffmpeg-master-latest-win64-gpl.zip`). Estáticas: un solo .exe.
                let platform = if arm { "-latest-winarm64-gpl-" } else { "-latest-win64-gpl-" };
                let stable = assets
                    .iter()
                    .filter(|a| a.name.starts_with("ffmpeg-n") && a.name.contains(platform) && a.name.ends_with(".zip"))
                    .filter(|a| !a.name.contains("shared"))
                    .max_by_key(|a| version(&a.name["ffmpeg-n".len()..]));
                let master = if arm { "ffmpeg-master-latest-winarm64-gpl.zip" } else { "ffmpeg-master-latest-win64-gpl.zip" };
                stable.or_else(|| assets.iter().find(|a| a.name == master))
            }
            Component::Mpv => {
                let suffix = if arm { "-aarch64-w64-mingw32-gpl.zip" } else { "-x86_64-w64-mingw32-gpl.zip" };
                assets.iter().find(|a| a.name.starts_with("libmpv-") && a.name.ends_with(suffix))
            }
        }
    }
}

/// "8.1-latest…" → [8, 1], para comparar versiones.
fn version(text: &str) -> Vec<u32> {
    text.split('-').next().unwrap_or("").split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize, Clone)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

/// Avances de la descarga para la interfaz.
#[derive(Debug)]
pub enum Event {
    /// Paso actual (texto ya legible).
    Step(String),
    /// Bytes descargados del total.
    Progress(f32),
    Finished(Result<(), String>),
}

/// Carpeta donde se dejan los componentes: la del ejecutable.
pub fn target_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("No se pudo saber dónde está MuxForge")?;
    exe.parent().map(Path::to_path_buf).ok_or_else(|| anyhow!("No se pudo saber dónde está MuxForge"))
}

/// Descarga los componentes en un hilo. `on_event` se llama desde ese hilo.
pub fn spawn(components: Vec<Component>, on_event: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        let result = components.iter().try_for_each(|&c| install(c, &on_event));
        on_event(Event::Finished(result.map_err(|e| format!("{e:#}"))));
    });
}

fn install(component: Component, on_event: &impl Fn(Event)) -> Result<()> {
    let dir = target_dir()?;
    let name = component.files().join(", ");
    on_event(Event::Step(crate::i18n::tf("Buscando la última versión de {0}…", &[&name])));
    let json = run_capture(curl().args(["-fsSL", "-H", "Accept: application/vnd.github+json"]).arg(format!(
        "https://api.github.com/repos/{}/releases/latest",
        component.repository()
    )))
    .context(crate::i18n::t("No se pudo consultar GitHub"))?;
    let release: Release = serde_json::from_slice(&json).context(crate::i18n::t("Respuesta de GitHub no válida"))?;
    let asset = component
        .pick_asset(&release.assets)
        .ok_or_else(|| anyhow!(crate::i18n::tf("No hay un paquete para Windows en {0}", &[&component.url()])))?
        .clone();

    let zip = dir.join(format!("{}.download", asset.name));
    let temp = dir.join(format!("muxforge-extract-{}", std::process::id()));
    let result = download_and_extract(component, &asset, &zip, &temp, &dir, on_event);
    let _ = std::fs::remove_file(&zip);
    let _ = std::fs::remove_dir_all(&temp);
    result
}

fn download_and_extract(
    component: Component,
    asset: &Asset,
    zip: &Path,
    temp: &Path,
    dir: &Path,
    on_event: &impl Fn(Event),
) -> Result<()> {
    on_event(Event::Step(crate::i18n::tf("Descargando {0}…", &[&asset.name])));
    let mut child = curl()
        .args(["-fsSL", "-o"])
        .arg(zip)
        .arg(&asset.browser_download_url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context(crate::i18n::t("No se pudo ejecutar curl.exe"))?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let done = std::fs::metadata(zip).map_or(0, |m| m.len());
        if asset.size > 0 {
            on_event(Event::Progress(done as f32 / asset.size as f32));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    if !status.success() {
        let mut message = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            use std::io::Read;
            let _ = stderr.read_to_string(&mut message);
        }
        bail!("{}: {}", crate::i18n::t("Falló la descarga"), message.trim());
    }
    on_event(Event::Progress(1.0));

    on_event(Event::Step(crate::i18n::t("Descomprimiendo…").to_string()));
    let listing = run_capture(tar().arg("-tf").arg(zip)).context(crate::i18n::t("No se pudo leer el zip"))?;
    let listing = String::from_utf8_lossy(&listing);
    let mut entries = Vec::new();
    for file in component.files() {
        let entry = listing
            .lines()
            .map(str::trim)
            .find(|line| line.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(file)))
            .ok_or_else(|| anyhow!(crate::i18n::tf("El zip no contiene {0}", &[file])))?;
        entries.push((entry.to_string(), *file));
    }
    std::fs::create_dir_all(temp)?;
    let mut extract = tar();
    extract.arg("-xf").arg(zip).arg("-C").arg(temp);
    for (entry, _) in &entries {
        extract.arg(entry);
    }
    run_capture(&mut extract).context(crate::i18n::t("No se pudo descomprimir"))?;
    for (entry, file) in &entries {
        let target = dir.join(file);
        let _ = std::fs::remove_file(&target);
        std::fs::rename(temp.join(entry), &target)
            .with_context(|| crate::i18n::tf("No se pudo guardar {0}", &[&target.display()]))?;
    }
    Ok(())
}

/// Herramienta de Windows por su ruta completa (no la primera que aparezca en el PATH).
fn system_tool(name: &str) -> Command {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut command = Command::new(root.join("System32").join(name));
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn curl() -> Command {
    let mut command = system_tool("curl.exe");
    command.args(["--retry", "2", "-A", "MuxForge"]);
    command
}

fn tar() -> Command {
    system_tool("tar.exe")
}

fn run_capture(command: &mut Command) -> Result<Vec<u8>> {
    let output = command.stdout(Stdio::piped()).stderr(Stdio::piped()).output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        Asset { name: name.into(), size: 1, browser_download_url: String::new() }
    }

    #[test]
    fn picks_windows_assets() {
        let assets: Vec<Asset> = [
            "ffmpeg-master-latest-win64-gpl.zip",
            "ffmpeg-n8.1-latest-win64-gpl-8.1.zip",
            "ffmpeg-n9.1-latest-win64-gpl-shared-9.1.zip",
            "ffmpeg-n9.1-latest-win64-gpl-9.1.zip",
            "ffmpeg-n9.1-latest-linux64-gpl-9.1.tar.xz",
            "libmpv-v0.42.0-x86_64-w64-mingw32-gpl.zip",
            "libmpv-v0.42.0-x86_64-w64-mingw32-gpl.zip.asc",
            "mpv-v0.42.0-x86_64-pc-windows-msvc.zip",
        ]
        .into_iter()
        .map(asset)
        .collect();
        assert_eq!(Component::Ffmpeg.pick_asset(&assets).unwrap().name, "ffmpeg-n9.1-latest-win64-gpl-9.1.zip");
        assert_eq!(Component::Mpv.pick_asset(&assets).unwrap().name, "libmpv-v0.42.0-x86_64-w64-mingw32-gpl.zip");
        assert_eq!(version("10.0-latest"), vec![10, 0]);
    }
}
