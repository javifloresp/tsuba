//! Envoltura segura de libghostty-vt: escribir bytes, cambiar tamaño, recoger lo que contestó y
//! leer las filas para dibujarlas.

use std::ffi::{c_int, c_void};
use std::mem;
use std::ptr::{self, NonNull};

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::cell::{Attrs, Cell, Cursor, CursorStyle, Scrollbar, Width};
use crate::effects::{self, Effects, Event};
use crate::ffi;
use crate::imagenes;
use crate::input::{
    Key, KeyAction, KeyInput, Mods, MouseAction, MouseButton, MouseInput, PasteRejected, WheelInput,
};
use crate::msg::Scroll;
use crate::palette::{Palette, Rgb, palette256};

/// Tamaño de la rejilla en celdas y de cada celda en píxeles físicos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_w: u32,
    pub cell_h: u32,
}

/// Código `GhosttyResult` distinto de éxito.
#[derive(Debug)]
pub struct VtError(pub i32);

pub(crate) fn check(r: ffi::GhosttyResult) -> Result<(), VtError> {
    if r == ffi::GHOSTTY_SUCCESS {
        Ok(())
    } else {
        Err(VtError(r))
    }
}

fn rgb([r, g, b]: Rgb) -> ffi::GhosttyColorRgb {
    ffi::GhosttyColorRgb { r, g, b }
}

/// Un `GhosttyTerminal`. No es `Send` (por el puntero crudo): vive y muere en el hilo de su panel.
pub struct Vt {
    terminal: ffi::GhosttyTerminal,
    /// El userdata de los callbacks. Sale de `Box::leak` para que su dirección no cambie y para
    /// que nadie más lo tome como préstamo único; Drop lo libera después del terminal. Solo se toca
    /// fuera de las llamadas que pueden disparar callbacks.
    effects: NonNull<Effects>,
    /// Copia del terminal para dibujar, con su iterador de filas y el de celdas. Se crean una vez;
    /// Drop los libera antes que al terminal.
    state: ffi::GhosttyRenderState,
    rows: ffi::GhosttyRenderStateRowIterator,
    cells: ffi::GhosttyRenderStateRowCells,
    /// La última fila leída, una celda por columna.
    row: Vec<Cell>,
    /// Búfer del cluster en UTF-8; crece cuando uno no cabe.
    utf8: Vec<u8>,
    /// La paleta que tiene puesta.
    palette: Palette,
    /// Tinta y fondo por omisión de la última actualización (OSC 10 y 11 los cambian).
    default_fg: Rgb,
    default_bg: Rgb,
    /// El codificador de teclas y el evento que se rellena en cada tecla; se crean una vez.
    encoder: ffi::GhosttyKeyEncoder,
    key_event: ffi::GhosttyKeyEvent,
    /// Lo mismo para el ratón.
    mouse_encoder: ffi::GhosttyMouseEncoder,
    mouse_event: ffi::GhosttyMouseEvent,
    /// Dónde empezó el arrastre, rastreado: sigue a su celda aunque el contenido suba (salida
    /// nueva con la vista al final, la rueda, un reacomodo). NULL si no hay arrastre. Es nuestro:
    /// se libera al soltar, al empezar otro y en Drop, antes que el terminal.
    anchor: ffi::GhosttyTrackedGridRef,
    /// El ancla es de la pantalla alterna. Si la pantalla cambia a media selección, el ancla queda
    /// en la otra y no sirve para la activa.
    anchor_alt: bool,
    /// Se pidió limpiar el historial con el programa a media secuencia: se hace en cuanto la
    /// salida llegue a ground (`write`).
    clear_pending: bool,
    /// El iterador de las colocaciones de kitty, creado una vez. NULL si el protocolo no está (la biblioteca se
    /// compiló sin él, o no se pudo encender): entonces no hay imágenes.
    kitty: ffi::GhosttyKittyGraphicsPlacementIterator,
}

impl Vt {
    /// Crea el terminal con el tamaño dado y los colores por omisión de `palette`.
    pub fn new(size: GridSize, palette: &Palette) -> Result<Vt, VtError> {
        let mut vt = Vt {
            terminal: ptr::null_mut(),
            effects: NonNull::from(Box::leak(Box::new(Effects::new(size)))),
            state: ptr::null_mut(),
            rows: ptr::null_mut(),
            cells: ptr::null_mut(),
            row: Vec::with_capacity(usize::from(size.cols)),
            utf8: vec![0; 16],
            palette: *palette,
            default_fg: palette.fg,
            default_bg: palette.bg,
            encoder: ptr::null_mut(),
            key_event: ptr::null_mut(),
            mouse_encoder: ptr::null_mut(),
            mouse_event: ptr::null_mut(),
            anchor: ptr::null_mut(),
            anchor_alt: false,
            clear_pending: false,
            kitty: ptr::null_mut(),
        };
        // Si algo falla a medias, Drop libera lo que sí se creó (los free aceptan NULL).
        unsafe {
            check(ffi::ghostty_terminal_new(
                ptr::null(),
                &mut vt.terminal,
                size.cols,
                size.rows,
            ))?;
            effects::install(vt.terminal, vt.effects.as_ptr())?;
            vt.put_colors(palette)?;
            // Clusters Unicode (modo 2027) desde el arranque, como Ghostty con su
            // `grapheme-width-method = unicode` de omisión: sin él, una familia unida con ZWJ se
            // reparte en varias celdas. Como valor por omisión, también sobrevive a RIS.
            let clusters = ffi::GhosttyTerminalModeConfig {
                mode: ffi::GHOSTTY_MODE_GRAPHEME_CLUSTER,
                value: true,
            };
            check(ffi::ghostty_terminal_set(
                vt.terminal,
                ffi::GHOSTTY_TERMINAL_OPT_MODE_DEFAULT,
                (&raw const clusters).cast(),
            ))?;
            check(ffi::ghostty_render_state_new(ptr::null(), &mut vt.state))?;
            check(ffi::ghostty_render_state_row_iterator_new(
                ptr::null(),
                &mut vt.rows,
            ))?;
            check(ffi::ghostty_render_state_row_cells_new(
                ptr::null(),
                &mut vt.cells,
            ))?;
            check(ffi::ghostty_key_encoder_new(ptr::null(), &mut vt.encoder))?;
            check(ffi::ghostty_key_event_new(ptr::null(), &mut vt.key_event))?;
            check(ffi::ghostty_mouse_encoder_new(
                ptr::null(),
                &mut vt.mouse_encoder,
            ))?;
            check(ffi::ghostty_mouse_event_new(
                ptr::null(),
                &mut vt.mouse_event,
            ))?;
            // Sin imágenes, el resto del terminal funciona igual: un fallo aquí no es del terminal.
            if imagenes::encender(vt.terminal)
                && ffi::ghostty_kitty_graphics_placement_iterator_new(ptr::null(), &mut vt.kitty)
                    != ffi::GHOSTTY_SUCCESS
            {
                vt.kitty = ptr::null_mut();
            }
        }
        // `ghostty_terminal_new` no recibe el tamaño de la celda; el resize lo deja puesto.
        vt.resize(size)?;
        Ok(vt)
    }

    /// Cambia los colores por omisión por los de `palette`. Lo ya escrito se vuelve a resolver, con todas las filas
    /// sucias; lo que el programa puso él mismo (OSC 4, 10, 11 y 12) y los RGB directos se quedan. Con la misma paleta
    /// no hace nada.
    pub fn set_palette(&mut self, palette: &Palette) {
        // Solo puede faltar memoria: entonces sigue la de antes.
        if *palette == self.palette || self.put_colors(palette).is_err() {
            return;
        }
        self.palette = *palette;
        self.default_fg = palette.fg;
        self.default_bg = palette.bg;
    }

    /// Le da a libghostty los colores por omisión. Los 256 van primero: son los únicos que piden memoria, y si falta no
    /// cambia ninguno.
    fn put_colors(&mut self, palette: &Palette) -> Result<(), VtError> {
        let colors = palette256(&palette.ansi).map(rgb);
        check(unsafe {
            ffi::ghostty_terminal_set(
                self.terminal,
                ffi::GHOSTTY_TERMINAL_OPT_COLOR_PALETTE,
                (&raw const colors).cast(),
            )
        })?;
        for (option, color) in [
            (ffi::GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, palette.fg),
            (ffi::GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, palette.bg),
            (ffi::GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, palette.cursor),
        ] {
            let color = rgb(color);
            check(unsafe {
                ffi::ghostty_terminal_set(self.terminal, option, (&raw const color).cast())
            })?;
        }
        Ok(())
    }

    pub fn write(&mut self, mut bytes: &[u8]) {
        if self.clear_pending {
            // Lo justo para que el programa termine su secuencia; luego va la limpieza y después
            // el resto.
            let mut consumed = 0;
            let result = unsafe {
                ffi::ghostty_terminal_vt_write_until_ground(
                    self.terminal,
                    bytes.as_ptr(),
                    bytes.len(),
                    &mut consumed,
                )
            };
            if result != ffi::GHOSTTY_SUCCESS {
                // NO_VALUE: se consumió todo y sigue a media secuencia.
                return;
            }
            self.clear_pending = false;
            self.clear_history_now();
            bytes = &bytes[consumed..];
        }
        self.write_raw(bytes);
    }

    fn write_raw(&mut self, bytes: &[u8]) {
        unsafe { ffi::ghostty_terminal_vt_write(self.terminal, bytes.as_ptr(), bytes.len()) }
    }

    /// Las colocaciones de kitty que se ven ahora, con sus píxeles (`imagenes::leer`). `None` si el protocolo no está
    /// encendido en este terminal.
    pub(crate) fn imagenes(
        &mut self,
        cache: &mut std::collections::HashMap<u64, (u32, u32, std::sync::Arc<[u8]>)>,
    ) -> Option<Vec<imagenes::Leida>> {
        if self.kitty.is_null() {
            return None;
        }
        // SAFETY: el terminal y el iterador son de este `Vt`, y nadie le escribe mientras tanto (`&mut self`).
        Some(unsafe { imagenes::leer(self.terminal, self.kitty, cache) })
    }

    /// Los píxeles de la celda solo sirven para protocolos de imagen y reportes de tamaño.
    pub fn resize(&mut self, size: GridSize) -> Result<(), VtError> {
        // Antes del resize: el modo 2048 puede pedir el tamaño desde adentro.
        let old = mem::replace(&mut self.effects_mut().size, size);
        let result = unsafe {
            check(ffi::ghostty_terminal_resize(
                self.terminal,
                size.cols,
                size.rows,
                size.cell_w,
                size.cell_h,
            ))
        };
        if result.is_err() {
            self.effects_mut().size = old;
        }
        result
    }

    /// Lo que hay que escribirle al PTY, en orden.
    pub fn take_pty_output(&mut self) -> Vec<u8> {
        mem::take(&mut self.effects_mut().pty)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.effects_mut().events)
    }

    /// Modo 2026 activo: el programa pidió que no se dibuje hasta que termine.
    pub fn render_held(&self) -> bool {
        self.effects().held
    }

    /// Suelta la salida sincronizada (el terminal no tiene reloj; quien llama decide el tiempo
    /// límite). Cambiar el modo a mano no dispara RENDER_HOLD, así que `held` se apaga aquí.
    pub fn release_render_hold(&mut self) {
        let mode = ffi::GhosttyTerminalModeConfig {
            mode: ffi::GHOSTTY_MODE_SYNC_OUTPUT,
            value: false,
        };
        let result = unsafe {
            ffi::ghostty_terminal_set(
                self.terminal,
                ffi::GHOSTTY_TERMINAL_OPT_MODE,
                (&raw const mode).cast(),
            )
        };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
        self.effects_mut().held = false;
    }

    /// Entrega cada fila sucia `(y, celdas)` en orden, con exactamente `cols` celdas (los
    /// espaciadores incluidos, así que la columna es el índice), y al final deja todo limpio.
    ///
    /// Si libghostty falla (se quedó sin memoria), se corta sin limpiar: la siguiente llamada
    /// vuelve a entregar todo lo sucio.
    pub fn for_each_dirty_row(&mut self, mut f: impl FnMut(u16, &[Cell])) {
        if self.update().is_err() {
            return;
        }
        let mut y = 0u16;
        while unsafe { ffi::ghostty_render_state_row_iterator_next_dirty(self.rows, &mut y) } {
            if self.read_row().is_err() {
                return;
            }
            f(y, &self.row);
        }
        let result = unsafe { ffi::ghostty_render_state_clean(self.state) };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
    }

    /// El cursor según la última actualización (`for_each_dirty_row`); `None` si está oculto o
    /// fuera de la vista.
    pub fn cursor(&self) -> Option<Cursor> {
        let mut c: ffi::GhosttyRenderStateCursor = unsafe { mem::zeroed() };
        c.size = size_of::<ffi::GhosttyRenderStateCursor>();
        let result = unsafe {
            ffi::ghostty_render_state_get(
                self.state,
                ffi::GHOSTTY_RENDER_STATE_DATA_CURSOR,
                (&raw mut c).cast(),
            )
        };
        if result != ffi::GHOSTTY_SUCCESS || !c.visible || !c.viewport_has_value {
            return None;
        }
        let style = match c.visual_style {
            ffi::GHOSTTY_RENDER_STATE_CURSOR_VISUAL_STYLE_BAR => CursorStyle::Bar,
            ffi::GHOSTTY_RENDER_STATE_CURSOR_VISUAL_STYLE_UNDERLINE => CursorStyle::Underline,
            ffi::GHOSTTY_RENDER_STATE_CURSOR_VISUAL_STYLE_BLOCK_HOLLOW => CursorStyle::Hollow,
            // BLOCK, y cualquier estilo que una versión futura agregue.
            _ => CursorStyle::Block,
        };
        Some(Cursor {
            x: c.viewport_x,
            y: c.viewport_y,
            style,
            blinking: c.blinking,
            wide: c.wide_tail,
        })
    }

    /// Posición de la vista en el historial. Se lee del terminal en vivo: el render state no la
    /// guarda y libghostty no avisa cuando cambia.
    pub fn scrollbar(&self) -> Scrollbar {
        let mut sb = ffi::GhosttyTerminalScrollbar::default();
        let result = unsafe {
            ffi::ghostty_terminal_get(
                self.terminal,
                ffi::GHOSTTY_TERMINAL_DATA_SCROLLBAR,
                (&raw mut sb).cast(),
            )
        };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
        Scrollbar {
            total: sb.total,
            offset: sb.offset,
            len: sb.len,
        }
    }

    /// Los bytes que manda la tecla según el estado del terminal; vacío si no manda nada (un
    /// modificador solo, o soltar una tecla sin el protocolo de Kitty).
    pub fn encode_key(&mut self, k: &KeyInput) -> Vec<u8> {
        // La app los filtra (event.h:430-447); aquí solo se comprueba.
        debug_assert!(
            k.text.as_deref().is_none_or(|t| !t
                .chars()
                .any(|c| c < ' ' || c == '\u{7f}' || ('\u{f700}'..='\u{f8ff}').contains(&c))),
            "texto de tecla con controles: {:?}",
            k.text
        );
        let action = match k.action {
            KeyAction::Release => 0,
            KeyAction::Press => 1,
            KeyAction::Repeat => 2,
        };
        let text = k.text.as_deref().unwrap_or("");
        let option_as_alt = ffi::GHOSTTY_OPTION_AS_ALT_FALSE;
        // Los que se gastaron en escribir el texto: sin decirlo, con el protocolo de Kitty «:» saldría como ⇧ y su tecla.
        let escriben = if cfg!(target_os = "macos") {
            Mods::SHIFT | Mods::ALT
        } else {
            Mods::SHIFT
        };
        // El espacio no: con ⇧ o ⌥ sigue siendo espacio, y nvim distingue `<S-Space>` y `<M-Space>`. ⌥ con una letra sí,
        // porque así se escriben «@» y «{» en un teclado latinoamericano (como Ghostty con option-as-alt apagado).
        let espacio = text.chars().all(|c| c == ' ' || c == '\u{a0}');
        let gastados = if text.is_empty() || espacio {
            0
        } else {
            k.mods.0 & escriben
        };
        unsafe {
            // Copia DECCKM, el teclado numérico, 1036, modifyOtherKeys y los flags de Kitty: es
            // una copia, no un enlace, así que va antes de cada tecla. Deja option-as-alt en
            // FALSE; se pone explícito para que Option siga escribiendo acentos y «ñ».
            ffi::ghostty_key_encoder_setopt_from_terminal(self.encoder, self.terminal);
            ffi::ghostty_key_encoder_setopt(
                self.encoder,
                ffi::GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT,
                (&raw const option_as_alt).cast(),
            );
            ffi::ghostty_key_event_set_action(self.key_event, action);
            ffi::ghostty_key_event_set_key(self.key_event, k.key as c_int);
            ffi::ghostty_key_event_set_mods(self.key_event, k.mods.0);
            ffi::ghostty_key_event_set_consumed_mods(self.key_event, gastados);
            // El evento no copia el texto: `k` lo mantiene vivo hasta el encode, y al final se
            // quita para que no quede apuntando a nada.
            ffi::ghostty_key_event_set_utf8(self.key_event, text.as_ptr(), text.len());
            ffi::ghostty_key_event_set_unshifted_codepoint(
                self.key_event,
                k.unshifted.map_or(0, u32::from),
            );
        }
        let mut buf = [0u8; 128];
        let mut len = 0;
        let out = match unsafe {
            ffi::ghostty_key_encoder_encode(
                self.encoder,
                self.key_event,
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        } {
            ffi::GHOSTTY_SUCCESS => buf[..len].to_vec(),
            // `len` trae lo que hace falta.
            ffi::GHOSTTY_OUT_OF_SPACE => {
                let mut big = vec![0u8; len];
                let result = unsafe {
                    ffi::ghostty_key_encoder_encode(
                        self.encoder,
                        self.key_event,
                        big.as_mut_ptr(),
                        big.len(),
                        &mut len,
                    )
                };
                big.truncate(if result == ffi::GHOSTTY_SUCCESS {
                    len
                } else {
                    0
                });
                big
            }
            _ => Vec::new(),
        };
        unsafe { ffi::ghostty_key_event_set_utf8(self.key_event, ptr::null(), 0) };
        out
    }

    /// Pega `text` según el estado del terminal: entre corchetes si el programa pidió el 2004, o
    /// con `\n` cambiado por `\r` si no. La salida queda en `take_pty_output`. Si el texto podría
    /// inyectar órdenes no escribe nada y devuelve `Err`, salvo con `force`.
    pub fn paste(&mut self, text: &str, force: bool) -> Result<(), PasteRejected> {
        const MIME: &str = "text/plain";
        // Un pegado de texto lee la primera representación de texto; con cero no pega nada.
        let mime = ffi::GhosttyString {
            ptr: MIME.as_ptr(),
            len: MIME.len(),
        };
        let data = text.as_bytes();
        let paste = ffi::GhosttyPaste {
            size: size_of::<ffi::GhosttyPaste>(),
            location: ffi::GHOSTTY_CLIPBOARD_LOCATION_STANDARD,
            // TEXT nunca se vuelve un evento de pegado de Kitty (5522): siempre se escribe.
            source: ffi::GHOSTTY_PASTE_SOURCE_TEXT,
            mimes: &raw const mime,
            mimes_len: 1,
            reader: ffi::GhosttyMimeReader {
                read: Some(read_text),
                userdata: (&raw const data).cast_mut().cast(),
            },
            allow_unsafe: force,
        };
        match unsafe {
            ffi::ghostty_terminal_paste(self.terminal, &raw const paste, ptr::null_mut())
        } {
            ffi::GHOSTTY_REJECTED => Err(PasteRejected),
            result => {
                // Sin memoria no se escribió nada y no hay a quién preguntarle; lo demás sería un
                // error nuestro (INVALID_VALUE: sin WRITE_PTY o sin lector).
                debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
                Ok(())
            }
        }
    }

    /// Avisa al programa que el panel ganó o perdió el foco, solo si lo pidió (modo 1004). La
    /// salida queda en `take_pty_output`.
    pub fn focus(&mut self, gained: bool) {
        if !self.mode(ffi::GHOSTTY_MODE_FOCUS_EVENT) {
            return;
        }
        let event = if gained {
            ffi::GHOSTTY_FOCUS_GAINED
        } else {
            ffi::GHOSTTY_FOCUS_LOST
        };
        let mut buf = [0u8; 8];
        let mut len = 0;
        let result =
            unsafe { ffi::ghostty_focus_encode(event, buf.as_mut_ptr(), buf.len(), &mut len) };
        if result == ffi::GHOSTTY_SUCCESS {
            self.effects_mut().pty.extend_from_slice(&buf[..len]);
        }
    }

    /// Lleva la vista al final del historial. Ni el teclado ni el pegado lo hacen solos
    /// (paste.h:181-182). Todas las filas quedan sucias.
    pub fn scroll_to_bottom(&mut self) {
        let bottom = ffi::GhosttyTerminalScrollViewport {
            tag: ffi::GHOSTTY_SCROLL_VIEWPORT_BOTTOM,
            value: [0; 2],
        };
        unsafe { ffi::ghostty_terminal_scroll_viewport(self.terminal, bottom) }
    }

    /// Lleva la vista al inicio del historial. Solo para pruebas; la Task 6 trae el desplazamiento.
    #[cfg(test)]
    pub(crate) fn scroll_to_top(&mut self) {
        let top = ffi::GhosttyTerminalScrollViewport {
            tag: 0, // GHOSTTY_SCROLL_VIEWPORT_TOP
            value: [0; 2],
        };
        unsafe { ffi::ghostty_terminal_scroll_viewport(self.terminal, top) }
    }

    /// Un evento del ratón. Si el programa pidió el ratón y no viene Shift, se codifica para él
    /// (la salida queda en `take_pty_output`); si no, maneja la selección.
    pub fn mouse(&mut self, m: &MouseInput) {
        if self.mouse_tracking() && m.mods.0 & Mods::SHIFT == 0 {
            let button = m.button.map(|b| match b {
                MouseButton::Left => ffi::GHOSTTY_MOUSE_BUTTON_LEFT,
                MouseButton::Right => ffi::GHOSTTY_MOUSE_BUTTON_RIGHT,
                MouseButton::Middle => ffi::GHOSTTY_MOUSE_BUTTON_MIDDLE,
            });
            let action = match m.action {
                MouseAction::Press => ffi::GHOSTTY_MOUSE_ACTION_PRESS,
                MouseAction::Release => ffi::GHOSTTY_MOUSE_ACTION_RELEASE,
                MouseAction::Motion => ffi::GHOSTTY_MOUSE_ACTION_MOTION,
            };
            // En un movimiento, `button` es el que sigue apretado (modo 1002).
            let pressed = m.button.is_some() && m.action != MouseAction::Release;
            self.encode_mouse(action, button, m.px, m.mods, pressed);
            return;
        }
        match (m.action, m.button) {
            (MouseAction::Press, Some(MouseButton::Left)) => match m.clicks {
                2 => self.select_at(m.cell, Self::word_at),
                3 => self.select_at(m.cell, Self::line_at),
                _ => {
                    self.clear_selection();
                    self.set_anchor(m.cell);
                }
            },
            (MouseAction::Motion, Some(MouseButton::Left)) => {
                let Some(start) = self.anchor_ref() else {
                    // La línea del ancla se fue (historial borrado o recortado) o cambió la
                    // pantalla: el arrastre termina sin tocar la selección.
                    self.drop_anchor();
                    return;
                };
                if let Some(end) = self.grid_ref(m.cell) {
                    self.install_selection(Some(&ffi::GhosttySelection {
                        size: size_of::<ffi::GhosttySelection>(),
                        start,
                        end,
                        rectangle: false,
                    }));
                }
            }
            (MouseAction::Release, Some(MouseButton::Left)) => self.drop_anchor(),
            // Derecho y medio no seleccionan; un movimiento sin botón tampoco.
            _ => {}
        }
    }

    /// La rueda: al programa si pidió el ratón; como flechas en la pantalla alterna con el modo
    /// 1007; si no, mueve la vista por el historial.
    pub fn wheel(&mut self, w: &WheelInput) {
        let up = w.lines < 0;
        let count = w.lines.unsigned_abs();
        if self.mouse_tracking() {
            let button = if up {
                ffi::GHOSTTY_MOUSE_BUTTON_FOUR
            } else {
                ffi::GHOSTTY_MOUSE_BUTTON_FIVE
            };
            for _ in 0..count {
                self.encode_mouse(
                    ffi::GHOSTTY_MOUSE_ACTION_PRESS,
                    Some(button),
                    w.px,
                    w.mods,
                    false,
                );
            }
        } else if self.alt_screen() && self.mode(ffi::GHOSTTY_MODE_ALT_SCROLL) {
            // Por el codificador de teclas, para que DECCKM y compañía cuenten.
            let arrow = KeyInput {
                key: if up { Key::ArrowUp } else { Key::ArrowDown },
                mods: Mods::default(),
                action: KeyAction::Press,
                text: None,
                unshifted: None,
            };
            let bytes = self.encode_key(&arrow);
            for _ in 0..count {
                self.effects_mut().pty.extend_from_slice(&bytes);
            }
        } else {
            self.scroll(Scroll::Lines(w.lines));
        }
    }

    /// Mueve la vista por el historial. Todas las filas quedan sucias.
    pub fn scroll(&mut self, s: Scroll) {
        let rows = i64::from(self.effects().size.rows);
        let (tag, delta) = match s {
            Scroll::Lines(n) => (ffi::GHOSTTY_SCROLL_VIEWPORT_DELTA, i64::from(n)),
            Scroll::Pages(n) => (ffi::GHOSTTY_SCROLL_VIEWPORT_DELTA, i64::from(n) * rows),
            Scroll::Top => (ffi::GHOSTTY_SCROLL_VIEWPORT_TOP, 0),
            Scroll::Bottom => (ffi::GHOSTTY_SCROLL_VIEWPORT_BOTTOM, 0),
        };
        // `delta` es el `intptr_t` (64 bits en las plataformas de Tsuba) al inicio de la unión,
        // en complemento a dos.
        let behavior = ffi::GhosttyTerminalScrollViewport {
            tag,
            value: [delta as u64, 0],
        };
        unsafe { ffi::ghostty_terminal_scroll_viewport(self.terminal, behavior) }
    }

    pub fn select_all(&mut self) {
        self.drop_anchor();
        let mut sel = empty_selection();
        if unsafe { ffi::ghostty_terminal_select_all(self.terminal, &mut sel) }
            == ffi::GHOSTTY_SUCCESS
        {
            self.install_selection(Some(&sel));
        }
    }

    pub fn clear_selection(&mut self) {
        self.drop_anchor();
        self.install_selection(None);
    }

    /// El texto seleccionado como lo copia Ghostty: plano, con las líneas partidas unidas y sin
    /// espacios al final. `None` si no hay selección o no tiene texto.
    pub fn copy(&mut self) -> Option<String> {
        let text = self.format_selection(ffi::GHOSTTY_FORMATTER_FORMAT_PLAIN, true, None)?;
        String::from_utf8(text).ok().filter(|t| !t.is_empty())
    }

    /// Borra el historial y deja la fila del cursor arriba, como Cmd+K. No hay función para eso;
    /// se arma como Termio.zig:597-636. Si el programa está a media secuencia, espera a que su
    /// salida llegue a ground (`write`) para no partírsela.
    pub fn clear_history(&mut self) {
        if self.alt_screen() {
            return;
        }
        if self.at_ground() {
            self.clear_history_now();
        } else {
            self.clear_pending = true;
        }
    }

    /// La vista sigue al final; `false` si se está viendo el historial.
    pub(crate) fn viewport_active(&self) -> bool {
        let mut active = true;
        let result = unsafe {
            ffi::ghostty_terminal_get(
                self.terminal,
                ffi::GHOSTTY_TERMINAL_DATA_VIEWPORT_ACTIVE,
                (&raw mut active).cast(),
            )
        };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
        active
    }

    fn clear_history_now(&mut self) {
        // En la pantalla alterna no: el programa perdería la cuenta de dónde está el cursor.
        if self.alt_screen() {
            return;
        }
        self.clear_selection();
        // Los dos son `uint16_t`.
        let x: u16 = unsafe { self.get(ffi::GHOSTTY_TERMINAL_DATA_CURSOR_X) };
        let y: u16 = unsafe { self.get(ffi::GHOSTTY_TERMINAL_DATA_CURSOR_Y) };
        // La fila del cursor con sus colores. Atajo aceptado: el prompt queda arriba aunque ocupe
        // más de una fila, y la tinta del cursor vuelve a la de omisión (el formato VT cierra cada
        // tramo con `ESC[0m`), como al empezar un prompt.
        let cols = self.effects().size.cols;
        let row = match (
            self.grid_ref_at(ffi::GHOSTTY_POINT_TAG_ACTIVE, (0, y)),
            self.grid_ref_at(ffi::GHOSTTY_POINT_TAG_ACTIVE, (cols - 1, y)),
        ) {
            (Some(start), Some(end)) => {
                let sel = ffi::GhosttySelection {
                    size: size_of::<ffi::GhosttySelection>(),
                    start,
                    end,
                    rectangle: false,
                };
                self.format_selection(ffi::GHOSTTY_FORMATTER_FORMAT_VT, false, Some(&sel))
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        // ED 2 va antes que ED 3: en un prompt marcado con OSC 133, ED 2 manda la pantalla al
        // historial (Terminal.zig:3697-3725), y ED 3 se lo lleva.
        let mut seq = b"\x1b[H\x1b[2J\x1b[3J".to_vec();
        seq.extend_from_slice(&row);
        seq.extend_from_slice(format!("\x1b[1;{}H", x + 1).as_bytes());
        self.write_raw(&seq);
    }

    /// Codifica un evento para el programa con el estado del terminal (modo y formato del
    /// ratón) y el tamaño actual. La salida queda en `take_pty_output`.
    fn encode_mouse(
        &mut self,
        action: c_int,
        button: Option<c_int>,
        (x, y): (f32, f32),
        mods: Mods,
        pressed: bool,
    ) {
        let size = self.effects().size;
        // libghostty rechaza una celda de 0 px y codificaría con el tamaño anterior.
        if size.cell_w == 0 || size.cell_h == 0 {
            return;
        }
        let screen_width = u32::from(size.cols).saturating_mul(size.cell_w);
        let screen_height = u32::from(size.rows).saturating_mul(size.cell_h);
        let (x, y) = (safe_px(x, screen_width), safe_px(y, screen_height));
        let geometry = ffi::GhosttyMouseEncoderSize {
            size: size_of::<ffi::GhosttyMouseEncoderSize>(),
            screen_width,
            screen_height,
            cell_width: size.cell_w,
            cell_height: size.cell_h,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        };
        let mut buf = [0u8; 128];
        let mut len = 0;
        let result = unsafe {
            // Solo copia el modo y el formato: el tamaño y los botones los pone uno.
            ffi::ghostty_mouse_encoder_setopt_from_terminal(self.mouse_encoder, self.terminal);
            ffi::ghostty_mouse_encoder_setopt(
                self.mouse_encoder,
                ffi::GHOSTTY_MOUSE_ENCODER_OPT_SIZE,
                (&raw const geometry).cast(),
            );
            ffi::ghostty_mouse_encoder_setopt(
                self.mouse_encoder,
                ffi::GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED,
                (&raw const pressed).cast(),
            );
            ffi::ghostty_mouse_event_set_action(self.mouse_event, action);
            match button {
                Some(b) => ffi::ghostty_mouse_event_set_button(self.mouse_event, b),
                None => ffi::ghostty_mouse_event_clear_button(self.mouse_event),
            }
            ffi::ghostty_mouse_event_set_mods(self.mouse_event, mods.0);
            ffi::ghostty_mouse_event_set_position(
                self.mouse_event,
                ffi::GhosttyMousePosition { x, y },
            );
            ffi::ghostty_mouse_encoder_encode(
                self.mouse_encoder,
                self.mouse_event,
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        };
        // La secuencia más larga (SGR con píxeles) mide unas decenas de bytes.
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
        if result == ffi::GHOSTTY_SUCCESS {
            self.effects_mut().pty.extend_from_slice(&buf[..len]);
        }
    }

    /// Deriva una selección (palabra o línea) bajo la celda y la instala.
    fn select_at(
        &mut self,
        cell: (u16, u16),
        derive: fn(&Self, ffi::GhosttyGridRef) -> Option<ffi::GhosttySelection>,
    ) {
        self.drop_anchor();
        let sel = self.grid_ref(cell).and_then(|r| derive(self, r));
        self.install_selection(sel.as_ref());
    }

    fn word_at(&self, grid_ref: ffi::GhosttyGridRef) -> Option<ffi::GhosttySelection> {
        let options = ffi::GhosttyTerminalSelectWordOptions {
            size: size_of::<ffi::GhosttyTerminalSelectWordOptions>(),
            grid_ref,
            boundary_codepoints: ptr::null(),
            boundary_codepoints_len: 0,
        };
        let mut sel = empty_selection();
        let result = unsafe {
            ffi::ghostty_terminal_select_word(self.terminal, &raw const options, &mut sel)
        };
        (result == ffi::GHOSTTY_SUCCESS).then_some(sel)
    }

    fn line_at(&self, grid_ref: ffi::GhosttyGridRef) -> Option<ffi::GhosttySelection> {
        let options = ffi::GhosttyTerminalSelectLineOptions {
            size: size_of::<ffi::GhosttyTerminalSelectLineOptions>(),
            grid_ref,
            whitespace: ptr::null(),
            whitespace_len: 0,
            semantic_prompt_boundary: false,
        };
        let mut sel = empty_selection();
        let result = unsafe {
            ffi::ghostty_terminal_select_line(self.terminal, &raw const options, &mut sel)
        };
        (result == ffi::GHOSTTY_SUCCESS).then_some(sel)
    }

    /// Instala la selección (el terminal la copia) o la quita con `None`.
    fn install_selection(&mut self, sel: Option<&ffi::GhosttySelection>) {
        let value = sel.map_or(ptr::null(), |s| ptr::from_ref(s).cast());
        let result = unsafe {
            ffi::ghostty_terminal_set(self.terminal, ffi::GHOSTTY_TERMINAL_OPT_SELECTION, value)
        };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
    }

    /// Formatea `sel` (o la selección activa si es `None`); `None` si no hay selección.
    fn format_selection(
        &self,
        emit: c_int,
        trim_and_unwrap: bool,
        sel: Option<&ffi::GhosttySelection>,
    ) -> Option<Vec<u8>> {
        let options = ffi::GhosttyTerminalSelectionFormatOptions {
            size: size_of::<ffi::GhosttyTerminalSelectionFormatOptions>(),
            emit,
            unwrap: trim_and_unwrap,
            trim: true,
            selection: sel.map_or(ptr::null(), ptr::from_ref),
        };
        let mut out: *mut u8 = ptr::null_mut();
        let mut len = 0;
        let result = unsafe {
            ffi::ghostty_terminal_selection_format_alloc(
                self.terminal,
                ptr::null(),
                options,
                &mut out,
                &mut len,
            )
        };
        if result != ffi::GHOSTTY_SUCCESS {
            return None;
        }
        // Vacío viene como NULL y largo 0; `ghostty_free` acepta los dos.
        let bytes = if out.is_null() {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(out, len) }.to_vec()
        };
        unsafe { ffi::ghostty_free(ptr::null(), out, len) };
        Some(bytes)
    }

    /// Empieza un arrastre en la celda de la vista (ajustada a la rejilla), reemplazando el que
    /// hubiera.
    fn set_anchor(&mut self, cell: (u16, u16)) {
        self.drop_anchor();
        let (x, y) = self.clamp(cell);
        let point = ffi::GhosttyPoint {
            tag: ffi::GHOSTTY_POINT_TAG_VIEWPORT,
            value: ffi::GhosttyPointValue {
                coordinate: ffi::GhosttyPointCoordinate { x, y: u32::from(y) },
            },
        };
        let mut tracked = ptr::null_mut();
        // Sin memoria no hay arrastre: el clic solo quitó la selección.
        if unsafe { ffi::ghostty_terminal_grid_ref_track(self.terminal, point, &mut tracked) }
            == ffi::GHOSTTY_SUCCESS
        {
            self.anchor = tracked;
            self.anchor_alt = self.alt_screen();
        }
    }

    /// Dónde está el ancla ahora, como referencia sin rastrear (vale hasta la siguiente llamada
    /// que modifique el terminal). `None` si no hay arrastre, si su lugar se descartó o si es de
    /// la otra pantalla.
    fn anchor_ref(&self) -> Option<ffi::GhosttyGridRef> {
        if self.anchor.is_null() || self.anchor_alt != self.alt_screen() {
            return None;
        }
        let mut out = ffi::GhosttyGridRef {
            size: size_of::<ffi::GhosttyGridRef>(),
            node: ptr::null_mut(),
            x: 0,
            y: 0,
        };
        let result = unsafe { ffi::ghostty_tracked_grid_ref_snapshot(self.anchor, &mut out) };
        (result == ffi::GHOSTTY_SUCCESS).then_some(out)
    }

    fn drop_anchor(&mut self) {
        // Acepta NULL.
        unsafe { ffi::ghostty_tracked_grid_ref_free(self.anchor) };
        self.anchor = ptr::null_mut();
    }

    /// La referencia de una celda de la vista; la celda se ajusta a la rejilla.
    fn grid_ref(&self, cell: (u16, u16)) -> Option<ffi::GhosttyGridRef> {
        self.grid_ref_at(ffi::GHOSTTY_POINT_TAG_VIEWPORT, self.clamp(cell))
    }

    fn grid_ref_at(&self, tag: c_int, (x, y): (u16, u16)) -> Option<ffi::GhosttyGridRef> {
        let point = ffi::GhosttyPoint {
            tag,
            value: ffi::GhosttyPointValue {
                coordinate: ffi::GhosttyPointCoordinate { x, y: u32::from(y) },
            },
        };
        let mut out = ffi::GhosttyGridRef {
            size: size_of::<ffi::GhosttyGridRef>(),
            node: ptr::null_mut(),
            x: 0,
            y: 0,
        };
        let result = unsafe { ffi::ghostty_terminal_grid_ref(self.terminal, point, &mut out) };
        (result == ffi::GHOSTTY_SUCCESS).then_some(out)
    }

    /// La celda dentro de la rejilla: la app puede mandar una del borde de afuera.
    fn clamp(&self, (x, y): (u16, u16)) -> (u16, u16) {
        let size = self.effects().size;
        (x.min(size.cols - 1), y.min(size.rows - 1))
    }

    fn mouse_tracking(&self) -> bool {
        unsafe { self.get::<bool>(ffi::GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING) }
    }

    fn alt_screen(&self) -> bool {
        // `GhosttyTerminalScreen`, un enum de C.
        let screen: c_int = unsafe { self.get(ffi::GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN) };
        screen == ffi::GHOSTTY_TERMINAL_SCREEN_ALTERNATE
    }

    fn at_ground(&self) -> bool {
        unsafe { self.get::<bool>(ffi::GHOSTTY_TERMINAL_DATA_VT_GROUND) }
    }

    /// Un dato del terminal que no puede fallar.
    ///
    /// # Safety
    /// `T` tiene que ser el tipo que libghostty escribe para `data` (terminal.h:2551-2968).
    unsafe fn get<T: Default>(&self, data: c_int) -> T {
        let mut out = T::default();
        let result =
            unsafe { ffi::ghostty_terminal_get(self.terminal, data, (&raw mut out).cast()) };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
        out
    }

    /// El valor actual de un modo del terminal.
    fn mode(&self, mode: ffi::GhosttyMode) -> bool {
        let mut query = ffi::GhosttyTerminalModeConfig { mode, value: false };
        let result = unsafe {
            ffi::ghostty_terminal_get(
                self.terminal,
                ffi::GHOSTTY_TERMINAL_DATA_MODE,
                (&raw mut query).cast(),
            )
        };
        debug_assert_eq!(result, ffi::GHOSTTY_SUCCESS);
        query.value
    }

    /// Copia el terminal al render state, prepara el iterador de filas y lee los colores por
    /// omisión.
    fn update(&mut self) -> Result<(), VtError> {
        let mut fg = ffi::GhosttyColorRgb::default();
        let mut bg = ffi::GhosttyColorRgb::default();
        unsafe {
            check(ffi::ghostty_render_state_update(self.state, self.terminal))?;
            check(ffi::ghostty_render_state_get(
                self.state,
                ffi::GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR,
                (&raw mut self.rows).cast(),
            ))?;
            check(ffi::ghostty_render_state_get(
                self.state,
                ffi::GHOSTTY_RENDER_STATE_DATA_COLOR_FOREGROUND,
                (&raw mut fg).cast(),
            ))?;
            check(ffi::ghostty_render_state_get(
                self.state,
                ffi::GHOSTTY_RENDER_STATE_DATA_COLOR_BACKGROUND,
                (&raw mut bg).cast(),
            ))?;
        }
        self.default_fg = [fg.r, fg.g, fg.b];
        self.default_bg = [bg.r, bg.g, bg.b];
        Ok(())
    }

    /// Lee las celdas de la fila donde está el iterador y las deja en `self.row`.
    fn read_row(&mut self) -> Result<(), VtError> {
        self.row.clear();
        // La selección se lee una vez por fila, no una por celda (render.h:975-978).
        let mut sel = ffi::GhosttyRenderStateRowSelection {
            size: size_of::<ffi::GhosttyRenderStateRowSelection>(),
            start_x: 0,
            end_x: 0,
        };
        let selected = unsafe {
            check(ffi::ghostty_render_state_row_get(
                self.rows,
                ffi::GHOSTTY_RENDER_STATE_ROW_DATA_CELLS,
                (&raw mut self.cells).cast(),
            ))?;
            match ffi::ghostty_render_state_row_get(
                self.rows,
                ffi::GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION,
                (&raw mut sel).cast(),
            ) {
                ffi::GHOSTTY_SUCCESS => Some(usize::from(sel.start_x)..=usize::from(sel.end_x)),
                // La fila no toca la selección.
                ffi::GHOSTTY_NO_VALUE => None,
                r => return Err(VtError(r)),
            }
        };
        while unsafe { ffi::ghostty_render_state_row_cells_next(self.cells) } {
            let mut cell = self.read_cell()?;
            // Las celdas llegan en orden, espaciadores incluidos: el índice es la columna.
            cell.selected = selected
                .as_ref()
                .is_some_and(|cols| cols.contains(&self.row.len()));
            self.row.push(cell);
        }
        Ok(())
    }

    /// La celda donde está el iterador de celdas. libghostty resuelve la paleta en los colores
    /// pero no aplica el estilo (c/render.zig:863-895): el inverso y el invisible van aquí.
    fn read_cell(&mut self) -> Result<Cell, VtError> {
        let mut raw: ffi::GhosttyCell = 0;
        let mut wide: c_int = ffi::GHOSTTY_CELL_WIDE_NARROW;
        let mut styled = false;
        // Sin estilo propio vale el de omisión: todo en falso y sin subrayado.
        let mut style: ffi::GhosttyStyle = unsafe { mem::zeroed() };
        style.size = size_of::<ffi::GhosttyStyle>();
        unsafe {
            self.cell_get(ffi::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW, &mut raw)?;
            check(ffi::ghostty_cell_get(
                raw,
                ffi::GHOSTTY_CELL_DATA_WIDE,
                (&raw mut wide).cast(),
            ))?;
            self.cell_get(
                ffi::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING,
                &mut styled,
            )?;
            if styled {
                self.cell_get(ffi::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE, &mut style)?;
            }
        }
        let width = match wide {
            ffi::GHOSTTY_CELL_WIDE_WIDE => Width::Wide,
            ffi::GHOSTTY_CELL_WIDE_SPACER_TAIL | ffi::GHOSTTY_CELL_WIDE_SPACER_HEAD => {
                Width::Spacer
            }
            _ => Width::Narrow,
        };

        // Sin estilo no hay tinta propia; el fondo sí puede venir de la celda (borrar con color).
        let fg = if styled {
            self.cell_color(ffi::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR)?
        } else {
            None
        }
        .unwrap_or(self.default_fg);
        let bg = self.cell_color(ffi::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR)?;
        // SGR 7: sin fondo propio, el fondo por omisión pasa a ser la tinta.
        let (fg, bg) = if style.inverse {
            (bg.unwrap_or(self.default_bg), Some(fg))
        } else {
            (fg, bg)
        };

        let text = if width == Width::Spacer || style.invisible {
            SmolStr::default()
        } else {
            self.cell_text()
        };

        let mut attrs = 0;
        for (on, flag) in [
            (style.bold, Attrs::BOLD),
            (style.italic, Attrs::ITALIC),
            (style.faint, Attrs::FAINT),
            (style.strikethrough, Attrs::STRIKE),
        ] {
            if on {
                attrs |= flag;
            }
        }
        attrs |= match style.underline {
            ffi::GHOSTTY_SGR_UNDERLINE_NONE => 0,
            ffi::GHOSTTY_SGR_UNDERLINE_DOUBLE => Attrs::DOUBLE_UNDERLINE,
            // SINGLE, CURLY, DOTTED y DASHED se dibujan igual.
            _ => Attrs::UNDERLINE,
        };

        Ok(Cell {
            text,
            fg,
            bg,
            attrs: Attrs(attrs),
            width,
            // Lo pone `read_row` con el rango de la fila.
            selected: false,
        })
    }

    /// Un dato de la celda actual.
    ///
    /// # Safety
    /// `T` tiene que ser el tipo que libghostty escribe para `data`.
    unsafe fn cell_get<T>(&self, data: c_int, out: &mut T) -> Result<(), VtError> {
        check(unsafe {
            ffi::ghostty_render_state_row_cells_get(self.cells, data, (out as *mut T).cast())
        })
    }

    /// Color resuelto de la celda actual; `None` si usa el de omisión (INVALID_VALUE).
    fn cell_color(&self, data: c_int) -> Result<Option<Rgb>, VtError> {
        let mut c = ffi::GhosttyColorRgb::default();
        match unsafe {
            ffi::ghostty_render_state_row_cells_get(self.cells, data, (&raw mut c).cast())
        } {
            ffi::GHOSTTY_SUCCESS => Ok(Some([c.r, c.g, c.b])),
            ffi::GHOSTTY_INVALID_VALUE => Ok(None),
            r => Err(VtError(r)),
        }
    }

    /// El cluster de la celda actual en UTF-8; crece el búfer una vez si no cabe. Un codepoint
    /// que libghostty no puede codificar sale como U+FFFD, no como celda vacía.
    fn cell_text(&mut self) -> SmolStr {
        for _ in 0..2 {
            let mut buf = ffi::GhosttyBuffer {
                ptr: self.utf8.as_mut_ptr(),
                cap: self.utf8.len(),
                len: 0,
            };
            let result = unsafe {
                ffi::ghostty_render_state_row_cells_get(
                    self.cells,
                    ffi::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8,
                    (&raw mut buf).cast(),
                )
            };
            match result {
                ffi::GHOSTTY_SUCCESS => {
                    return SmolStr::new(String::from_utf8_lossy(&self.utf8[..buf.len]));
                }
                ffi::GHOSTTY_OUT_OF_SPACE => self.utf8.resize(buf.len, 0),
                _ => break,
            }
        }
        SmolStr::new_inline("\u{fffd}")
    }

    fn effects(&self) -> &Effects {
        // Los callbacks solo corren dentro de llamadas al terminal, y ninguna sucede con este
        // préstamo vivo.
        unsafe { self.effects.as_ref() }
    }

    fn effects_mut(&mut self) -> &mut Effects {
        unsafe { self.effects.as_mut() }
    }

    /// Texto de la fila `y` de la vista, sin tocar lo sucio. Solo para pruebas.
    #[cfg(test)]
    pub fn row_text(&mut self, y: u16) -> String {
        self.update().expect("ghostty_render_state_update falló");
        for _ in 0..=y {
            assert!(
                unsafe { ffi::ghostty_render_state_row_iterator_next(self.rows) },
                "la fila {y} está fuera de la vista"
            );
        }
        self.read_row().expect("no se pudo leer la fila");
        self.row.iter().map(|c| c.text.as_str()).collect()
    }
}

fn empty_selection() -> ffi::GhosttySelection {
    let grid_ref = ffi::GhosttyGridRef {
        size: size_of::<ffi::GhosttyGridRef>(),
        node: ptr::null_mut(),
        x: 0,
        y: 0,
    };
    ffi::GhosttySelection {
        size: size_of::<ffi::GhosttySelection>(),
        start: grid_ref,
        end: grid_ref,
        rectangle: false,
    }
}

/// Lector de `Vt::paste`: entrega el texto entero de una vez. `userdata` es un `*const &[u8]`
/// que vive durante `ghostty_terminal_paste`.
unsafe extern "C" fn read_text(
    userdata: *mut c_void,
    _: ffi::GhosttyString,
    writer: ffi::GhosttyWriter,
) -> bool {
    let data = unsafe { *userdata.cast::<&[u8]>() };
    match writer.write {
        Some(write) if !data.is_empty() => unsafe {
            write(writer.userdata, data.as_ptr(), data.len())
        },
        Some(_) => true,
        None => false,
    }
}

/// Tope de la posición: 2^24 es exacto en `f32` y queda lejos de `i32::MAX`.
const MAX_PX: f32 = 16_777_216.0;

/// Una posición que libghostty convierte a entero sin comportamiento indefinido: su `@intFromFloat`
/// (ReleaseFast, sin chequeos) corre antes de acotar a la rejilla (`size.zig`, `posToCell`) o sin
/// acotar (`posToPixels`). Se deja medio píxel por fuera para que lo que estaba fuera de la pantalla
/// siga fuera (un press ahí no se reporta; un release sí, en el borde) y NaN va a la esquina, para
/// no tirar un release y dejar un botón apretado.
fn safe_px(v: f32, extent: u32) -> f32 {
    if v.is_nan() {
        return 0.0;
    }
    v.clamp(-0.5, (extent as f32).min(MAX_PX) + 0.5)
}

impl Drop for Vt {
    fn drop(&mut self) {
        self.drop_anchor();
        unsafe {
            ffi::ghostty_kitty_graphics_placement_iterator_free(self.kitty);
            ffi::ghostty_mouse_event_free(self.mouse_event);
            ffi::ghostty_mouse_encoder_free(self.mouse_encoder);
            ffi::ghostty_key_event_free(self.key_event);
            ffi::ghostty_key_encoder_free(self.encoder);
            ffi::ghostty_render_state_row_cells_free(self.cells);
            ffi::ghostty_render_state_row_iterator_free(self.rows);
            ffi::ghostty_render_state_free(self.state);
            ffi::ghostty_terminal_free(self.terminal);
            drop(Box::from_raw(self.effects.as_ptr()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::HUESO;
    use crate::palette::tests::aztlan;
    use proptest::collection::vec;
    use proptest::prelude::*;

    fn size(cols: u16, rows: u16) -> GridSize {
        GridSize {
            cols,
            rows,
            cell_w: 8,
            cell_h: 16,
        }
    }

    #[test]
    fn vt_writes_text() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"hola");
        assert!(vt.row_text(0).starts_with("hola"));
    }

    #[test]
    fn vt_resize_keeps_content() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"a\r\nb");
        vt.resize(size(40, 10)).unwrap();
        assert_eq!(vt.row_text(0).trim_end(), "a");
        assert_eq!(vt.row_text(1).trim_end(), "b");
    }

    /// La fila `y` tras escribir `bytes` en un terminal nuevo de 20×4.
    fn row(bytes: &[u8], y: u16) -> Vec<Cell> {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(bytes);
        let mut out = None;
        vt.for_each_dirty_row(|row, cells| {
            if row == y {
                out = Some(cells.to_vec());
            }
        });
        out.expect("la fila debería estar sucia")
    }

    #[test]
    fn row_has_one_cell_per_column() {
        let cells = row("a界x".as_bytes(), 0);
        assert_eq!(cells.len(), 20);
        assert_eq!(cells[0].text, "a");
        assert_eq!(cells[1].text, "界");
        assert_eq!(cells[1].width, Width::Wide);
        assert_eq!(cells[2].width, Width::Spacer);
        assert_eq!(cells[2].text, "");
        assert_eq!(cells[3].text, "x");
        assert_eq!(cells[3].width, Width::Narrow);
    }

    #[test]
    fn sgr_palette_and_truecolor() {
        let cells = row(b"\x1b[31ma\x1b[0m\x1b[38;2;1;2;3mb\x1b[0m\x1b[41mc", 0);
        assert_eq!(cells[0].fg, [0xc4, 0x55, 0x3a]);
        assert_eq!(cells[0].bg, None);
        assert_eq!(cells[1].fg, [1, 2, 3]);
        assert_eq!(cells[2].fg, HUESO.fg);
        assert_eq!(cells[2].bg, Some([0xc4, 0x55, 0x3a]));
    }

    #[test]
    fn written_cells_take_the_new_palette() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"\x1b[31ma\x1b[38;2;1;2;3mb\x1b[0mc\x1b[41md\x1b[0;7me\r\n\x1b[0;31mabajo");
        dirty_rows(&mut vt);
        let otro = aztlan();
        vt.set_palette(&otro);
        // Nadie volvió a escribir: lo que ya estaba se resuelve con la paleta nueva.
        let rows = dirty_rows(&mut vt);
        assert_eq!(rows.len(), 4, "todas las filas se vuelven a dibujar");
        let row = &rows[0].1;
        assert_eq!(row[0].fg, otro.ansi[1]);
        assert_eq!(row[1].fg, [1, 2, 3], "un RGB directo no es de la paleta");
        assert_eq!((row[2].fg, row[2].bg), (otro.fg, None));
        assert_eq!(row[3].bg, Some(otro.ansi[1]));
        assert_eq!((row[4].fg, row[4].bg), (otro.bg, Some(otro.fg)));
        assert_eq!(rows[1].1[0].fg, otro.ansi[1]);
        // Y lo que se escribe después.
        vt.write(b"\r\n\x1b[31mx");
        assert_eq!(dirty_rows(&mut vt).last().unwrap().1[0].fg, otro.ansi[1]);
    }

    #[test]
    fn the_same_palette_redraws_nothing() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"hola");
        dirty_rows(&mut vt);
        vt.set_palette(&HUESO);
        assert_eq!(dirty_rows(&mut vt), []);
        vt.set_palette(&aztlan());
        assert_eq!(dirty_rows(&mut vt).len(), 4);
        vt.set_palette(&aztlan());
        assert_eq!(dirty_rows(&mut vt), []);
        vt.set_palette(&HUESO);
        assert_eq!(dirty_rows(&mut vt)[0].1[0].fg, HUESO.fg, "y de regreso");
    }

    #[test]
    fn colors_the_program_set_stay() {
        // OSC 4 (el rojo) y OSC 10 (la tinta) los puso el programa: el tema no se los quita.
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"\x1b]4;1;rgb:01/02/03\x07\x1b]10;rgb:04/05/06\x07\x1b[31ma\x1b[32mb\x1b[0mc");
        dirty_rows(&mut vt);
        let mut otro = aztlan();
        otro.ansi[2] = [7, 8, 9];
        vt.set_palette(&otro);
        let row = dirty_rows(&mut vt).remove(0).1;
        assert_eq!(row[0].fg, [1, 2, 3]);
        assert_eq!(row[1].fg, [7, 8, 9]);
        assert_eq!(row[2].fg, [4, 5, 6]);
        // Si los suelta (OSC 104 y 110), vuelven a los del tema de ahora.
        vt.write(b"\x1b]104\x07\x1b]110\x07");
        let row = dirty_rows(&mut vt).remove(0).1;
        assert_eq!((row[0].fg, row[2].fg), (otro.ansi[1], otro.fg));
    }

    #[test]
    fn the_palette_keeps_view_selection_and_screen() {
        // Con la vista en el historial y algo seleccionado.
        let mut vt = hundred_lines();
        vt.scroll(Scroll::Lines(-40));
        vt.mouse(&press((0, 2), 0, 2));
        let (barra, copiado) = (vt.scrollbar(), vt.copy());
        assert!(copiado.is_some());
        let seleccion = |vt: &mut Vt| -> Vec<(u16, usize)> {
            let filas = dirty_rows(vt);
            let en = |(y, c): &(u16, Vec<Cell>)| (*y, c.iter().filter(|c| c.selected).count());
            filas.iter().map(en).filter(|(_, n)| *n > 0).collect()
        };
        let antes = seleccion(&mut vt);
        assert_eq!(antes.len(), 1);
        vt.set_palette(&aztlan());
        assert_eq!(seleccion(&mut vt), antes);
        assert_eq!((vt.scrollbar(), vt.copy()), (barra, copiado));
        // En la pantalla alterna: sigue ahí, y la otra vuelve ya con los colores nuevos.
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"\x1b[31mshell\x1b[?1049h\x1b[H\x1b[31mvim\x1b[4 q");
        dirty_rows(&mut vt);
        let cursor = vt.cursor();
        assert_eq!(
            cursor.map(|c| (c.x, c.style)),
            Some((3, CursorStyle::Underline))
        );
        vt.set_palette(&aztlan());
        assert!(vt.alt_screen());
        assert!(vt.row_text(0).starts_with("vim"));
        assert_eq!(dirty_rows(&mut vt)[0].1[0].fg, aztlan().ansi[1]);
        // También el cursor, con la forma que pidió el programa.
        assert_eq!(vt.cursor(), cursor);
        vt.write(b"\x1b[?1049l");
        assert!(vt.row_text(0).starts_with("shell"));
        assert_eq!(dirty_rows(&mut vt)[0].1[0].fg, aztlan().ansi[1]);
    }

    #[test]
    fn inverse_swaps_with_defaults() {
        let cells = row(b"\x1b[7ma", 0);
        assert_eq!(cells[0].fg, [0x00, 0x00, 0x00]);
        assert_eq!(cells[0].bg, Some([0xcd, 0xc4, 0xba]));
    }

    #[test]
    fn attrs_survive() {
        let cells = row(b"\x1b[1;3;2;9ma\x1b[0m\x1b[4:3mb\x1b[0m\x1b[21mc", 0);
        assert_eq!(
            cells[0].attrs,
            Attrs(Attrs::BOLD | Attrs::ITALIC | Attrs::FAINT | Attrs::STRIKE)
        );
        assert_eq!(cells[1].attrs, Attrs(Attrs::UNDERLINE));
        assert_eq!(cells[2].attrs, Attrs(Attrs::DOUBLE_UNDERLINE));
        assert!(cells[3].attrs == Attrs::default());
    }

    #[test]
    fn invisible_has_no_text() {
        let cells = row(b"\x1b[8ma", 0);
        assert_eq!(cells[0].text, "");
    }

    #[test]
    fn graphemes_stay_in_one_cell() {
        let cells = row("👨\u{200d}👩\u{200d}👧x".as_bytes(), 0);
        assert_eq!(cells[0].text, "👨\u{200d}👩\u{200d}👧");
        assert_eq!(cells[0].width, Width::Wide);
        assert_eq!(cells[1].width, Width::Spacer);
        assert_eq!(cells[2].text, "x");

        let cells = row("e\u{301}".as_bytes(), 0);
        assert_eq!(cells[0].text, "e\u{301}");
        assert_eq!(cells[1].text, "");
    }

    #[test]
    fn cursor_style_from_decscusr() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"ab\x1b[6 q");
        vt.for_each_dirty_row(|_, _| {});
        let cursor = vt.cursor().unwrap();
        assert_eq!((cursor.x, cursor.y), (2, 0));
        assert_eq!(cursor.style, CursorStyle::Bar);
        assert!(!cursor.blinking);

        vt.write(b"\x1b[1 q");
        vt.for_each_dirty_row(|_, _| {});
        let cursor = vt.cursor().unwrap();
        assert_eq!(cursor.style, CursorStyle::Block);
        assert!(cursor.blinking);
    }

    #[test]
    fn only_dirty_rows_come_back() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"a\r\nb\r\nc");
        vt.for_each_dirty_row(|_, _| {});
        vt.write(b"\x1b[3;1Hx");
        let mut dirty = vec![];
        vt.for_each_dirty_row(|y, _| dirty.push(y));
        assert_eq!(dirty, vec![2]);
    }

    #[test]
    fn scrollbar_counts_history() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9");
        assert_eq!(
            vt.scrollbar(),
            Scrollbar {
                total: 10,
                offset: 6,
                len: 4
            }
        );
    }

    #[test]
    fn scroll_to_bottom_leaves_history() {
        let mut vt = Vt::new(size(20, 4), &HUESO).unwrap();
        vt.write(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9");
        assert!(vt.viewport_active());
        vt.scroll_to_top();
        assert!(!vt.viewport_active());
        assert_eq!(vt.scrollbar().offset, 0);
        vt.scroll_to_bottom();
        assert!(vt.viewport_active());
        assert_eq!(vt.scrollbar().offset, 6);
    }

    // Ratón, rueda, historial y selección (Task 6). Rejilla de 20×10 con celdas de 8×16.

    use crate::input::{Key, KeyAction, Mods, MouseAction, MouseButton};

    /// 100 líneas numeradas del 0 al 99; el cursor queda al final de la última.
    fn hundred_lines() -> Vt {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        let text: Vec<String> = (0..100).map(|i| i.to_string()).collect();
        vt.write(text.join("\r\n").as_bytes());
        vt
    }

    /// El centro de la celda en píxeles.
    fn px((x, y): (u16, u16)) -> (f32, f32) {
        (f32::from(x) * 8.0 + 4.0, f32::from(y) * 16.0 + 8.0)
    }

    fn mouse(
        action: MouseAction,
        button: Option<MouseButton>,
        cell: (u16, u16),
        mods: u16,
        clicks: u8,
    ) -> MouseInput {
        MouseInput {
            action,
            button,
            cell,
            px: px(cell),
            mods: Mods(mods),
            clicks,
        }
    }

    fn press(cell: (u16, u16), mods: u16, clicks: u8) -> MouseInput {
        mouse(
            MouseAction::Press,
            Some(MouseButton::Left),
            cell,
            mods,
            clicks,
        )
    }

    fn drag(cell: (u16, u16), mods: u16) -> MouseInput {
        mouse(MouseAction::Motion, Some(MouseButton::Left), cell, mods, 1)
    }

    fn release(cell: (u16, u16), mods: u16) -> MouseInput {
        mouse(MouseAction::Release, Some(MouseButton::Left), cell, mods, 1)
    }

    fn wheel(lines: i32, cell: (u16, u16)) -> WheelInput {
        WheelInput {
            lines,
            cell,
            px: px(cell),
            mods: Mods::default(),
        }
    }

    /// Las filas sucias, limpiándolas.
    fn dirty_rows(vt: &mut Vt) -> Vec<(u16, Vec<Cell>)> {
        let mut rows = vec![];
        vt.for_each_dirty_row(|y, cells| rows.push((y, cells.to_vec())));
        rows
    }

    #[test]
    fn wheel_scrolls_history_when_no_tracking() {
        let mut vt = hundred_lines();
        dirty_rows(&mut vt);
        assert_eq!(vt.scrollbar().offset, 90);
        vt.wheel(&wheel(-3, (0, 0)));
        assert_eq!(vt.scrollbar().offset, 87);
        assert!(vt.take_pty_output().is_empty());
        // La vista se movió: todas las filas se vuelven a dibujar.
        let rows: Vec<u16> = dirty_rows(&mut vt).into_iter().map(|(y, _)| y).collect();
        assert_eq!(rows, (0..10).collect::<Vec<_>>());
        vt.wheel(&wheel(2, (0, 0)));
        assert_eq!(vt.scrollbar().offset, 89);
    }

    #[test]
    fn wheel_goes_to_program_with_tracking() {
        let mut vt = hundred_lines();
        vt.write(b"\x1b[?1000h\x1b[?1006h");
        vt.wheel(&wheel(-1, (4, 2)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<64;5;3M");
        vt.wheel(&wheel(2, (4, 2)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<65;5;3M\x1b[<65;5;3M");
        assert_eq!(
            vt.scrollbar().offset,
            90,
            "con rastreo la vista no se mueve"
        );
    }

    #[test]
    fn wheel_in_alt_screen_sends_arrows() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"\x1b[?1049h\x1b[?1007h");
        vt.wheel(&wheel(-2, (0, 0)));
        assert_eq!(vt.take_pty_output(), b"\x1b[A\x1b[A");
        // Las flechas pasan por el codificador de teclas: con DECCKM salen en modo aplicación.
        vt.write(b"\x1b[?1h");
        vt.wheel(&wheel(1, (0, 0)));
        assert_eq!(vt.take_pty_output(), b"\x1bOB");
        // Sin 1007 la rueda no manda nada (la pantalla alterna no tiene historial).
        vt.write(b"\x1b[?1007l");
        vt.wheel(&wheel(-1, (0, 0)));
        assert!(vt.take_pty_output().is_empty());
    }

    /// Un clic izquierdo con la posición en píxeles a mano (la celda no la usa el codificador).
    fn left_at(action: MouseAction, px: (f32, f32)) -> MouseInput {
        MouseInput {
            px,
            ..mouse(action, Some(MouseButton::Left), (0, 0), 0, 1)
        }
    }

    /// 20 × 10 celdas de 8 × 16: la pantalla mide 160 × 160 px. Con rastreo SGR (1006).
    fn tracking_sgr() -> Vt {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"\x1b[?1000h\x1b[?1006h");
        vt
    }

    /// El invariante sin depender del hardware: en arm64 la conversión satura y las pruebas de
    /// salida pasarían aun sin el saneo.
    #[test]
    fn safe_px_bounds_what_reaches_libghostty() {
        assert_eq!(safe_px(f32::NAN, 160), 0.0);
        assert_eq!(safe_px(f32::INFINITY, 160), 160.5);
        assert_eq!(safe_px(f32::NEG_INFINITY, 160), -0.5);
        assert_eq!(safe_px(1e9, 160), 160.5);
        assert_eq!(safe_px(42.0, 160), 42.0);
        assert_eq!(safe_px(1e30, u32::MAX), 16_777_216.0);
        assert_eq!(safe_px(1.0, 0), 0.5);
    }

    #[test]
    fn mouse_nan_px_goes_to_the_corner() {
        let mut vt = tracking_sgr();
        vt.mouse(&left_at(MouseAction::Press, (f32::NAN, f32::NAN)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;1;1M");
        // El release no se tira: el programa se quedaría con el botón apretado.
        vt.mouse(&left_at(MouseAction::Release, (f32::NAN, f32::NAN)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;1;1m");
    }

    #[test]
    fn mouse_infinite_px_stays_outside() {
        let mut vt = tracking_sgr();
        // Fuera de la pantalla: el press no se reporta y el release sí, pegado al borde.
        let out = (f32::INFINITY, f32::NEG_INFINITY);
        vt.mouse(&left_at(MouseAction::Press, out));
        assert!(vt.take_pty_output().is_empty());
        vt.mouse(&left_at(MouseAction::Release, out));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;20;1m");
    }

    #[test]
    fn mouse_huge_px_stays_on_the_grid() {
        let mut vt = tracking_sgr();
        vt.mouse(&left_at(MouseAction::Press, (1e9, 1e9)));
        assert!(vt.take_pty_output().is_empty());
        vt.mouse(&left_at(MouseAction::Release, (1e9, 1e9)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;20;10m");
        vt.mouse(&left_at(MouseAction::Release, (-1e9, 5e8)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;1;10m");
    }

    #[test]
    fn mouse_sgr_pixels_nan_and_huge() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"\x1b[?1000h\x1b[?1016h");
        vt.mouse(&left_at(MouseAction::Press, (f32::NAN, f32::NAN)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;0;0M");
        vt.mouse(&left_at(MouseAction::Release, (1e9, -1e9)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;161;-1m");
    }

    #[test]
    fn wheel_nan_px_goes_to_the_corner() {
        let mut vt = tracking_sgr();
        vt.wheel(&WheelInput {
            px: (f32::NAN, f32::NAN),
            ..wheel(-1, (0, 0))
        });
        assert_eq!(vt.take_pty_output(), b"\x1b[<64;1;1M");
        vt.wheel(&WheelInput {
            px: (f32::INFINITY, 8.0),
            ..wheel(-1, (0, 0))
        });
        assert!(vt.take_pty_output().is_empty(), "fuera de la pantalla");
    }

    #[test]
    fn mouse_with_zero_cell_size_sends_nothing() {
        let mut vt = tracking_sgr();
        vt.resize(GridSize {
            cell_w: 0,
            ..size(20, 10)
        })
        .unwrap();
        vt.mouse(&left_at(MouseAction::Press, (4.0, 8.0)));
        vt.mouse(&left_at(MouseAction::Release, (4.0, 8.0)));
        assert!(vt.take_pty_output().is_empty());
    }

    #[test]
    fn mouse_with_huge_cell_size_does_not_overflow() {
        let mut vt = tracking_sgr();
        vt.resize(GridSize {
            cell_w: u32::MAX,
            cell_h: u32::MAX,
            ..size(20, 10)
        })
        .unwrap();
        vt.mouse(&left_at(MouseAction::Press, (1e9, 1e9)));
        assert_eq!(vt.take_pty_output(), b"\x1b[<0;1;1M");
    }

    #[test]
    fn shift_bypasses_tracking() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo\x1b[?1000h");
        vt.mouse(&press((0, 0), Mods::SHIFT, 1));
        vt.mouse(&drag((3, 0), Mods::SHIFT));
        vt.mouse(&release((3, 0), Mods::SHIFT));
        assert!(
            vt.take_pty_output().is_empty(),
            "con Shift nada va al programa"
        );
        assert_eq!(vt.copy().as_deref(), Some("hola"));
        // Sin Shift el clic es del programa y no toca la selección.
        vt.mouse(&press((1, 1), 0, 1));
        assert_eq!(vt.take_pty_output(), b"\x1b[M \"\"");
        assert_eq!(vt.copy().as_deref(), Some("hola"));
    }

    #[test]
    fn drag_selects_and_copies() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo");
        vt.mouse(&press((0, 0), 0, 1));
        vt.mouse(&drag((3, 0), 0));
        vt.mouse(&release((3, 0), 0));
        assert_eq!(vt.copy().as_deref(), Some("hola"));
        assert!(vt.take_pty_output().is_empty());
        // Un clic nuevo quita la selección.
        vt.mouse(&press((5, 0), 0, 1));
        assert_eq!(vt.copy(), None);
    }

    #[test]
    fn drag_anchor_follows_output() {
        // La vista sigue al final (un `tail -f`): cada línea nueva sube el contenido, y el ancla
        // se queda en su texto, no en su fila de pantalla.
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        let lines: Vec<String> = (0..10).map(|i| format!("a{i}")).collect();
        vt.write(lines.join("\r\n").as_bytes());
        vt.mouse(&press((0, 5), 0, 1));
        vt.write(b"\r\nb0\r\nb1\r\nb2");
        assert_eq!(
            vt.row_text(2).trim_end(),
            "a5",
            "el contenido subió 3 filas"
        );
        vt.mouse(&drag((1, 4), 0));
        assert_eq!(vt.copy().as_deref(), Some("a5\na6\na7"));
    }

    #[test]
    fn drag_anchor_follows_the_wheel() {
        let mut vt = hundred_lines();
        // En la segunda columna de «95», para que el arrastre hacia arriba la incluya entera.
        vt.mouse(&press((1, 5), 0, 1));
        assert_eq!(vt.row_text(5).trim_end(), "95");
        vt.wheel(&wheel(-3, (1, 5)));
        assert_eq!(vt.row_text(8).trim_end(), "95", "la vista subió 3 filas");
        vt.mouse(&drag((0, 6), 0));
        assert_eq!(vt.copy().as_deref(), Some("93\n94\n95"));
    }

    /// Ancla un arrastre en la primera línea del historial, deja que `discard` la saque y
    /// comprueba que el arrastre termina sin seleccionar nada.
    fn drag_from_discarded_line(discard: impl FnOnce(&mut Vt)) {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"primera\r\n");
        vt.scroll(Scroll::Top);
        vt.mouse(&press((0, 0), 0, 1));
        discard(&mut vt);
        assert!(vt.anchor_ref().is_none(), "el ancla debió quedar sin lugar");
        vt.mouse(&drag((1, 1), 0));
        assert_eq!(vt.copy(), None, "sin ancla no hay selección");
        // El arrastre terminó: seguir moviendo tampoco selecciona.
        vt.mouse(&drag((3, 2), 0));
        assert_eq!(vt.copy(), None);
        vt.mouse(&release((3, 2), 0));
    }

    /// 20 000 líneas: más de una página de libghostty, que solo recorta o borra páginas enteras.
    fn flood(vt: &mut Vt) {
        let lines: String = (0..20_000).map(|i| format!("{i}\r\n")).collect();
        vt.write(lines.as_bytes());
    }

    #[test]
    fn drag_ends_when_the_anchor_line_is_trimmed() {
        drag_from_discarded_line(|vt| {
            // El límite es por páginas (terminal.h:2236-2257): con 10 líneas y una inundación,
            // la primera página se recorta.
            let limit: usize = 10;
            let r = unsafe {
                ffi::ghostty_terminal_set(
                    vt.terminal,
                    ffi::GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES,
                    (&raw const limit).cast(),
                )
            };
            assert_eq!(r, ffi::GHOSTTY_SUCCESS);
            flood(vt);
        });
    }

    #[test]
    fn drag_ends_when_history_is_erased_or_reset() {
        // ED 3 sobre páginas enteras, y RIS.
        drag_from_discarded_line(|vt| {
            flood(vt);
            vt.write(b"\x1b[3J");
        });
        drag_from_discarded_line(|vt| vt.write(b"\x1bc"));
    }

    #[test]
    fn double_click_selects_word() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo");
        vt.mouse(&press((6, 0), 0, 2));
        assert_eq!(vt.copy().as_deref(), Some("mundo"));
    }

    #[test]
    fn triple_click_selects_line() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo");
        vt.mouse(&press((6, 0), 0, 3));
        assert_eq!(vt.copy().as_deref(), Some("hola mundo"));
    }

    #[test]
    fn right_and_middle_do_nothing() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo");
        vt.mouse(&press((6, 0), 0, 2));
        for button in [MouseButton::Right, MouseButton::Middle] {
            vt.mouse(&mouse(MouseAction::Press, Some(button), (0, 0), 0, 1));
        }
        assert_eq!(vt.copy().as_deref(), Some("mundo"));
    }

    #[test]
    fn copy_without_selection_is_none() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo");
        assert_eq!(vt.copy(), None);
        vt.select_all();
        assert_eq!(vt.copy().as_deref(), Some("hola mundo"));
        vt.clear_selection();
        assert_eq!(vt.copy(), None);
    }

    #[test]
    fn selected_cells_come_back_dirty() {
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"hola mundo\r\notra");
        dirty_rows(&mut vt);
        vt.mouse(&press((0, 0), 0, 1));
        vt.mouse(&drag((3, 0), 0));
        let rows = dirty_rows(&mut vt);
        let (_, row0) = rows.iter().find(|(y, _)| *y == 0).expect("fila 0 sucia");
        let selected: Vec<bool> = row0.iter().map(|c| c.selected).collect();
        let mut want = vec![false; 20];
        want[..4].fill(true);
        assert_eq!(selected, want);
        for (y, cells) in rows.iter().filter(|(y, _)| *y != 0) {
            assert!(cells.iter().all(|c| !c.selected), "fila {y}");
        }
        // Al quitarla, la fila vuelve sucia y sin nada seleccionado.
        vt.clear_selection();
        let rows = dirty_rows(&mut vt);
        let (_, row0) = rows.iter().find(|(y, _)| *y == 0).expect("fila 0 sucia");
        assert!(row0.iter().all(|c| !c.selected));
    }

    #[test]
    fn scroll_by_lines_pages_and_ends() {
        let mut vt = hundred_lines();
        vt.scroll(Scroll::Lines(-4));
        assert_eq!(vt.scrollbar().offset, 86);
        vt.scroll(Scroll::Pages(-1));
        assert_eq!(vt.scrollbar().offset, 76);
        vt.scroll(Scroll::Top);
        assert_eq!(vt.scrollbar().offset, 0);
        vt.scroll(Scroll::Pages(2));
        assert_eq!(vt.scrollbar().offset, 20);
        vt.scroll(Scroll::Bottom);
        assert_eq!(vt.scrollbar().offset, 90);
        assert!(vt.viewport_active());
    }

    /// Fila del cursor y su columna, según una lectura nueva.
    fn cursor_at(vt: &mut Vt) -> (u16, u16) {
        dirty_rows(vt);
        let c = vt.cursor().expect("cursor visible");
        (c.x, c.y)
    }

    #[test]
    fn clear_history_keeps_screen() {
        let mut vt = hundred_lines();
        vt.write(b"\r\n$ ls");
        // Aunque se esté leyendo el historial: al borrarlo la vista queda en la pantalla.
        vt.scroll(Scroll::Lines(-20));
        vt.clear_history();
        assert!(vt.viewport_active());
        let sb = vt.scrollbar();
        assert_eq!((sb.total, sb.offset, sb.len), (10, 0, 10));
        assert_eq!(vt.row_text(0).trim_end(), "$ ls");
        for y in 1..10 {
            assert_eq!(vt.row_text(y).trim_end(), "", "fila {y}");
        }
        assert_eq!(cursor_at(&mut vt), (4, 0));
    }

    #[test]
    fn clear_history_keeps_prompt_colors() {
        let mut vt = hundred_lines();
        vt.write(b"\r\n\x1b[31m$\x1b[0m ");
        vt.clear_history();
        let rows = dirty_rows(&mut vt);
        let (_, row0) = rows.iter().find(|(y, _)| *y == 0).expect("fila 0 sucia");
        assert_eq!(row0[0].text, "$");
        assert_eq!(row0[0].fg, [0xc4, 0x55, 0x3a]);
        // Lo que escribe el programa después sale con su tinta de siempre.
        vt.write(b"x");
        assert_eq!(vt.row_text(0).trim_end(), "$ x");
        let rows = dirty_rows(&mut vt);
        let (_, row0) = rows.iter().find(|(y, _)| *y == 0).expect("fila 0 sucia");
        assert_eq!(row0[2].fg, HUESO.fg);
    }

    #[test]
    fn clear_history_at_marked_prompt() {
        // Con marcas OSC 133, ED 2 en un prompt manda la pantalla al historial
        // (Terminal.zig:3697-3725): el historial se borra después.
        let mut vt = hundred_lines();
        vt.write(b"\r\n\x1b]133;A\x07$ \x1b]133;B\x07");
        vt.clear_history();
        assert_eq!(vt.scrollbar().total, 10);
        assert_eq!(vt.row_text(0).trim_end(), "$");
    }

    #[test]
    fn clear_history_waits_for_ground() {
        let mut vt = hundred_lines();
        // El programa se quedó a media secuencia (CSI 3…).
        vt.write(b"\r\n$ \x1b[3");
        vt.clear_history();
        assert_eq!(
            vt.scrollbar().total,
            101,
            "a media secuencia no se toca nada"
        );
        // El resto llega: la secuencia del programa termina entera y luego se limpia.
        vt.write(b"1mrojo");
        assert_eq!(vt.scrollbar().total, 10);
        assert_eq!(vt.row_text(0).trim_end(), "$ rojo");
        let rows = dirty_rows(&mut vt);
        let (_, row0) = rows.iter().find(|(y, _)| *y == 0).expect("fila 0 sucia");
        assert_eq!(row0[2].fg, [0xc4, 0x55, 0x3a]);
    }

    #[test]
    fn clear_history_does_nothing_in_alt_screen() {
        let mut vt = hundred_lines();
        vt.write(b"\x1b[?1049h\x1b[Hvim");
        vt.clear_history();
        assert_eq!(vt.row_text(0).trim_end(), "vim");
        vt.write(b"\x1b[?1049l");
        assert_eq!(vt.scrollbar().total, 100);
    }

    #[test]
    fn output_does_not_yank_scrolled_view() {
        let mut vt = hundred_lines();
        vt.scroll(Scroll::Lines(-5));
        assert_eq!(vt.scrollbar().offset, 85);
        vt.write(b"x");
        let sb = vt.scrollbar();
        assert!(!vt.viewport_active());
        assert_eq!(
            sb.total - sb.len - sb.offset,
            5,
            "sigue 5 filas arriba del fondo"
        );
        // Con una línea nueva la vista se queda en el mismo contenido: el fondo se aleja.
        vt.write(b"\r\nnueva");
        let sb = vt.scrollbar();
        assert!(!vt.viewport_active());
        assert_eq!(sb.offset, 85);
        assert_eq!(sb.total - sb.len - sb.offset, 6);
    }

    #[test]
    fn alt_scroll_is_on_by_default() {
        // 1007 viene encendido de fábrica (modes.zig:394): la rueda en `less` o `vim` mueve.
        let mut vt = Vt::new(size(20, 10), &HUESO).unwrap();
        vt.write(b"\x1b[?1049h");
        let up = KeyInput {
            key: Key::ArrowUp,
            mods: Mods::default(),
            action: KeyAction::Press,
            text: None,
            unshifted: None,
        };
        let want = vt.encode_key(&up);
        vt.wheel(&wheel(-1, (0, 0)));
        assert_eq!(vt.take_pty_output(), want);
    }

    proptest! {
        #[test]
        fn vt_survives_random_bytes(bytes in vec(any::<u8>(), 0..4096)) {
            let mut vt = Vt::new(size(80, 24), &HUESO).unwrap();
            vt.write(&bytes);
            vt.for_each_dirty_row(|_, cells| assert_eq!(cells.len(), 80));
        }
    }
}
