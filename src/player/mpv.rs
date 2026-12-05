//! Enlace mínimo con libmpv (`libmpv-2.dll`), cargada en tiempo de ejecución para que MuxForge
//! funcione aunque no esté: solo falta el reproductor.
//!
//! Se usa la API de render OpenGL: mpv dibuja cada fotograma en un framebuffer nuestro, que la
//! interfaz muestra como una textura más.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::OnceLock;

use anyhow::{Context as _, Result, anyhow, bail};

use crate::i18n::tf;

pub const DLL_NAME: &str = if cfg!(windows) { "libmpv-2.dll" } else { "libmpv.so.2" };

const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;

pub const EVENT_NONE: c_int = 0;
pub const EVENT_FILE_LOADED: c_int = 8;

const RENDER_PARAM_INVALID: c_int = 0;
const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const RENDER_PARAM_OPENGL_FBO: c_int = 3;
const RENDER_PARAM_FLIP_Y: c_int = 4;
const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct OpenGlInitParams {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
struct OpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

#[repr(C)]
pub struct Event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

type Handle = c_void;
type RenderContext = c_void;

/// Funciones de la DLL. Los punteros se copian al cargarla; la `Library` se guarda para que no
/// se descargue nunca.
struct Api {
    _lib: libloading::Library,
    create: unsafe extern "C" fn() -> *mut Handle,
    initialize: unsafe extern "C" fn(*mut Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut Handle),
    set_option_string: unsafe extern "C" fn(*mut Handle, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(*mut Handle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(*mut Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    command: unsafe extern "C" fn(*mut Handle, *mut *const c_char) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    wait_event: unsafe extern "C" fn(*mut Handle, f64) -> *mut Event,
    render_create: unsafe extern "C" fn(*mut *mut RenderContext, *mut Handle, *mut RenderParam) -> c_int,
    render_set_update_callback:
        unsafe extern "C" fn(*mut RenderContext, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    render_update: unsafe extern "C" fn(*mut RenderContext) -> u64,
    render_render: unsafe extern "C" fn(*mut RenderContext, *mut RenderParam) -> c_int,
    render_free: unsafe extern "C" fn(*mut RenderContext),
}

/// Ruta de la DLL encontrada (junto al ejecutable, carpetas padre, directorio actual o PATH).
pub fn dll_path() -> Option<PathBuf> {
    crate::tools::locate(DLL_NAME)
}

/// La DLL se carga una vez; si falla se reintenta en la siguiente llamada (puede haberse
/// descargado mientras tanto).
fn api() -> Result<&'static Api> {
    static API: OnceLock<Api> = OnceLock::new();
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let loaded = load()?;
    Ok(API.get_or_init(|| loaded))
}

fn load() -> Result<Api> {
    let path = dll_path().ok_or_else(|| anyhow!("{}", tf("No se encuentra {0}. Colócala junto a MuxForge.", &[&DLL_NAME])))?;
    // SAFETY: es la biblioteca de mpv; sus funciones se declaran con las firmas de client.h y
    // render.h (API 2.x).
    unsafe {
        let lib = libloading::Library::new(&path).with_context(|| tf("No se pudo cargar {0}", &[&path.display()]))?;
        macro_rules! sym {
            ($name:literal) => {
                *lib.get(concat!($name, "\0").as_bytes()).with_context(|| format!("{} no tiene {}", DLL_NAME, $name))?
            };
        }
        Ok(Api {
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            set_option_string: sym!("mpv_set_option_string"),
            set_property_string: sym!("mpv_set_property_string"),
            get_property: sym!("mpv_get_property"),
            get_property_string: sym!("mpv_get_property_string"),
            free: sym!("mpv_free"),
            command: sym!("mpv_command"),
            error_string: sym!("mpv_error_string"),
            wait_event: sym!("mpv_wait_event"),
            render_create: sym!("mpv_render_context_create"),
            render_set_update_callback: sym!("mpv_render_context_set_update_callback"),
            render_update: sym!("mpv_render_context_update"),
            render_render: sym!("mpv_render_context_render"),
            render_free: sym!("mpv_render_context_free"),
            _lib: lib,
        })
    }
}

fn cstring(text: &str) -> CString {
    CString::new(text.replace('\0', "")).expect("sin NUL")
}

fn check(api: &Api, code: c_int, what: &str) -> Result<()> {
    if code >= 0 {
        return Ok(());
    }
    // SAFETY: mpv_error_string devuelve una cadena estática.
    let message = unsafe { CStr::from_ptr((api.error_string)(code)) }.to_string_lossy();
    bail!("{what}: {message}")
}

/// Instancia de mpv con su contexto de render OpenGL.
pub struct Mpv {
    api: &'static Api,
    handle: *mut Handle,
    render: *mut RenderContext,
    /// Caja con la función que avisa de que hay fotograma nuevo (la llama un hilo de mpv).
    _wakeup: Box<Box<dyn Fn() + Send + Sync>>,
}

impl Mpv {
    /// Crea mpv. Debe llamarse con el contexto OpenGL de la ventana activo. `wakeup` se llama
    /// desde otro hilo cuando hay un fotograma nuevo que pintar.
    pub fn new(wakeup: Box<dyn Fn() + Send + Sync>) -> Result<Self> {
        let api = api()?;
        // SAFETY: llamadas a la API C de mpv con punteros válidos durante cada llamada.
        unsafe {
            let handle = (api.create)();
            if handle.is_null() {
                bail!("mpv_create falló");
            }
            let mut mpv = Self { api, handle, render: ptr::null_mut(), _wakeup: Box::new(wakeup) };
            for (name, value) in [
                ("vo", "libmpv"),
                ("idle", "yes"),
                ("keep-open", "yes"),
                ("pause", "yes"),
                ("hwdec", "auto-safe"),
                ("input-default-bindings", "no"),
                ("osc", "no"),
                ("terminal", "no"),
                ("hr-seek", "yes"),
                ("audio-display", "no"),
            ] {
                let (n, v) = (cstring(name), cstring(value));
                (api.set_option_string)(handle, n.as_ptr(), v.as_ptr());
            }
            check(api, (api.initialize)(handle), "mpv_initialize")?;

            let api_type = cstring("opengl");
            let mut init = OpenGlInitParams { get_proc_address, get_proc_address_ctx: ptr::null_mut() };
            let mut params = [
                RenderParam { kind: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
                RenderParam { kind: RENDER_PARAM_OPENGL_INIT_PARAMS, data: (&raw mut init).cast() },
                RenderParam { kind: RENDER_PARAM_INVALID, data: ptr::null_mut() },
            ];
            let mut render = ptr::null_mut();
            check(api, (api.render_create)(&mut render, handle, params.as_mut_ptr()), "Render OpenGL de mpv")?;
            mpv.render = render;
            let ctx: *const Box<dyn Fn() + Send + Sync> = &*mpv._wakeup;
            (api.render_set_update_callback)(render, Some(on_update), ctx as *mut c_void);
            Ok(mpv)
        }
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let owned: Vec<CString> = args.iter().map(|a| cstring(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        // SAFETY: lista terminada en NULL de cadenas vivas durante la llamada.
        let code = unsafe { (self.api.command)(self.handle, ptrs.as_mut_ptr()) };
        check(self.api, code, &format!("mpv {}", args.first().unwrap_or(&"")))
    }

    pub fn set(&self, name: &str, value: &str) {
        let (n, v) = (cstring(name), cstring(value));
        // SAFETY: cadenas válidas durante la llamada.
        unsafe { (self.api.set_property_string)(self.handle, n.as_ptr(), v.as_ptr()) };
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = cstring(name);
        let mut value = 0.0f64;
        // SAFETY: FORMAT_DOUBLE escribe un f64 en el puntero.
        let code = unsafe { (self.api.get_property)(self.handle, n.as_ptr(), FORMAT_DOUBLE, (&raw mut value).cast()) };
        (code >= 0).then_some(value)
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        let n = cstring(name);
        let mut value = 0i64;
        // SAFETY: FORMAT_INT64 escribe un i64 en el puntero.
        let code = unsafe { (self.api.get_property)(self.handle, n.as_ptr(), FORMAT_INT64, (&raw mut value).cast()) };
        (code >= 0).then_some(value)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let n = cstring(name);
        // SAFETY: la cadena devuelta se copia y se libera con mpv_free.
        unsafe {
            let raw = (self.api.get_property_string)(self.handle, n.as_ptr());
            if raw.is_null() {
                return None;
            }
            let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
            (self.api.free)(raw.cast());
            Some(text)
        }
    }

    /// Siguiente evento pendiente, sin esperar (`EVENT_NONE` si no hay).
    pub fn next_event(&self) -> c_int {
        // SAFETY: el evento devuelto es válido hasta la siguiente llamada; solo se lee el id.
        unsafe { (*(self.api.wait_event)(self.handle, 0.0)).event_id }
    }

    /// ¿Hay un fotograma nuevo que pintar?
    pub fn needs_render(&self) -> bool {
        // SAFETY: contexto de render válido.
        unsafe { (self.api.render_update)(self.render) & RENDER_UPDATE_FRAME != 0 }
    }

    /// Pinta el fotograma actual en el framebuffer `fbo` (contexto OpenGL activo).
    pub fn render(&self, fbo: u32, width: i32, height: i32) {
        let mut target = OpenGlFbo { fbo: fbo as c_int, w: width, h: height, internal_format: 0 };
        // Sin voltear: en una textura propia, la fila 0 queda arriba, como la espera egui.
        let mut flip: c_int = 0;
        let mut params = [
            RenderParam { kind: RENDER_PARAM_OPENGL_FBO, data: (&raw mut target).cast() },
            RenderParam { kind: RENDER_PARAM_FLIP_Y, data: (&raw mut flip).cast() },
            RenderParam { kind: RENDER_PARAM_INVALID, data: ptr::null_mut() },
        ];
        // SAFETY: parámetros vivos durante la llamada.
        unsafe { (self.api.render_render)(self.render, params.as_mut_ptr()) };
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: el contexto de render se libera antes que mpv, como exige la API.
        unsafe {
            if !self.render.is_null() {
                (self.api.render_free)(self.render);
            }
            (self.api.terminate_destroy)(self.handle);
        }
    }
}

unsafe extern "C" fn on_update(ctx: *mut c_void) {
    // SAFETY: `ctx` apunta a la caja `_wakeup`, que vive mientras exista el contexto de render.
    let wakeup = unsafe { &*(ctx as *const Box<dyn Fn() + Send + Sync>) };
    wakeup();
}

/// Resuelve funciones OpenGL para mpv: `wglGetProcAddress` y, para las de OpenGL 1.1, la propia
/// `opengl32.dll`.
#[cfg(windows)]
unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    static OPENGL32: OnceLock<Option<libloading::Library>> = OnceLock::new();
    // SAFETY: opengl32.dll es la biblioteca del sistema, ya cargada por la ventana.
    let Some(lib) = OPENGL32.get_or_init(|| unsafe { libloading::Library::new("opengl32.dll").ok() }) else {
        return ptr::null_mut();
    };
    // SAFETY: firmas de wglGetProcAddress y de las funciones exportadas por opengl32.
    unsafe {
        let name_bytes = CStr::from_ptr(name).to_bytes_with_nul();
        if let Ok(wgl) = lib.get::<unsafe extern "system" fn(*const c_char) -> *mut c_void>(b"wglGetProcAddress\0") {
            let address = wgl(name);
            // wglGetProcAddress devuelve 0, 1, 2, 3 o -1 cuando no la conoce.
            if !matches!(address as isize, -1..=3) {
                return address;
            }
        }
        lib.get::<*mut c_void>(name_bytes).map(|s| *s).unwrap_or(ptr::null_mut())
    }
}

#[cfg(not(windows))]
unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, _name: *const c_char) -> *mut c_void {
    ptr::null_mut()
}
