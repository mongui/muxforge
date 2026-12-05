//! Incrusta el icono en el ejecutable de Windows (lo que muestran el Explorador y la barra de tareas).

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        if let Err(err) = res.compile() {
            // Sin compilador de recursos el programa funciona igual, solo sin icono en el .exe.
            println!("cargo:warning=No se pudo incrustar el icono: {err}");
        }
    }
}
