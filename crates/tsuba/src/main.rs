//! Tsuba: la app.

mod acomodo;
mod agente_dibujo;
mod agente_vista;
mod agentes_vista;
mod ajustes;
mod app;
mod atlas;
mod avisos;
mod backend;
mod bindings;
mod brillo;
mod cajon;
mod capa_partida;
mod caras;
mod cells;
mod chrome;
mod comandos;
mod config;
mod destino;
mod dividers;
mod dossier;
mod entorno;
mod finder;
mod font;
mod frame;
mod git;
mod grabados;
mod grid;
mod header;
mod hojas;
mod icons;
mod idioma;
mod input;
mod keys;
mod lados;
mod layers;
mod layout;
mod look;
mod md;
#[cfg(feature = "medir")]
mod medir;
#[cfg(target_os = "macos")]
mod menu;
mod mesa;
mod metrics;
mod motion;
mod nombre_y_cara;
mod notice;
mod pagina;
mod palette;
mod panel_proyecto;
mod panel_vista;
mod paths;
mod plan_vista;
mod plugins;
mod preview;
mod prompt;
mod proyecto;
mod proyectos;
mod rail;
mod raster;
mod registro_dias;
mod registro_vista;
mod salir;
mod screen;
mod sheet_spec;
mod status;
mod tab_life;
mod tabs;
mod taisho_vista;
mod tema;
mod temas;
mod tinte;
mod tocable;
mod view;
mod vistazo;

use iced::{Color, theme, window};

use app::App;

/// Varias ventanas con `iced::daemon` (G8): la principal la abre `App::new` (con `window_settings`) y cada una se dibuja
/// y se titula según su id (`App::ventana`, `App::titulo`). Sin ventanas el daemon no sale solo: sale `App::quit`.
fn main() -> iced::Result {
    iced::daemon(App::new, App::update, App::ventana)
        // En la Mac, sin esperar a la pantalla: esa espera es en el hilo que atiende el teclado. La imagen no se corta,
        // porque macOS junta las ventanas antes de mostrarlas. En Linux sí podría cortarse: ahí se espera.
        .settings(iced::Settings {
            vsync: cfg!(not(target_os = "macos")),
            ..iced::Settings::default()
        })
        .title(App::titulo)
        .theme(App::tema_iced)
        // El fondo lo pone la placa (`frame::Plate`), translúcida: detrás se ve el escritorio.
        .style(|_, theme| theme::Style {
            background_color: Color::TRANSPARENT,
            text_color: theme.palette().text,
        })
        .subscription(App::subscription)
        // Sin MSAA: iced hace una pasada de toda la ventana por cada capa con figuras, y a 6K eran 40 ms de GPU por cuadro.
        .antialiasing(false)
        .font(look::SPACE_MONO)
        .font(look::FRAUNCES)
        .font(look::FRAUNCES_ITALIC)
        .font(look::SPACE_GROTESK)
        .font(look::SPACE_GROTESK_BOLD)
        .run()
}

/// En la Mac, la barra de título nativa, transparente y sin título: los semáforos quedan sobre la placa y la
/// ventana se redimensiona sola (ahí `drag_resize` no funciona). Se arrastra desde el encabezado (`frame::zone_at`).
#[cfg(target_os = "macos")]
fn window_settings() -> window::Settings {
    window::Settings {
        transparent: true,
        // Desenfoque obligatorio: la terminal se funde con la placa y sin él se leerían las ventanas de atrás. En la
        // Mac lo hace winit; en Linux solo con `org_kde_kwin_blur_manager`, que Hyprland no tiene: ahí lo pone
        // `decoration:blur` de hyprland.conf, y `scripts/linux/tsuba.conf` solo dejó de apagarlo para Tsuba.
        blur: true,
        decorations: true,
        // El cierre pasa por la app (`Message::CloseRequested`): se despide de sus plugins antes de salir.
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific {
            title_hidden: true,
            titlebar_transparent: true,
            fullsize_content_view: true,
        },
        ..window::Settings::default()
    }
}

/// En Linux, sin decoraciones: la forma es la de la placa y el arrastre lo hace la app (`frame::zone_at`). La clase
/// `tsuba` es la que busca `scripts/linux/tsuba.conf`.
#[cfg(not(target_os = "macos"))]
fn window_settings() -> window::Settings {
    window::Settings {
        transparent: true,
        // Ver la de la Mac: aquí solo con `org_kde_kwin_blur_manager`; en Hyprland, `decoration:blur` de
        // hyprland.conf (`tsuba.conf` ya no lo apaga).
        blur: true,
        decorations: false,
        // El cierre pasa por la app (`Message::CloseRequested`): se despide de sus plugins antes de salir.
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific {
            application_id: "tsuba".into(),
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_the_window_goes_through_the_app() {
        // Sin esto, iced cierra la ventana solo y la app no alcanza a despedirse de sus plugins (`App::quit`).
        assert!(!window_settings().exit_on_close_request);
    }

    #[test]
    fn the_window_blurs_what_is_behind() {
        // La terminal se funde con la placa: sin desenfoque se leerían las ventanas de atrás.
        let settings = window_settings();
        assert!(settings.transparent && settings.blur);
    }
}
