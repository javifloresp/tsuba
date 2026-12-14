//! La ventana de los avisos se suelta como la suelta iced: una ventana de winit de verdad, oculta, vuelta flotante
//! (`src/avisos/nativa.rs`) y luego soltada. Al soltarla, winit le quita su observador de KVO (`effectiveAppearance`) y
//! AppKit el suyo (`_windowLayerContext`); con la clase cambiada, cualquiera de los dos lanzaba una excepción y la app
//! abortaba (14-dic, `tsuba-2026-12-14-055023.ips`).
//!
//! Lleva su propio `main` (`harness = false`) porque AppKit pide el hilo principal. La ventana vive en un proceso hijo
//! que, si aborta, sale con `_exit` desde el manejador de SIGABRT: así macOS no muestra «… quit unexpectedly».

#[cfg(target_os = "macos")]
mod layout {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Rect {
        pub x: f32,
        pub y: f32,
        pub w: f32,
        pub h: f32,
    }
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/avisos/nativa.rs"]
mod nativa;

#[cfg(target_os = "macos")]
const HIJO: &str = "TSUBA_PRUEBA_AVISOS_CIERRE";

#[cfg(target_os = "macos")]
fn main() {
    if let Some(como) = std::env::var_os(HIJO) {
        hijo(&como.to_string_lossy());
        return;
    }
    // Los dos caminos por los que iced suelta la ventana: `window::close` con la pila vacía, y la salida de la app con
    // la ventana todavía abierta. Y una ventana vuelta flotante dos veces: su clase de antes no puede ser el panel.
    for (como, que) in [
        (
            "cerrar",
            "la ventana de los avisos se cierra sin tumbar la app",
        ),
        (
            "salir",
            "la app sale con la ventana de los avisos abierta sin tumbarse",
        ),
        (
            "dos-veces",
            "la ventana vuelta flotante dos veces se cierra sin tumbar la app",
        ),
    ] {
        let estado =
            std::process::Command::new(std::env::current_exe().expect("el binario de la prueba"))
                .env(HIJO, como)
                .status()
                .expect("el proceso hijo arranca");
        assert!(
            estado.success(),
            "soltar la ventana flotante ({como}) tumbó el proceso ({estado})"
        );
        println!("{que}");
    }
}

#[cfg(target_os = "macos")]
fn hijo(como: &str) {
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
    use winit::window::{Window, WindowId};

    extern "C" fn sale(_: libc::c_int) {
        // SAFETY: `_exit` es segura dentro de un manejador de señales.
        unsafe { libc::_exit(134) }
    }
    // El aborto por la excepción, y la pila desbordada si `-close` se llamara a sí mismo: este en la pila aparte que Rust
    // ya le dio al hilo principal (`SA_ONSTACK`), porque en la desbordada no cabe ni el manejador.
    for senal in [libc::SIGABRT, libc::SIGSEGV, libc::SIGBUS] {
        // SAFETY: el manejador solo llama a `_exit`.
        unsafe {
            let mut accion: libc::sigaction = std::mem::zeroed();
            accion.sa_sigaction = sale as extern "C" fn(libc::c_int) as libc::sighandler_t;
            accion.sa_flags = libc::SA_ONSTACK;
            libc::sigaction(senal, &accion, std::ptr::null_mut());
        }
    }

    /// Las vueltas del run loop: en la primera se suelta la ventana; las que siguen vacían el autorelease pool, donde
    /// AppKit termina de liberarla.
    const VUELTAS: u32 = 10;

    struct Prueba {
        salir: bool,
        dos_veces: bool,
        ventana: Option<Window>,
        abierta: bool,
        vueltas: u32,
    }

    impl ApplicationHandler for Prueba {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.abierta {
                return;
            }
            self.abierta = true;
            // Como la abre iced con `ventana::nueva`: oculta, sin bordes y transparente.
            let atributos = Window::default_attributes()
                .with_title("tsuba-avisos")
                .with_visible(false)
                .with_decorations(false)
                .with_transparent(true);
            let ventana = event_loop
                .create_window(atributos)
                .expect("la ventana se abre");
            let w = nativa::de(&ventana).expect("la NSWindow de winit");
            nativa::flotante(&w);
            if self.dos_veces {
                nativa::flotante(&w);
            }
            // Como `ventana::mostrar`: al frente, transparente y vacía.
            nativa::mostrar(&w);
            event_loop.set_control_flow(ControlFlow::Poll);
            self.ventana = Some(ventana);
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if !self.abierta {
                return;
            }
            self.vueltas += 1;
            if self.salir {
                // Como `iced::exit()` con la ventana abierta: iced suelta todas sus ventanas y termina el ciclo, en la
                // misma vuelta.
                self.ventana = None;
                event_loop.exit();
                return;
            }
            // Como `window::close`: iced suelta su `Arc<winit::Window>`.
            self.ventana = None;
            if self.vueltas >= VUELTAS {
                event_loop.exit();
            }
        }
    }

    let mut eventos = EventLoop::builder();
    // Sin ícono en el Dock, sin menú y sin activar la app: la ventana, transparente y vacía, no se nota.
    eventos
        .with_activation_policy(ActivationPolicy::Prohibited)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(false);
    let eventos = eventos.build().expect("el ciclo de eventos");
    let mut prueba = Prueba {
        salir: como == "salir",
        dos_veces: como == "dos-veces",
        ventana: None,
        abierta: false,
        vueltas: 0,
    };
    eventos.run_app(&mut prueba).expect("el ciclo corre");
    assert!(prueba.abierta, "la ventana nunca se abrió");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
