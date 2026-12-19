-- Las reglas de Tsuba para Hyprland con la config en Lua (0.57, la de Ryoku). Van al final de
-- `~/.config/hypr/user.lua`; luego `luac -p ~/.config/hypr/user.lua` y `ryoku wm act config.reload`.

-- --- Tsuba (terminal, ~/Sites/tsuba) ---------------------------------------
-- Antes en ~/Sites/tsuba/scripts/linux/tsuba.conf, que con la config en Lua ya no
-- se carga. Agregadas el 19-dic-2026.
--
-- La placa de Tsuba es transparente y la dibuja ella: sin borde ni sombra del
-- compositor. Las esquinas sí van redondeadas, como las demás ventanas de Ryoku.
hl.window_rule({
    name        = "tsuba-placa",
    match       = { class = "^tsuba$" },
    border_size = 0,
    no_shadow   = true,
})

-- La ventana de Ajustes (Ctrl+,) flota en medio; su título sigue al idioma.
hl.window_rule({
    name   = "tsuba-ajustes",
    match  = { class = "^tsuba$", title = "^(Ajustes|Settings)$" },
    float  = true,
    center = true,
})

-- La pila de avisos (permisos de Claude, «terminó»): flota, se queda en todos
-- los escritorios, no toma el foco al abrirse (sí al hacerle clic, para sus
-- botones) y entre una fila y otra se ve lo de atrás tal cual.
hl.window_rule({
    name             = "tsuba-avisos",
    match            = { class = "^tsuba$", title = "^tsuba-avisos$" },
    float            = true,
    pin              = true,
    no_initial_focus = true,
    no_blur          = true,
    no_anim          = true,
})

-- La posición y el alto no son de las reglas: Tsuba se los pide a Hyprland por
-- su socket al abrir la pila y cada vez que crece (crates/tsuba/src/avisos/
-- hyprland.rs). Una ventana flotante no puede agrandarse sola en Hyprland.
