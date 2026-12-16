//! El `claude` mínimo de los paneles de Tsuba: va en la carpeta de los binarios de Tsuba, al frente del `PATH` de
//! cada panel, y solo se reemplaza por `<su carpeta>/tsuba-agentes claude <args…>` (claude.rs dice lo demás). Sin
//! dependencias, para que arranque en nada. Si no puede, sale con 126 y una línea en los errores.

use std::env;
use std::os::unix::process::CommandExt;
use std::process::Command;

/// Por esto se reconoce como el mínimo de un Tsuba (`claude::MARCA`, con el mismo texto): `tsuba-agentes` lo salta
/// al buscar el `claude` de verdad.
static MARCA: &str = "tsuba:claude-minimo:9c1e";

fn main() {
    // Que la marca se quede en el binario aunque nadie la lea.
    std::hint::black_box(MARCA);
    // Su carpeta de verdad, aunque lo llamen por un enlace.
    let agentes = env::current_exe()
        .and_then(std::fs::canonicalize)
        .map(|exe| exe.with_file_name("tsuba-agentes"));
    let err = match &agentes {
        Ok(agentes) => Command::new(agentes)
            .arg("claude")
            .args(env::args_os().skip(1))
            .exec(),
        Err(e) => std::io::Error::new(e.kind(), e.to_string()),
    };
    let que = agentes.map_or_else(|_| "tsuba-agentes".into(), |a| a.display().to_string());
    if env::var("LANG").unwrap_or_default().starts_with("es") {
        eprintln!("Tsuba: no pude correr {que}: {err}");
    } else {
        eprintln!("Tsuba: could not run {que}: {err}");
    }
    std::process::exit(126)
}
