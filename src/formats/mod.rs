//! Formatos de contenedor de salida.
//!
//! Cada formato describe qué códecs admite y qué argumentos necesita ffmpeg. Para añadir uno
//! nuevo (MKV, MOV, WebM...):
//! 1. Crear `formats/<formato>.rs` con un tipo que implemente [`ContainerFormat`].
//! 2. Añadirlo a [`ALL`].

mod avi;
mod m4a;
mod mkv;
mod mov;
mod mp4;
mod ts;
mod webm;

use std::path::Path;

use crate::media::{StreamInfo, TrackKind};

/// Filtro que descarta las muestras mov_text vacías (2 bytes, solo la longitud 0) al copiarlas a
/// MP4/MOV. El muxer mete esas muestras como relleno de huecos; si vienen de otro MP4 hecho por
/// ffmpeg, a veces aparecen duplicadas con duración 0 y el muxer falla en bucle ("Packet duration:
/// -1 … is out of range"). Sin ellas el muxer vuelve a crear los huecos.
pub const DROP_EMPTY_MOV_TEXT: &str = r"noise=drop=lte(size\,2)";

/// Qué hay que hacer con una pista para meterla en un contenedor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecSupport {
    /// Se copia tal cual (`-c copy`).
    Copy,
    /// El contenedor no admite el códec original, pero se puede convertir sin coste
    /// apreciable (p. ej. subtítulos de texto). Contiene el códec de destino para ffmpeg.
    Convert(&'static str),
    /// No se puede incluir. Contiene el motivo para mostrarlo al usuario.
    Unsupported(&'static str),
}

/// Cómo admite el contenedor archivos adjuntos añadidos por el usuario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentMode {
    /// No admite adjuntos.
    None,
    /// Cualquier archivo (fuentes, imágenes...) como adjunto (Matroska).
    Files,
    /// Solo una imagen JPEG/PNG como carátula (MP4, M4A).
    CoverArt,
}

impl CodecSupport {
    pub fn is_supported(self) -> bool {
        !matches!(self, CodecSupport::Unsupported(_))
    }
}

pub trait ContainerFormat: Sync {
    /// Nombre corto para la interfaz ("MP4").
    fn name(&self) -> &'static str;

    /// Extensiones asociadas, en minúsculas. La primera es la predeterminada.
    fn extensions(&self) -> &'static [&'static str];

    /// Nombre del muxer de ffmpeg (`-f`).
    fn muxer(&self) -> &'static str;

    fn codec_support(&self, kind: TrackKind, codec: &str) -> CodecSupport;

    /// Como [`Self::codec_support`] pero con la pista completa (p. ej. para distinguir carátulas).
    fn stream_support(&self, stream: &StreamInfo) -> CodecSupport {
        self.codec_support(stream.kind, &stream.codec)
    }

    /// Etiquetas de metadatos donde se escribe el título de cada pista.
    fn track_title_tags(&self) -> &'static [&'static str] {
        &["title"]
    }

    /// Argumentos de salida adicionales propios del formato.
    fn extra_output_args(&self) -> &'static [&'static str] {
        &[]
    }

    /// Filtro de bitstream necesario al copiar el códec a este contenedor (p. ej. H.264 de MP4
    /// a AVI necesita pasar al formato "Annex B").
    fn bitstream_filter(&self, _kind: TrackKind, _codec: &str) -> Option<&'static str> {
        None
    }

    fn supports_chapters(&self) -> bool {
        true
    }

    /// Si el contenedor guarda idioma, título y marcas (predeterminada/forzada) por pista.
    fn supports_track_metadata(&self) -> bool {
        true
    }

    fn attachment_mode(&self) -> AttachmentMode {
        AttachmentMode::None
    }

    /// Base de tiempos forzada para las pistas de subtítulos, si el formato la necesita.
    fn subtitle_time_base(&self) -> Option<&'static str> {
        None
    }

    /// Si guarda metadatos generales (título, fecha, género...).
    fn supports_global_metadata(&self) -> bool {
        true
    }

    /// Si guarda las etiquetas de iTunes (serie, temporada, episodio...).
    fn itunes_tags(&self) -> bool {
        false
    }

    fn default_extension(&self) -> &'static str {
        self.extensions()[0]
    }
}

static MP4: mp4::Mp4 = mp4::Mp4;
static MKV: mkv::Mkv = mkv::Mkv;
static AVI: avi::Avi = avi::Avi;
static MOV: mov::Mov = mov::Mov;
static WEBM: webm::Webm = webm::Webm;
static TS: ts::Ts = ts::Ts;
static M4A: m4a::M4a = m4a::M4a;

/// Formatos de salida disponibles. El primero es el predeterminado.
pub static ALL: &[&dyn ContainerFormat] = &[&MP4, &MKV, &AVI, &MOV, &WEBM, &TS, &M4A];

pub fn default_format() -> &'static dyn ContainerFormat {
    ALL[0]
}

pub fn by_extension(extension: &str) -> Option<&'static dyn ContainerFormat> {
    let extension = extension.to_ascii_lowercase();
    ALL.iter()
        .copied()
        .find(|format| format.extensions().contains(&extension.as_str()))
}

pub fn by_name(name: &str) -> Option<&'static dyn ContainerFormat> {
    ALL.iter().copied().find(|format| format.name() == name)
}

pub fn for_path(path: &Path) -> Option<&'static dyn ContainerFormat> {
    by_extension(path.extension()?.to_str()?)
}

/// Compara formatos por identidad (son estáticos).
pub fn same(a: &dyn ContainerFormat, b: &dyn ContainerFormat) -> bool {
    a.name() == b.name()
}
