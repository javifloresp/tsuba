//! El hilo de cada panel: dueño del `Vt` y del lado maestro del PTY.
//!
//! El lector del PTY corre en su propio hilo y le pasa bytes por el mismo canal por donde llegan
//! las órdenes de la app (`Cmd`), así que todo entra en orden. Lo que va al PTY (lo tecleado, lo
//! pegado y las respuestas del terminal) sale, también en orden, por el canal de otro hilo que
//! escribe (`pty_io::pty_writer`): este hilo nunca se bloquea escribiendo. Si lo hiciera, un pegado
//! grande hacia `cat` se trabaría: este hilo esperando a que `cat` lea, `cat` esperando a que
//! alguien lea lo que devuelve, y el lector con la cola llena esperando a este hilo.
//!
//! El hilo parsea siempre; solo el panel activo arma filas y manda `Frame`, con un tope de
//! `FRAMES_IN_FLIGHT` sin leer. Si ya están esos no vuelve a leer filas: libghostty guarda lo sucio
//! entre escrituras, y el siguiente envío lleva todo lo que cambió mientras tanto. Los `Event` tienen
//! su tope (`EVENTS_CAP` por tanda y sin leer), para que una salida cualquiera no llene la memoria: pasado él, de los
//! del terminal solo se rescata el último estado (`effects::keep_last`), que espera en el hilo hasta que haya lugar o
//! termine el programa. Los que pidió la persona (`Copied`, `PasteRejected`) van siempre. Antes de todo eso se quitan
//! los OSC 7501 que llegan sin un agente en primer plano (`drop_impostors`).
//!
//! Cuando el programa termina, lo último que dibujó sale aunque pase del tope, y solo después se
//! marca la salida (`drained`): quien ve `Pane::exited()` ya tiene todo en los canales.

use std::mem;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use portable_pty::{MasterPty, PtySize};
use tsuba_plugin::agente::{cuenta_el_borrado, cuenta_el_estado};

use crate::cell::{Cell, Cursor, Scrollbar};
use crate::effects::{EVENTS_CAP, Event, keep_last};
use crate::imagenes::{Enviadas, LIMITE_IMAGEN};
use crate::input::PasteRejected;
use crate::msg::{Cmd, Frame, Waker};
use crate::proc;
use crate::vt::{GridSize, Vt};

/// Cuadros que pueden esperar a la app. Más no sirve: la app junta los pendientes y dibuja uno.
pub(crate) const FRAMES_IN_FLIGHT: usize = 2;
/// Bytes que el hilo mete a `vt` antes de volver a mirar si puede mandar un cuadro.
const BATCH: usize = 1024 * 1024;
/// Con un cuadro sin mandar, cada cuánto se reintenta aunque no llegue nada.
const RETRY: Duration = Duration::from_millis(2);
/// Lo más que se respeta la salida sincronizada (modo 2026) si el programa no la suelta.
const HOLD_LIMIT: Duration = Duration::from_secs(1);

/// Solo con la feature `medir`: lo que tarda el hilo del panel activo, para la medición de cuadros. La app
/// (`tsuba/src/medir.rs`) se lleva las muestras cada 5 s; en una compilación normal no existe nada de esto.
#[cfg(feature = "medir")]
pub mod timers {
    use std::sync::Mutex;
    use std::time::Duration;

    /// Si nadie se las lleva (la feature está pero `TSUBA_MEDIR` no), se deja de juntar aquí: 4 MiB.
    const MAX_SAMPLES: usize = 1 << 20;

    /// Muestras en ms que se juntan en un hilo y se llevan desde otro.
    pub struct Samples(Mutex<Vec<f32>>);

    impl Samples {
        pub const fn new() -> Samples {
            Samples(Mutex::new(Vec::new()))
        }

        pub fn push(&self, dt: Duration) {
            if let Ok(mut v) = self.0.lock()
                && v.len() < MAX_SAMPLES
            {
                v.push(dt.as_secs_f32() * 1000.0);
            }
        }

        /// Lo juntado hasta ahora; empieza de nuevo.
        pub fn take(&self) -> Vec<f32> {
            self.0
                .lock()
                .map(|mut v| std::mem::take(&mut *v))
                .unwrap_or_default()
        }
    }

    impl Default for Samples {
        fn default() -> Samples {
            Samples::new()
        }
    }

    /// Lo que tarda el hilo del panel activo en meter una tanda de bytes a `vt`.
    pub static PUMP_TIMES: Samples = Samples::new();
    /// Lo que tarda el hilo del panel activo en leer sus filas sucias y armar el cuadro.
    pub static SYNC_TIMES: Samples = Samples::new();
}

/// Lo que va hacia el programa. `Input` es lo que teclea o pega la persona y nunca se tira; `Reply` es lo que contesta
/// el terminal (y el ratón, el foco y las flechas de la rueda en la pantalla alterna), que pasado `REPLIES_CAP` sin
/// escribir se tira.
#[derive(Debug, PartialEq)]
pub(crate) enum ToPty {
    Input(Vec<u8>),
    Reply(Vec<u8>),
}

/// Bytes de `ToPty::Reply` que pueden esperar al escritor. Un programa normal contesta unos cientos; con más, no está
/// leyendo, y una salida que pregunta sin parar no puede llenar la memoria con respuestas.
pub(crate) const REPLIES_CAP: usize = 64 * 1024;

pub(crate) enum ToWorker {
    Bytes(Vec<u8>),
    /// El lector llegó al final: lo que haya antes en el canal es lo último.
    Eof,
    Cmd(Cmd),
}

/// Contadores que el hilo comparte con la `Pane` y con el lector.
#[derive(Clone, Default)]
pub(crate) struct Counters {
    /// Bytes que el lector mandó y el hilo todavía no mete a `vt`.
    pub queued: Arc<AtomicUsize>,
    /// Cuadros que el hilo mandó y la `Pane` todavía no lee.
    pub unread: Arc<AtomicUsize>,
    /// Eventos que el hilo mandó y la `Pane` todavía no lee.
    pub events: Arc<AtomicUsize>,
    /// Bytes de `ToPty::Reply` que el hilo mandó y el escritor todavía no escribe.
    pub replies: Arc<AtomicUsize>,
    /// Ya entró a `vt` todo lo que el proceso escribió, y lo que salió de ahí ya está en los canales.
    pub drained: Arc<AtomicBool>,
}

/// Por dónde entra y sale lo que el hilo procesa.
pub(crate) struct Links {
    pub rx: Receiver<ToWorker>,
    pub frames: Sender<Frame>,
    pub events: Sender<Event>,
    pub waker: Waker,
    pub counters: Counters,
}

pub(crate) fn pty_size(size: GridSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

pub(crate) struct Worker {
    vt: Vt,
    master: Box<dyn MasterPty + Send>,
    /// Hacia `pty_io::pty_writer`.
    pty: Sender<ToPty>,
    links: Links,
    active: bool,
    /// Lo último leído de cada fila; de aquí sale el cuadro completo.
    screen: Vec<Arc<[Cell]>>,
    /// Un cuadro que no salió porque la app no ha leído los anteriores.
    pending: Option<Frame>,
    /// Entraron bytes o cambió el tamaño desde la última lectura de filas.
    dirty: bool,
    /// El siguiente cuadro va completo.
    full: bool,
    /// El cursor y la barra del último cuadro mandado.
    cursor: Option<Cursor>,
    scrollbar: Scrollbar,
    /// Desde cuándo el programa retiene el dibujo (modo 2026).
    held_since: Option<Instant>,
    /// Lo rescatado (`keep_last`) que no cupo en el canal: sale cuando la app lea, o al terminar el programa.
    waiting: Vec<Event>,
    /// Las imágenes de kitty: lo convertido y lo que ya tiene la app.
    imagenes: Enviadas,
    /// Solo en pruebas: el programa en primer plano, en vez de preguntarle al PTY. `None` pregunta.
    #[cfg(test)]
    fake_foreground: Option<Option<String>>,
}

impl Worker {
    pub fn new(
        vt: Vt,
        rows: u16,
        master: Box<dyn MasterPty + Send>,
        pty: Sender<ToPty>,
        links: Links,
    ) -> Worker {
        Worker {
            vt,
            master,
            pty,
            links,
            active: false,
            screen: vec![Arc::from(Vec::new()); usize::from(rows)],
            pending: None,
            dirty: false,
            full: false,
            cursor: None,
            scrollbar: Scrollbar::default(),
            held_since: None,
            waiting: Vec::new(),
            imagenes: Enviadas::default(),
            #[cfg(test)]
            fake_foreground: None,
        }
    }

    /// Corre hasta que la `Pane` y el lector se van, o la app deja de recibir cuadros.
    pub fn run(mut self) {
        loop {
            let first = match self.timeout() {
                // Con algo por mandar no se puede dormir sin límite: la app vacía el canal sin
                // avisar, y la retención vence aunque el programa no escriba nada más.
                Some(timeout) => match self.links.rx.recv_timeout(timeout) {
                    Ok(msg) => Some(msg),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match self.links.rx.recv() {
                    Ok(msg) => Some(msg),
                    Err(_) => return,
                },
            };
            if !self.step(first) {
                return;
            }
        }
    }

    /// Una vuelta: procesa `first` y lo que ya espere, y manda lo que salió de ahí. Devuelve `false` si la app ya no
    /// recibe.
    fn step(&mut self, first: Option<ToWorker>) -> bool {
        let eof = self.drain(first);
        self.flush_effects(eof);
        if eof && self.held_since.take().is_some() {
            // El programa ya no está para soltar el dibujo que retuvo.
            self.vt.release_render_hold();
        }
        let received = !self.active || self.publish(eof);
        if eof {
            // Al final: quien ve `exited()` ya no espera nada del panel.
            self.links.counters.drained.store(true, Ordering::Release);
            // La app no sondea: así se entera de que puede preguntar `exited()`.
            (self.links.waker)();
        }
        received
    }

    /// Cuánto esperar el siguiente mensaje; `None` es sin límite.
    fn timeout(&self) -> Option<Duration> {
        let frame = (self.active && (self.pending.is_some() || self.dirty || self.full)).then(
            || match self.held_since {
                Some(since) => HOLD_LIMIT.saturating_sub(since.elapsed()),
                None => RETRY,
            },
        );
        // Con eventos esperando lugar, también oculto: la app los lee sin avisar al hilo.
        let events = (!self.waiting.is_empty()).then_some(RETRY);
        match (frame, events) {
            (Some(frame), Some(events)) => Some(frame.min(events)),
            (frame, events) => frame.or(events),
        }
    }

    /// Procesa `first` y lo que ya espere en el canal, hasta `BATCH` bytes o hasta `Eof`. Devuelve si llegó `Eof`.
    fn drain(&mut self, first: Option<ToWorker>) -> bool {
        #[cfg(feature = "medir")]
        let start = Instant::now();
        let mut parsed = 0;
        let mut eof = false;
        let mut next = first;
        while let Some(msg) = next {
            match msg {
                ToWorker::Bytes(chunk) => {
                    self.vt.write(&chunk);
                    parsed += chunk.len();
                    self.links
                        .counters
                        .queued
                        .fetch_sub(chunk.len(), Ordering::Relaxed);
                    self.dirty = true;
                }
                ToWorker::Eof => {
                    eof = true;
                    break;
                }
                ToWorker::Cmd(cmd) => self.command(cmd),
            }
            if parsed >= BATCH {
                break;
            }
            next = self.links.rx.try_recv().ok();
        }
        #[cfg(feature = "medir")]
        if parsed > 0 && self.active {
            timers::PUMP_TIMES.push(start.elapsed());
        }
        eof
    }

    /// Lo que la tanda dejó fuera del dibujo: las respuestas al PTY, los eventos y el estado de la
    /// salida sincronizada.
    fn flush_effects(&mut self, last: bool) {
        self.flush_pty();
        self.flush_events(None, last);
        if self.vt.render_held() {
            self.held_since.get_or_insert_with(Instant::now);
        } else {
            self.held_since = None;
        }
    }

    /// Manda los eventos del terminal que quepan (`EVENTS_CAP` sin leer), primero los que esperaban, y detrás `extra`,
    /// que lo pidió la persona y va siempre. De lo que no cabe se rescata el último estado (`keep_last`) para la
    /// siguiente vuelta. Con `last` (el programa terminó) va todo: quien ve `exited()` ya no espera nada.
    fn flush_events(&mut self, extra: Option<Event>, last: bool) {
        let unread = &self.links.counters.events;
        let mut events = mem::take(&mut self.waiting);
        // Lo rescatado ya pasó por aquí; lo nuevo, antes de contar el lugar.
        let mut fresh = self.vt.take_events();
        self.drop_impostors(&mut fresh);
        events.append(&mut fresh);
        let room = EVENTS_CAP.saturating_sub(unread.load(Ordering::Relaxed));
        if !last && events.len() > room {
            for event in events.split_off(room) {
                keep_last(&mut self.waiting, event);
            }
        }
        events.extend(extra);
        if events.is_empty() {
            return;
        }
        // Antes de mandarlos, para que la `Pane` nunca reste más de lo sumado.
        unread.fetch_add(events.len(), Ordering::Relaxed);
        for event in events {
            // Sin `Pane` nadie los lee; el hilo termina en cuanto se vaya el lector.
            let _ = self.links.events.send(event);
        }
        (self.links.waker)();
    }

    /// Quita los OSC 7501 que no cuentan (`tsuba_plugin::agente`): un estado solo si hay un agente en primer plano y su
    /// `app` no nombra a otro, y un borrado solo si hay un agente ahí. Así otro programa al frente (un `cat`, un `ssh`)
    /// no se hace pasar por él. Se mira al líder del grupo en primer plano, no a quién escribe: con un agente al frente,
    /// un trabajo de fondo lanzado antes o un hijo del agente que escriba en /dev/tty todavía le pone el estado. El
    /// primer plano se pregunta una vez, y solo si hay alguno.
    fn drop_impostors(&self, events: &mut Vec<Event>) {
        let status = |e: &Event| {
            matches!(
                e,
                Event::ProgramStatus { .. } | Event::ProgramStatusClear { .. }
            )
        };
        if !events.iter().any(status) {
            return;
        }
        let front = self.foreground_program();
        let front = front.as_deref();
        events.retain(|e| match e {
            Event::ProgramStatus { app, .. } => cuenta_el_estado(app, front),
            Event::ProgramStatusClear { .. } => cuenta_el_borrado(front),
            _ => true,
        });
    }

    /// El nombre del programa en primer plano del PTY, como lo muestra `ps -o comm`.
    fn foreground_program(&self) -> Option<String> {
        #[cfg(test)]
        if let Some(fake) = &self.fake_foreground {
            return fake.clone();
        }
        proc::process_name(proc::foreground_pgrp(self.master.as_raw_fd()?)?)
    }

    /// Manda al PTY lo que el terminal dejó pendiente (respuestas, ratón, foco, rueda), si cabe: con `REPLIES_CAP`
    /// bytes sin escribir, el programa no está leyendo y se tira.
    fn flush_pty(&mut self) {
        let bytes = self.vt.take_pty_output();
        if bytes.is_empty() {
            return;
        }
        let replies = &self.links.counters.replies;
        if replies.load(Ordering::Relaxed) + bytes.len() > REPLIES_CAP {
            return;
        }
        // Antes de mandarlos, para que el escritor nunca reste más de lo sumado.
        replies.fetch_add(bytes.len(), Ordering::Relaxed);
        // Si el escritor ya terminó (el proceso cerró la terminal), no hay a quién le llegue.
        let _ = self.pty.send(ToPty::Reply(bytes));
    }

    /// Manda al PTY lo que tecleó o pegó la persona. Nunca se tira.
    fn send_pty(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let _ = self.pty.send(ToPty::Input(bytes));
    }

    /// Si se está viendo el historial, vuelve al final: lo que se teclea o se pega va al prompt.
    /// Solo se llama cuando de verdad sale algo hacia el programa, como hace Ghostty
    /// (Surface.zig:2944-2958): un modificador solo (Shift, o Cmd antes de Cmd+C) o soltar una
    /// tecla no mueve la vista, así no se pierde lo que se está leyendo o seleccionando.
    fn follow_input(&mut self) {
        if !self.vt.viewport_active() {
            self.vt.scroll_to_bottom();
            self.dirty = true;
        }
    }

    fn command(&mut self, cmd: Cmd) {
        // Las respuestas que dejó la tanda hasta aquí salen antes que lo de esta orden: al PTY
        // todo va en el orden en que se produjo.
        self.flush_pty();
        match cmd {
            Cmd::Input(bytes) => self.send_pty(bytes),
            Cmd::Key(key) => {
                // Codificar no depende de la vista: primero se codifica y luego se decide.
                let bytes = self.vt.encode_key(&key);
                if !bytes.is_empty() && !key.key.is_modifier() {
                    self.follow_input();
                }
                self.send_pty(bytes);
            }
            Cmd::Paste { text, force } => {
                match self.vt.paste(&text, force) {
                    Ok(()) => {
                        let bytes = self.vt.take_pty_output();
                        if !bytes.is_empty() {
                            self.follow_input();
                        }
                        self.send_pty(bytes);
                    }
                    // Detrás de los eventos que la tanda ya produjo, para que lleguen en orden.
                    Err(PasteRejected) => {
                        self.flush_events(Some(Event::PasteRejected(text)), false)
                    }
                }
            }
            Cmd::Focus(gained) => {
                self.vt.focus(gained);
                self.flush_pty();
            }
            Cmd::Resize(size) => {
                // Nunca menos de una celda, aunque la app pida cero.
                let size = GridSize {
                    cols: size.cols.max(1),
                    rows: size.rows.max(1),
                    ..size
                };
                // Un error de tamaño no detiene nada: el panel sigue con el tamaño anterior.
                let _ = self.master.resize(pty_size(size));
                if self.vt.resize(size).is_ok() {
                    // libghostty marca sucias todas las filas; el cuadro completo trae el alto nuevo.
                    self.screen
                        .resize(usize::from(size.rows), Arc::from(Vec::new()));
                    self.dirty = true;
                    self.full = true;
                }
            }
            Cmd::Activate => {
                self.active = true;
                self.full = true;
                self.pending = None;
            }
            Cmd::Deactivate => {
                self.active = false;
                self.pending = None;
            }
            // Lo que el programa recibe del ratón no baja la vista (Ghostty tampoco lo hace): se
            // puede hacer clic en un `htop` mientras se lee el historial de otro lado. Todo lo
            // que sigue puede cambiar la selección o la vista, así que se vuelve a dibujar.
            Cmd::Mouse(m) => {
                self.vt.mouse(&m);
                self.flush_pty();
                self.dirty = true;
            }
            Cmd::Wheel(w) => {
                self.vt.wheel(&w);
                self.flush_pty();
                self.dirty = true;
            }
            Cmd::Scroll(s) => {
                self.vt.scroll(s);
                self.dirty = true;
            }
            Cmd::Copy => {
                if let Some(text) = self.vt.copy() {
                    self.flush_events(Some(Event::Copied(text)), false);
                }
            }
            Cmd::SelectAll => {
                self.vt.select_all();
                self.dirty = true;
            }
            Cmd::ClearSelection => {
                self.vt.clear_selection();
                self.dirty = true;
            }
            Cmd::ClearHistory => {
                self.vt.clear_history();
                self.dirty = true;
            }
            // Con la misma paleta no hay filas sucias, y entonces no sale ningún cuadro.
            Cmd::SetPalette(palette) => {
                self.vt.set_palette(&palette);
                self.dirty = true;
            }
        }
    }

    /// Manda lo pendiente y, si hubo lugar, lo que cambió. Con `last` (el programa terminó) siempre lo hay. Devuelve
    /// `false` si la app ya no recibe.
    fn publish(&mut self, last: bool) -> bool {
        if let Some(since) = self.held_since {
            if since.elapsed() < HOLD_LIMIT {
                return true;
            }
            self.vt.release_render_hold();
            self.held_since = None;
        }
        if let Some(frame) = self.pending.take() {
            match self.send(frame, last) {
                Sent::Yes => {}
                Sent::Full => return true,
                Sent::Gone => return false,
            }
        }
        if !self.dirty && !self.full {
            return true;
        }
        let frame = self.sync();
        if !frame.full
            && frame.rows.is_empty()
            && frame.imagenes.is_none()
            && frame.cursor == self.cursor
            && frame.scrollbar == self.scrollbar
        {
            return true;
        }
        self.cursor = frame.cursor;
        self.scrollbar = frame.scrollbar;
        !matches!(self.send(frame, last), Sent::Gone)
    }

    /// Manda `frame`; si la app no ha leído los anteriores, y no es de los últimos (`last`), lo guarda para el
    /// siguiente intento (las filas que cambien mientras tanto se quedan sucias en `vt`).
    fn send(&mut self, frame: Frame, last: bool) -> Sent {
        let unread = &self.links.counters.unread;
        if !last && unread.load(Ordering::Relaxed) >= FRAMES_IN_FLIGHT {
            // Sin `Pane` nadie los va a leer.
            if Arc::strong_count(unread) == 1 {
                return Sent::Gone;
            }
            self.pending = Some(frame);
            return Sent::Full;
        }
        unread.fetch_add(1, Ordering::Relaxed);
        match self.links.frames.send(frame) {
            Ok(()) => {
                (self.links.waker)();
                Sent::Yes
            }
            Err(_) => Sent::Gone,
        }
    }

    /// Lee las filas sucias a `screen` y arma el cuadro: esas filas, o todas si toca uno completo.
    fn sync(&mut self) -> Frame {
        #[cfg(feature = "medir")]
        let start = Instant::now();
        let full = mem::take(&mut self.full);
        let screen = &mut self.screen;
        let mut rows = Vec::new();
        self.vt.for_each_dirty_row(|y, cells| {
            if let Some(slot) = screen.get_mut(usize::from(y)) {
                *slot = Arc::from(cells);
                if !full {
                    rows.push((y, slot.clone()));
                }
            }
        });
        if full {
            rows = screen
                .iter()
                .enumerate()
                .map(|(y, cells)| (y as u16, cells.clone()))
                .collect();
        }
        // Las imágenes se vuelven a leer con cualquier cambio: aunque sean las mismas, la vista pudo moverlas.
        let (imagenes, falta) = match self.vt.imagenes(&mut self.imagenes.cache) {
            Some(leidas) => self.imagenes.cuadro(leidas, full, LIMITE_IMAGEN),
            None => (None, false),
        };
        // Lo que no cupo en este cuadro sale en el siguiente.
        self.dirty = falta;
        // El cursor sale de la copia que acaba de hacer `for_each_dirty_row`; la barra, del
        // terminal en vivo. Por eso van después.
        let frame = Frame {
            rows,
            cursor: self.vt.cursor(),
            scrollbar: self.vt.scrollbar(),
            full,
            imagenes,
        };
        #[cfg(feature = "medir")]
        timers::SYNC_TIMES.push(start.elapsed());
        frame
    }
}

enum Sent {
    Yes,
    Full,
    Gone,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{
        Key, KeyAction, KeyInput, Mods, MouseAction, MouseButton, MouseInput, WheelInput,
    };
    use crate::msg::Scroll;
    use crate::palette::HUESO;
    use crate::palette::tests::aztlan;
    use std::sync::{Mutex, mpsc};

    /// Un `Worker` sin hilo, con su PTY real (sin proceso) y los extremos de sus canales.
    struct Harness {
        worker: Worker,
        pty: Receiver<ToPty>,
        events: Receiver<Event>,
        tx: Sender<ToWorker>,
        frames: Receiver<Frame>,
        /// El contador que en la app tiene la `Pane`.
        unread: Arc<AtomicUsize>,
    }

    fn harness() -> Harness {
        let size = GridSize {
            cols: 20,
            rows: 4,
            cell_w: 8,
            cell_h: 16,
        };
        let pair = {
            let _one = crate::pane::OPENPTY
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            portable_pty::native_pty_system()
                .openpty(pty_size(size))
                .unwrap()
        };
        let (tx, rx) = mpsc::channel();
        let (frame_tx, frames) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let (pty_tx, pty) = mpsc::channel();
        let counters = Counters::default();
        let unread = counters.unread.clone();
        let links = Links {
            rx,
            frames: frame_tx,
            events: event_tx,
            waker: Arc::new(|| {}),
            counters,
        };
        let mut vt = Vt::new(size, &HUESO).unwrap();
        // Historial y la vista hasta arriba.
        vt.write(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9");
        vt.scroll_to_top();
        assert!(!vt.viewport_active());
        Harness {
            worker: Worker::new(vt, size.rows, pair.master, pty_tx, links),
            pty,
            events,
            tx,
            frames,
            unread,
        }
    }

    fn key(key: Key, mods: u16, action: KeyAction, text: Option<&str>) -> Cmd {
        Cmd::Key(KeyInput {
            key,
            mods: Mods(mods),
            action,
            text: text.map(Into::into),
            unshifted: None,
        })
    }

    #[test]
    fn modifier_or_silent_key_keeps_history_view() {
        let mut h = harness();
        h.worker
            .command(key(Key::ShiftLeft, Mods::SHIFT, KeyAction::Press, None));
        h.worker
            .command(key(Key::MetaLeft, Mods::SUPER, KeyAction::Press, None));
        // Soltar una tecla sin el protocolo de Kitty no manda nada.
        h.worker
            .command(key(Key::A, 0, KeyAction::Release, Some("a")));
        assert!(
            !h.worker.vt.viewport_active(),
            "la vista bajó sin que saliera nada"
        );
        assert!(h.pty.try_recv().is_err());
    }

    #[test]
    fn typed_key_goes_to_the_bottom() {
        let mut h = harness();
        h.worker
            .command(key(Key::A, 0, KeyAction::Press, Some("a")));
        assert!(h.worker.vt.viewport_active());
        assert!(h.worker.dirty, "la vista nueva se tiene que dibujar");
        assert_eq!(h.pty.try_recv().unwrap(), ToPty::Input(b"a".to_vec()));
    }

    #[test]
    fn copy_sends_the_selection() {
        let mut h = harness();
        h.worker.command(Cmd::Copy);
        assert!(h.events.try_recv().is_err(), "sin selección no hay evento");
        h.worker.command(Cmd::SelectAll);
        assert!(h.worker.dirty, "la selección se tiene que dibujar");
        h.worker.command(Cmd::Copy);
        assert_eq!(
            h.events.try_recv().unwrap(),
            Event::Copied("0\n1\n2\n3\n4\n5\n6\n7\n8\n9".into())
        );
        h.worker.command(Cmd::ClearSelection);
        h.worker.command(Cmd::Copy);
        assert!(h.events.try_recv().is_err());
    }

    #[test]
    fn wheel_and_scroll_move_the_view_without_input() {
        let mut h = harness();
        h.worker.dirty = false;
        h.worker.command(Cmd::Scroll(Scroll::Bottom));
        assert!(h.worker.vt.viewport_active());
        assert!(h.worker.dirty);
        h.worker.dirty = false;
        h.worker.command(Cmd::Wheel(WheelInput {
            lines: -2,
            cell: (0, 0),
            px: (0.0, 0.0),
            mods: Mods::default(),
        }));
        assert_eq!(h.worker.vt.scrollbar().offset, 4);
        assert!(h.worker.dirty);
        assert!(h.pty.try_recv().is_err());
    }

    #[test]
    fn tracked_mouse_reaches_the_program() {
        let mut h = harness();
        h.worker.vt.write(b"\x1b[?1000h\x1b[?1006h");
        let click = |action| {
            Cmd::Mouse(MouseInput {
                action,
                button: Some(MouseButton::Left),
                cell: (2, 1),
                px: (20.0, 24.0),
                mods: Mods::default(),
                clicks: 1,
            })
        };
        h.worker.command(click(MouseAction::Press));
        h.worker.command(click(MouseAction::Release));
        assert_eq!(
            h.pty.try_recv().unwrap(),
            ToPty::Reply(b"\x1b[<0;3;2M".to_vec())
        );
        assert_eq!(
            h.pty.try_recv().unwrap(),
            ToPty::Reply(b"\x1b[<0;3;2m".to_vec())
        );
        assert!(!h.worker.vt.viewport_active(), "un clic no baja la vista");
    }

    #[test]
    fn clear_history_from_the_worker() {
        let mut h = harness();
        h.worker.command(Cmd::ClearHistory);
        assert_eq!(h.worker.vt.scrollbar().total, 4);
        assert!(h.worker.dirty);
    }

    #[test]
    fn a_new_palette_redraws_without_moving_the_view() {
        let mut h = harness();
        h.worker.command(Cmd::Activate);
        h.worker.command(Cmd::SelectAll);
        assert!(h.worker.publish(false));
        let antes = h.read().pop().unwrap();
        h.worker.command(Cmd::SetPalette(aztlan()));
        assert!(h.worker.publish(false));
        let despues = h.read().pop().expect("lo ya escrito se redibuja");
        assert_eq!(despues.rows.len(), 4);
        assert_eq!(despues.scrollbar, antes.scrollbar);
        for ((_, a), (_, d)) in antes.rows.iter().zip(&despues.rows) {
            assert_eq!((a[0].fg, d[0].fg), (HUESO.fg, aztlan().fg));
            assert_eq!((&d[0].text, d[0].selected), (&a[0].text, true));
        }
        assert!(!h.worker.vt.viewport_active());
        // La misma otra vez no manda ningún cuadro.
        h.worker.command(Cmd::SetPalette(aztlan()));
        assert!(h.worker.publish(false));
        assert!(h.read().is_empty());
        assert!(h.worker.pending.is_none(), "ni se queda esperando");
        assert!(h.pty.try_recv().is_err(), "el programa no se entera");
    }

    #[test]
    fn rejected_paste_keeps_history_view() {
        let mut h = harness();
        h.worker.command(Cmd::Paste {
            text: "ls\n".into(),
            force: false,
        });
        assert!(!h.worker.vt.viewport_active());
        assert_eq!(
            h.events.try_recv().unwrap(),
            Event::PasteRejected("ls\n".into())
        );
        assert!(h.pty.try_recv().is_err());

        h.worker.command(Cmd::Paste {
            text: "ls".into(),
            force: false,
        });
        assert!(h.worker.vt.viewport_active(), "un pegado aceptado baja");
        assert_eq!(h.pty.try_recv().unwrap(), ToPty::Input(b"ls".to_vec()));
    }

    /// Lo que la app encuentra en los canales la primera vez que la despiertan con `drained` ya marcado.
    struct AtExit {
        frames: Vec<Frame>,
        events: Vec<Event>,
    }

    impl AtExit {
        /// El texto de la fila `y` con todos los cuadros juntos.
        fn row(&self, y: u16) -> String {
            let cells = self
                .frames
                .iter()
                .rev()
                .find_map(|f| f.rows.iter().find(|(row, _)| *row == y));
            let text: String = cells.map_or(String::new(), |(_, cells)| {
                cells.iter().map(|c| c.text.as_str()).collect()
            });
            text.trim_end().to_string()
        }
    }

    /// Deja el panel visible, en blanco y con su primer cuadro ya leído.
    fn visible() -> Harness {
        let mut h = harness();
        h.feed(b"\x1b[3J\x1b[2J\x1b[H");
        h.tx.send(ToWorker::Cmd(Cmd::Activate)).unwrap();
        h.steps();
        assert_eq!(h.read().len(), 1);
        h
    }

    impl Harness {
        fn feed(&self, bytes: &[u8]) {
            let queued = &self.worker.links.counters.queued;
            queued.fetch_add(bytes.len(), Ordering::Relaxed);
            self.tx.send(ToWorker::Bytes(bytes.to_vec())).unwrap();
        }

        /// Los cuadros que esperan, como los lee `Pane::try_frame`.
        fn read(&self) -> Vec<Frame> {
            let frames: Vec<Frame> = self.frames.try_iter().collect();
            self.unread.fetch_sub(frames.len(), Ordering::Relaxed);
            frames
        }

        fn drained(&self) -> bool {
            self.worker.links.counters.drained.load(Ordering::Acquire)
        }

        /// Las vueltas que hagan falta para vaciar el canal.
        fn steps(&mut self) {
            while let Ok(first) = self.worker.links.rx.try_recv() {
                assert!(self.worker.step(Some(first)));
            }
        }

        /// El programa escribe `last` y termina: `Eof` ya espera en el canal cuando el hilo lee `last`. Lo que la app
        /// recoge es lo que hay cuando la despiertan, no lo que llegue después.
        fn exit(mut self, last: &[u8]) -> AtExit {
            let drained = self.worker.links.counters.drained.clone();
            let at_exit = Arc::new(Mutex::new(None));
            let seen = at_exit.clone();
            let empty = (mpsc::channel().1, mpsc::channel().1);
            let ends = Mutex::new((
                mem::replace(&mut self.frames, empty.0),
                mem::replace(&mut self.events, empty.1),
            ));
            self.worker.links.waker = Arc::new(move || {
                let mut seen = seen.lock().unwrap();
                if drained.load(Ordering::Acquire) && seen.is_none() {
                    let (frames, events) = &*ends.lock().unwrap();
                    *seen = Some(AtExit {
                        frames: frames.try_iter().collect(),
                        events: events.try_iter().collect(),
                    });
                }
            });
            if !last.is_empty() {
                self.feed(last);
            }
            self.tx.send(ToWorker::Eof).unwrap();
            self.steps();
            let at_exit = at_exit.lock().unwrap().take();
            at_exit.expect("nadie avisó la salida")
        }
    }

    #[test]
    fn the_last_output_goes_out_before_the_exit() {
        let end = visible().exit(b"\x1b]2;fin\x07adios");
        assert_eq!(end.row(0), "adios");
        assert_eq!(end.events, vec![Event::Title("fin".into())]);
    }

    #[test]
    fn with_the_channel_full_the_last_output_still_goes_out() {
        let mut h = visible();
        // La app no lee: se llena el canal y un cuadro más queda en el hilo.
        for line in [b"uno\r\n", b"dos\r\n", b"tre\r\n"] {
            h.feed(line);
            h.steps();
        }
        assert!(h.worker.pending.is_some(), "el canal no se llenó");
        let end = h.exit(b"fin");
        let rows: Vec<String> = (0..4).map(|y| end.row(y)).collect();
        assert_eq!(rows, ["uno", "dos", "tre", "fin"]);
    }

    #[test]
    fn while_the_app_does_not_read_frames_wait() {
        let mut h = visible();
        for line in [b"uno\r\n", b"dos\r\n", b"tre\r\n", b"cua\r\n"] {
            h.feed(line);
            h.steps();
        }
        assert_eq!(h.read().len(), FRAMES_IN_FLIGHT);
        // Al haber lugar sale lo que esperaba y lo que se juntó mientras tanto.
        assert!(h.worker.step(None));
        assert_eq!(h.read().len(), 2);
        assert!(h.worker.pending.is_none() && !h.worker.dirty);
        // Con el tope lleno y sin `Pane`, el hilo lo nota y termina.
        for line in [b"cin\r\n", b"sei\r\n", b"sie\r\n"] {
            h.feed(line);
            h.steps();
        }
        h.unread = Arc::default();
        assert!(!h.worker.step(None));
    }

    #[test]
    fn replies_stop_queuing_when_the_program_does_not_read() {
        let mut h = visible();
        // Nadie escribe al programa: las respuestas a DA se juntan hasta el tope y las demás se tiran.
        for _ in 0..10 {
            h.feed(&b"\x1b[c".repeat(1000));
            h.steps();
        }
        let replies: usize = h
            .pty
            .try_iter()
            .map(|out| match out {
                ToPty::Reply(bytes) => bytes.len(),
                ToPty::Input(_) => panic!("el programa no tecleó nada"),
            })
            .sum();
        assert!(replies > 0 && replies <= REPLIES_CAP, "{replies} bytes");
        // Lo tecleado nunca se tira.
        h.worker.command(Cmd::Input(b"a".to_vec()));
        assert_eq!(h.pty.try_recv().unwrap(), ToPty::Input(b"a".to_vec()));
        // Cuando el escritor vacía, vuelven a salir.
        h.worker.links.counters.replies.store(0, Ordering::Relaxed);
        h.feed(b"\x1b[c");
        h.steps();
        assert!(matches!(h.pty.try_recv(), Ok(ToPty::Reply(_))));
    }

    #[test]
    fn events_in_flight_are_capped() {
        use crate::effects::EVENTS_CAP;
        let mut h = visible();
        // OSC 52: no dice cómo quedó el panel, así que lo que no cabe se pierde sin rescate.
        let notices = b"\x1b]52;c;aG9sYQ==\x07".repeat(EVENTS_CAP);
        // La app no lee: la segunda tanda ya no cabe.
        for _ in 0..2 {
            h.feed(&notices);
            h.steps();
        }
        let first: Vec<Event> = h.events.try_iter().collect();
        assert_eq!(first.len(), EVENTS_CAP);
        // Lo que pide la persona llega aunque no haya lugar.
        h.worker.command(Cmd::Paste {
            text: "ls\n".into(),
            force: false,
        });
        assert_eq!(h.events.try_recv(), Ok(Event::PasteRejected("ls\n".into())));
        // Al leer, como `Pane::try_events`, vuelve a haber lugar.
        let events = &h.worker.links.counters.events;
        events.fetch_sub(events.load(Ordering::Relaxed), Ordering::Relaxed);
        h.feed(b"\x1b]133;D\x07");
        h.steps();
        assert_eq!(
            h.events.try_iter().collect::<Vec<_>>(),
            vec![Event::CommandEnd { exit: None }]
        );
    }

    #[test]
    fn the_last_state_waits_for_room_instead_of_being_lost() {
        use crate::effects::EVENTS_CAP;
        use tsuba_plugin::RunState;
        // Oculto, y la app no lee: el último estado espera en el hilo.
        let mut h = harness();
        h.worker.fake_foreground = Some(Some("claude".into()));
        h.feed(&b"\x1b]133;D\x07".repeat(EVENTS_CAP));
        h.steps();
        h.feed(b"\x1b]7501;state=blocked:id=a:app=claude-code\x07");
        h.steps();
        assert_eq!(h.events.try_iter().count(), EVENTS_CAP);
        assert!(
            h.worker.timeout().is_some(),
            "vuelve a intentar aunque el programa no escriba más"
        );
        // La app lee, como `Pane::try_events`, y en la siguiente vuelta sale.
        let events = &h.worker.links.counters.events;
        events.fetch_sub(events.load(Ordering::Relaxed), Ordering::Relaxed);
        assert!(h.worker.step(None));
        assert!(matches!(
            h.events.try_recv(),
            Ok(Event::ProgramStatus {
                state: RunState::Blocked,
                ..
            })
        ));
        assert!(h.worker.timeout().is_none(), "ya no espera nada");
    }

    #[test]
    fn at_exit_the_held_state_goes_out() {
        use crate::effects::EVENTS_CAP;
        use tsuba_plugin::RunState;
        let mut h = harness();
        h.worker.fake_foreground = Some(Some("claude".into()));
        h.feed(&b"\x1b]133;D\x07".repeat(EVENTS_CAP));
        h.steps();
        let end = h.exit(b"\x1b]7501;state=done:id=a:app=claude-code\x07");
        assert!(
            end.events.iter().any(|e| matches!(
                e,
                Event::ProgramStatus {
                    state: RunState::Done,
                    ..
                }
            )),
            "el estado final se quedó en el hilo"
        );
    }

    #[test]
    fn at_exit_what_waited_goes_out() {
        use crate::effects::EVENTS_CAP;
        use tsuba_plugin::RunState;
        // El estado llega en una vuelta anterior y se queda esperando lugar; el programa termina sin escribir más.
        let mut h = harness();
        h.worker.fake_foreground = Some(Some("claude".into()));
        h.feed(&b"\x1b]133;D\x07".repeat(EVENTS_CAP));
        h.steps();
        h.feed(b"\x1b]7501;state=blocked:id=a:app=claude-code\x07");
        h.steps();
        assert!(
            !h.worker.waiting.is_empty(),
            "el estado no se quedó esperando"
        );
        let end = h.exit(b"");
        assert!(
            end.events.iter().any(|e| matches!(
                e,
                Event::ProgramStatus {
                    state: RunState::Blocked,
                    ..
                }
            )),
            "lo que esperaba no salió al terminar"
        );
    }

    #[test]
    fn a_status_from_a_program_that_is_not_the_agent_is_dropped() {
        use tsuba_plugin::RunState;
        let osc = b"\x1b]7501;state=blocked:app=claude-code\x07\x1b]7501;state=clear\x07\
                    \x1b]9;hola\x07\x1b]2;t\x07";
        let others = vec![
            Event::Notify {
                title: String::new(),
                body: "hola".into(),
            },
            Event::Title("t".into()),
        ];
        let mut h = harness();
        // Un `cat` que muestra un archivo, o nadie en primer plano: el estado y el borrado no llegan; lo demás sí.
        for frente in [Some("cat"), None] {
            h.worker.fake_foreground = Some(frente.map(Into::into));
            h.feed(osc);
            h.steps();
            assert_eq!(
                h.events.try_iter().collect::<Vec<_>>(),
                others,
                "{frente:?}"
            );
        }
        // Con Claude en primer plano llega todo, en orden.
        h.worker.fake_foreground = Some(Some("claude".into()));
        h.feed(osc);
        h.steps();
        let events: Vec<Event> = h.events.try_iter().collect();
        assert!(
            matches!(
                &events[..],
                [
                    Event::ProgramStatus {
                        state: RunState::Blocked,
                        ..
                    },
                    Event::ProgramStatusClear { .. },
                    ..
                ]
            ),
            "{events:?}"
        );
        assert_eq!(events[2..], others);
    }

    #[test]
    fn a_render_held_by_a_dead_program_is_released() {
        let end = visible().exit(b"\x1b[?2026hadios");
        assert_eq!(end.row(0), "adios");
        // Oculto: quien lo muestre después tampoco espera a un programa que ya no está.
        let mut h = harness();
        h.feed(b"\x1b[?2026h");
        h.tx.send(ToWorker::Eof).unwrap();
        h.steps();
        h.tx.send(ToWorker::Cmd(Cmd::Activate)).unwrap();
        h.steps();
        assert_eq!(h.read().len(), 1);
    }

    #[test]
    fn a_pane_that_writes_nothing_just_exits() {
        let end = visible().exit(b"");
        assert!(end.frames.is_empty());
        assert!(end.events.is_empty());
    }

    #[test]
    fn a_hidden_pane_exits_without_frames() {
        let end = harness().exit(b"\x1b]2;fin\x07adios");
        assert!(end.frames.is_empty(), "oculto no manda nada");
        assert_eq!(end.events, vec![Event::Title("fin".into())]);
    }

    #[test]
    fn the_exit_waits_for_the_batch_before_it() {
        let h = visible();
        // La primera tanda se corta antes de lo último y de `Eof`.
        h.feed(&[b'a'; BATCH]);
        let end = h.exit(b"\x1b[2J\x1b[Hfin");
        assert_eq!(end.row(0), "fin");
        assert_eq!(end.frames.len(), 2, "un cuadro por tanda");
    }

    #[test]
    fn the_exit_is_marked_even_without_an_app() {
        let mut h = visible();
        h.frames = mpsc::channel().1;
        h.feed(b"adios");
        h.tx.send(ToWorker::Eof).unwrap();
        let first = h.worker.links.rx.try_recv().unwrap();
        assert!(!h.worker.step(Some(first)), "sin app el hilo termina");
        assert!(h.drained());
    }

    /// Base64 estándar, con relleno: lo que lleva el cuerpo de una secuencia de kitty.
    fn base64(bytes: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in bytes.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
            for i in 0..4 {
                out.push(if i <= c.len() {
                    T[(n >> (18 - 6 * i) & 63) as usize] as char
                } else {
                    '='
                });
            }
        }
        out
    }

    /// Un PNG de `w`×`h` de un solo color.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 20, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// Las imágenes del último cuadro que trajo lista.
    fn ultimas(frames: &[Frame]) -> Vec<crate::imagenes::Colocacion> {
        frames
            .iter()
            .rev()
            .find_map(|f| f.imagenes.clone())
            .expect("un cuadro con imágenes")
    }

    #[test]
    fn a_kitty_png_reaches_the_app_with_its_pixels() {
        if !crate::imagenes::compiladas() {
            return;
        }
        let mut h = visible();
        // 16×32 px: dos celdas de ancho y dos de alto (las celdas son de 8×16).
        let cuerpo = base64(&png(16, 32));
        h.feed(format!("\x1b_Ga=T,f=100,q=2;{cuerpo}\x1b\\").as_bytes());
        h.steps();
        let frames = h.read();
        let lista = ultimas(&frames);
        assert_eq!(lista.len(), 1, "{lista:?}");
        let c = &lista[0];
        assert_eq!((c.col, c.fila, c.ancho_px, c.alto_px), (0, 0, 16, 32));
        assert_eq!(c.fuente, [0, 0, 16, 32]);
        assert_eq!((c.imagen.ancho, c.imagen.alto), (16, 32));
        let rgba = c
            .imagen
            .rgba
            .as_ref()
            .expect("la primera vez van los píxeles");
        assert_eq!(rgba.len(), 16 * 32 * 4);
        assert_eq!(&rgba[..4], &[200, 30, 20, 255]);
        // El cursor bajó: la imagen ocupa sus dos filas.
        let cursor = frames.iter().rev().find_map(|f| f.cursor).unwrap();
        assert!(cursor.y >= 1, "{cursor:?}");

        // Al bajar una línea la imagen sube, y va sin píxeles: la app ya los tiene.
        // Las filas que quedan debajo del cursor, más una: la pantalla sube una fila.
        for _ in cursor.y..4 {
            h.feed(b"\r\n");
        }
        h.steps();
        let lista = ultimas(&h.read());
        assert_eq!(lista.len(), 1, "{lista:?}");
        assert_eq!(lista[0].fila, -1, "{:?}", lista[0]);
        assert!(lista[0].imagen.rgba.is_none());

        // Al activarse otra vez (cuadro completo) van de nuevo.
        h.tx.send(ToWorker::Cmd(Cmd::Deactivate)).unwrap();
        h.tx.send(ToWorker::Cmd(Cmd::Activate)).unwrap();
        h.steps();
        let frames = h.read();
        let completo = frames.iter().find(|f| f.full).expect("un cuadro completo");
        let lista = completo.imagenes.as_ref().expect("con la lista");
        assert!(lista.iter().all(|c| c.imagen.rgba.is_some()));
    }

    /// Lo que el programa del panel recibe de vuelta.
    fn respuestas(h: &Harness) -> String {
        let mut out = Vec::new();
        while let Ok(m) = h.pty.try_recv() {
            if let ToPty::Reply(bytes) = m {
                out.extend(bytes);
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_program_cannot_learn_about_files_through_images() {
        // Quien escribe en el panel puede ser un servidor al otro lado de un `ssh`. Si pudiera pedir una imagen por
        // su ruta, el error le diría si ese archivo existe en esta computadora y cuánto mide.
        if !crate::imagenes::compiladas() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tsuba-kitty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // El nombre que se pide a los temporales, para que lo único que los detenga sea el medio.
        let hay = dir.join("tty-graphics-protocol-hay.png");
        std::fs::write(&hay, png(24, 16)).unwrap();
        let no_hay = dir.join("tty-graphics-protocol-no-hay.png");
        for medio in ["f", "t", "s"] {
            for accion in ["q", "t", "T"] {
                for formato in ["f=100", "f=24,s=1,v=1", "f=24,s=1,v=1,S=9999999"] {
                    let pide = |ruta: &std::path::Path| {
                        let mut h = visible();
                        let cuerpo = base64(ruta.to_str().unwrap().as_bytes());
                        h.feed(
                            format!("\x1b_Ga={accion},i=7,{formato},t={medio};{cuerpo}\x1b\\")
                                .as_bytes(),
                        );
                        h.steps();
                        let dibujada = h
                            .read()
                            .iter()
                            .any(|f| f.imagenes.as_ref().is_some_and(|i| !i.is_empty()));
                        (dibujada, respuestas(&h))
                    };
                    let (si, no) = (pide(&hay), pide(&no_hay));
                    let caso = format!("t={medio}, a={accion}, {formato}");
                    assert!(
                        !si.0 && si.1.contains("unsupported medium"),
                        "{caso}: {si:?} si existe y {no:?} si no"
                    );
                    assert_eq!(si, no, "{caso}");
                }
            }
        }
        assert!(hay.exists(), "borró un archivo de la persona");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_images_frames_bring_none() {
        let mut h = visible();
        h.feed(b"hola");
        h.steps();
        let frames = h.read();
        assert!(!frames.is_empty());
        assert!(
            frames
                .iter()
                .all(|f| f.imagenes.as_ref().is_none_or(Vec::is_empty))
        );
    }
}
