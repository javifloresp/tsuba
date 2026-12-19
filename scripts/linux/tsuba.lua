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

-- Las reglas no tienen posición: al abrirse, la pila se cuelga arriba a la
-- derecha del monitor, a 14 px de la orilla y bajo la barra. Al crecer,
-- Hyprland deja quieta su esquina de arriba.
hl.on("window.open", function(win)
    if not win or win.class ~= "tsuba" or win.title ~= "tsuba-avisos" then return end
    local mon = win.monitor
    if not mon then return end
    local scale = mon.scale or 1
    local mw = mon.width / scale
    if (mon.transform or 0) % 2 == 1 then mw = mon.height / scale end
    local r = mon.reserved
    local ancho = 360
    local x = mon.x + mw - r.right - 14 - ancho
    local y = mon.y + r.top + 14
    hl.dispatch(hl.dsp.window.move({
        x = math.floor(x + 0.5), y = math.floor(y + 0.5), window = "address:" .. win.address,
    }))
end)
