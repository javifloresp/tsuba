//! En Linux, la ventana de la pila la pone en su lugar Hyprland: Wayland no deja que una ventana se mueva ni se agrande
//! sola, y una ventana flotante que pide otro tamaño se queda con el que tenía. Tsuba se lo pide a Hyprland por su
//! socket (el mismo que usa `hyprctl`): arriba a la derecha de su monitor, a `ORILLA` de la orilla y bajo la barra
//! (lo que el monitor tiene reservado), con el alto de la pila. Que flote, se quede en todos los escritorios y no tome
//! el foco sigue siendo de las reglas de `scripts/linux/tsuba.lua`.
//!
//! La orden va en Lua (Hyprland 0.57 en adelante, la config de Ryoku). Con otro compositor, o un Hyprland que no la
//! entiende, no pasa nada: la ventana queda donde la ponga el compositor.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use super::ventana::{ANCHO, ORILLA, TITULO};

/// Las veces que se busca la ventana mientras Hyprland todavía no la muestra, y lo que se espera entre una y otra.
const INTENTOS: u32 = 40;
const PAUSA: Duration = Duration::from_millis(25);
/// La marca del error que dice que la ventana todavía no está: Hyprland la devuelve dentro de su respuesta.
const SIN_VENTANA: &str = "tsuba: sin ventana";

/// Pone la ventana de la pila de `alto` en su lugar y con su tamaño. Espera a que Hyprland la muestre, hasta un
/// segundo; corre fuera del hilo de la interfaz.
pub async fn colocar(alto: f32) {
    let Some(socket) = socket() else {
        return;
    };
    let orden = orden(std::process::id(), alto);
    let _ = tokio::task::spawn_blocking(move || {
        for _ in 0..INTENTOS {
            match mandar(&socket, &orden) {
                Ok(respuesta) if respuesta.contains(SIN_VENTANA) => std::thread::sleep(PAUSA),
                Ok(respuesta) if respuesta.trim() == "ok" => return,
                Ok(respuesta) => {
                    eprintln!(
                        "tsuba: Hyprland no movió la pila de avisos: {}",
                        respuesta.trim()
                    );
                    return;
                }
                Err(_) => return,
            }
        }
    })
    .await;
}

/// Trae al frente la ventana principal de este proceso, aunque esté en otro escritorio: al
/// hacer clic en un aviso. Con otro compositor no pasa nada.
pub async fn traer_al_frente() {
    let Some(socket) = socket() else {
        return;
    };
    let orden = orden_de_foco(std::process::id());
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(respuesta) = mandar(&socket, &orden) {
            if respuesta.trim() != "ok" {
                eprintln!(
                    "tsuba: Hyprland no trajo Tsuba al frente: {}",
                    respuesta.trim()
                );
            }
        }
    })
    .await;
}

/// La orden para Hyprland: enfoca la ventana principal de `pid`, la de título `view::TITULO` (no la pila ni Ajustes).
fn orden_de_foco(pid: u32) -> String {
    let principal = crate::view::TITULO;
    format!(
        "dispatch function() \
local w; for _, c in ipairs(hl.get_windows()) do \
if c.pid == {pid} and c.title == \"{principal}\" then w = c end end; \
if not w then error(\"{SIN_VENTANA}\") end; \
hl.dispatch(hl.dsp.focus({{ window = \"address:\" .. w.address }})) \
end"
    )
}

/// El socket de órdenes del Hyprland de esta sesión, si la sesión es de Hyprland.
fn socket() -> Option<PathBuf> {
    let firma = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(firma)
            .join(".socket.sock"),
    )
}

fn mandar(socket: &PathBuf, orden: &str) -> std::io::Result<String> {
    let mut s = UnixStream::connect(socket)?;
    s.set_read_timeout(Some(Duration::from_secs(1)))?;
    s.write_all(orden.as_bytes())?;
    let mut respuesta = String::new();
    s.read_to_string(&mut respuesta)?;
    Ok(respuesta)
}

/// La orden para Hyprland: busca la ventana de la pila de este proceso (`pid`), le da `ANCHO` × `alto` y la cuelga
/// arriba a la derecha de su monitor. Una pila que no cabe sube hasta que su pie quede en el monitor, sin pasar de su
/// borde de arriba (como `ventana::sitio` en la Mac).
fn orden(pid: u32, alto: f32) -> String {
    let alto = alto.round().max(1.0) as i64;
    let ancho = ANCHO as i64;
    let orilla = ORILLA as i64;
    format!(
        "dispatch function() \
local w; for _, c in ipairs(hl.get_windows()) do \
if c.pid == {pid} and c.title == \"{TITULO}\" then w = c end end; \
if not w or not w.monitor then error(\"{SIN_VENTANA}\") end; \
local m = w.monitor; local s = m.scale or 1; local mw, mh = m.width / s, m.height / s; \
if (m.transform or 0) % 2 == 1 then mw, mh = mh, mw end; \
local r = m.reserved; \
local x = m.x + mw - r.right - {orilla} - {ancho}; \
local y = math.max(m.y, math.min(m.y + r.top + {orilla}, m.y + mh - {alto})); \
local a = \"address:\" .. w.address; \
hl.dispatch(hl.dsp.window.resize({{ x = {ancho}, y = {alto}, exact = true, window = a }})); \
hl.dispatch(hl.dsp.window.move({{ x = math.floor(x + 0.5), y = math.floor(y + 0.5), window = a }})) \
end"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_looks_for_this_process_window_and_its_height() {
        let o = orden(4242, 211.6);
        assert!(o.starts_with("dispatch function() "));
        assert!(o.ends_with(" end"));
        assert!(o.contains("c.pid == 4242 and c.title == \"tsuba-avisos\""));
        assert!(o.contains("x = 360, y = 212, exact = true"));
        assert!(o.contains("- 14 - 360"));
        // Una sola línea: el socket lee la orden entera.
        assert!(!o.contains('\n'));
    }

    #[test]
    fn the_focus_order_looks_for_this_process_main_window() {
        let o = orden_de_foco(4242);
        assert!(o.starts_with("dispatch function() "));
        assert!(o.ends_with(" end"));
        assert!(o.contains("c.pid == 4242 and c.title == \"Tsuba\""));
        assert!(o.contains("hl.dsp.focus({ window = \"address:\" .. w.address })"));
        assert!(!o.contains('\n'));
    }
}

/// Contra el Hyprland de verdad: cuelga la ventana `tsuba-avisos` del proceso `TSUBA_PID` con 300 px de alto.
#[cfg(test)]
mod en_vivo {
    #[test]
    #[ignore = "mueve una ventana del Hyprland de esta sesión"]
    fn hangs_a_real_window_top_right() {
        let pid: u32 = std::env::var("TSUBA_PID").unwrap().parse().unwrap();
        let socket = super::socket().expect("sin Hyprland");
        let respuesta = super::mandar(&socket, &super::orden(pid, 300.0)).unwrap();
        assert_eq!(respuesta.trim(), "ok", "{respuesta}");
    }
}
