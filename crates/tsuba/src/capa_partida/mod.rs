//! La capa partida (spec GitHub 5.1, boceto `github-v2.html`): una capa de plugin con `Sheet::split`, que cubre la
//! terminal. Arriba la barra: la cara y el nombre del proyecto, cuándo se leyó, el grupo de pestañas y la ×.
//! Debajo, dos mitades iguales: la lista con sus filtros y el detalle del elegido, con el arte quieto detrás (el kanji
//! al 5 %, el aro y el grabado). Al cambiar de pestaña, la lista y el detalle son hojas que se deslizan (`hojas.rs`);
//! la barra y el arte se quedan.
//!
//! Lo que no ha llegado de GitHub entra como esqueleto (`Load::Loading`): la misma estructura con «#———» y rayas que
//! laten, y al llegar, esqueleto y contenido se cruzan en `LENTO`. Si GitHub no contestó (`Load::Failed`), las rayas
//! se quedan quietas y la lista ofrece «Reintentar». Todo se mueve con el reloj de la app (`App::now`); lo que se
//! recuerda entre una capa y la siguiente (el cambio de hoja, los cruces, el menú abierto, el foco del teclado) está en
//! `Partida`.

mod vista;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::{markdown, space};
use iced::{Element, Task};
use tsuba_plugin::{Block, Button, ButtonId, Half, LayerId, Load, MAX_MD, Sheet, Split};

use crate::app::{App, Message};
use crate::chrome::INSET;
use crate::hojas::{self, Cambio};
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::LENTO;
use crate::md;
use crate::rail::cara_de;

use vista::{Ctx, DATO_VALOR, vista};

/// Lo que la capa se separa del encabezado y del pie, para que su borde no toque el marco.
const LINE_GAP: f32 = 4.0;

/// Cuántos `Block::Md` de un detalle se leen y se dibujan, entre los de `blocks` y los de `foot`, y cuánto texto suman.
const MDS: usize = 32;
const MDS_TEXTO: usize = 128 * 1024;

/// Los lugares que tiene la vista para los detalles. Uno se vacía al dibujarse sin él, y pueden llegar varias capas antes
/// de un cuadro: con solo los dos que se ven, la siguiente tomaría uno todavía ocupado.
const LUGARES: usize = 8;

/// Lo que la app recuerda de una capa partida entre una capa y la siguiente del plugin.
#[derive(Clone, Debug)]
pub struct Partida {
    /// La hoja que sale y cómo: la capa de antes, con la otra pestaña.
    pub cambio: Option<(Cambio, Box<Split>)>,
    /// Cuándo pasó de `Loading` a `Ready` la lista (0) y el detalle (1), y la mitad `Loading` que se veía: el
    /// esqueleto que sale se dibuja con ella, no con los datos que llegaron, y se cruza con el contenido en `LENTO`.
    pub cruce: [Option<(Instant, Box<Half>)>; 2],
    /// Desde cuándo late el esqueleto.
    pub latido: Instant,
    /// `Conn::since` en el reloj de la app: cuándo llegó y qué edad tenía.
    pub leido: Option<(Instant, Duration)>,
    /// El botón del detalle cuyo menú está abierto.
    pub menu: Option<ButtonId>,
    /// La pestaña con el foco del teclado.
    pub foco: Option<usize>,
    /// Los `Block::Md` ya leídos del detalle de ahora, del que sale y del esqueleto que se cruza.
    cuerpos: Vec<Cuerpo>,
    /// El turno del detalle de ahora y el del que sale: cada uno va en el lugar `turno % LUGARES` de la vista. Un detalle
    /// nuevo toma el turno que sigue, en un lugar vacío, y así empieza arriba y los otros conservan su desplazamiento.
    turno: usize,
    turno_sale: usize,
}

/// Un `Block::Md` ya leído: de qué texto, de qué repo y de qué número salió, y sus bloques.
#[derive(Clone, Debug)]
pub struct Cuerpo {
    texto: String,
    repo: Option<String>,
    numero: Option<String>,
    items: Vec<markdown::Item>,
}

impl Cuerpo {
    fn es(&self, texto: &str, repo: Option<&str>, numero: Option<&str>) -> bool {
        self.numero.as_deref() == numero && self.repo.as_deref() == repo && self.texto == texto
    }
}

/// Deja en el detalle `h` los `Block::Md` que caben en `MDS` y en `MDS_TEXTO`, y los demás bloques.
fn recortar(h: &mut Half) {
    let (mut cuantos, mut suma) = (0, 0);
    let mut cabe = |b: &Block| {
        let Block::Md { text, .. } = b else {
            return true;
        };
        cuantos += 1;
        // De cada uno no se lee más que `MAX_MD`.
        suma += text.len().min(MAX_MD);
        cuantos <= MDS && suma <= MDS_TEXTO
    };
    h.blocks.retain(&mut cabe);
    h.foot.retain(&mut cabe);
}

/// El número del elegido en el detalle `h`: «#304».
fn numero_de(h: &Half) -> Option<&str> {
    h.top.as_ref().map(|t| t.number.as_str())
}

impl Partida {
    pub fn nueva(ahora: Instant) -> Partida {
        Partida {
            cambio: None,
            cruce: [None, None],
            latido: ahora,
            leido: None,
            menu: None,
            foco: None,
            cuerpos: Vec::new(),
            turno: 0,
            turno_sale: LUGARES - 1,
        }
    }

    /// Llega `nueva` en `ahora` (y `reloj`, la hora del sistema) donde se veía `antes`. Con otra pestaña activa empieza
    /// un cambio de hoja, en la dirección de `hojas::direccion`; con la misma, la mitad que pasó de `Loading` a `Ready`
    /// empieza su cruce. El menú se cierra si su botón ya no lo ofrece.
    pub fn llega(
        &mut self,
        antes: Option<&Split>,
        nueva: &Split,
        ahora: Instant,
        reloj: SystemTime,
    ) {
        self.leido = nueva.conn.since.map(|s| {
            let cuando = UNIX_EPOCH + Duration::from_secs(s);
            (ahora, reloj.duration_since(cuando).unwrap_or_default())
        });
        if let Some(antes) = antes {
            let activa = |s: &Split| s.tabs.iter().position(|t| t.active);
            let id = |s: &Split| activa(s).map(|i| s.tabs[i].id.clone());
            let cual = |s: &Split| {
                let numero = numero_de(&s.detail).map(String::from);
                (s.owner.clone(), s.name.clone(), numero)
            };
            let otra_pestana = id(antes) != id(nueva);
            if otra_pestana {
                self.turno_sale = self.turno;
            }
            if otra_pestana || cual(antes) != cual(nueva) {
                self.turno += 1;
                if self.turno % LUGARES == self.turno_sale % LUGARES {
                    self.turno += 1;
                }
            }
            if let (Some(a), Some(d)) = (activa(antes), activa(nueva))
                && otra_pestana
            {
                let (desde, hacia) = hojas::direccion(a, d, true);
                let cambio = Cambio {
                    desde,
                    hacia,
                    empezo: ahora,
                };
                self.cambio = Some((cambio, Box::new(antes.clone())));
                self.cruce = [None, None];
                self.menu = None;
                if self.foco.is_some() {
                    self.foco = Some(d);
                }
                return;
            }
            for (i, (vieja, ya)) in [(&antes.list, &nueva.list), (&antes.detail, &nueva.detail)]
                .into_iter()
                .enumerate()
            {
                if vieja.state == Load::Loading && ya.state == Load::Ready {
                    self.cruce[i] = Some((ahora, Box::new(vieja.clone())));
                }
            }
        }
        if let Some(b) = &self.menu
            && menu_de(nueva, b).is_none()
        {
            self.menu = None;
        }
    }

    /// Lee los `Block::Md` de `nueva`, en el hilo de la interfaz. El que ya estaba no se vuelve a leer: la capa llega cada
    /// pocos segundos, casi siempre con lo mismo. Suelta los demás, salvo los del último cambio de pestaña y del último
    /// cruce, que se quedan hasta el siguiente. Va después de `llega`.
    fn leer(&mut self, nueva: &Split, lang: &str) {
        let mut antes = std::mem::take(&mut self.cuerpos);
        let sale = self.cambio.as_ref().map(|(_, s)| &s.detail);
        let cruza = self.cruce[1].as_ref().map(|(_, h)| &**h);
        for h in [Some(&nueva.detail), sale, cruza].into_iter().flatten() {
            let numero = numero_de(h);
            for b in h.blocks.iter().chain(&h.foot) {
                let Block::Md { text, repo } = b else {
                    continue;
                };
                let repo = repo.as_deref();
                let es = |c: &Cuerpo| c.es(text, repo, numero);
                if self.cuerpos.iter().any(es) {
                    continue;
                }
                let cuerpo = match antes.iter().position(es) {
                    Some(i) => antes.swap_remove(i),
                    None => Cuerpo {
                        texto: text.clone(),
                        repo: repo.map(Into::into),
                        numero: numero.map(Into::into),
                        items: md::cuerpo(text, repo, numero, lang),
                    },
                };
                self.cuerpos.push(cuerpo);
            }
        }
    }

    /// Los bloques del `Block::Md` `b` del detalle `h`; vacío si es de otra clase o si no dice nada.
    fn leido(&self, h: &Half, b: &Block) -> &[markdown::Item] {
        let Block::Md { text, repo } = b else {
            return &[];
        };
        self.cuerpos
            .iter()
            .find(|c| c.es(text, repo.as_deref(), numero_de(h)))
            .map_or(&[], |c| &c.items)
    }

    /// Si el detalle `h` trae algo que leer, en su pie o en un `Block::Md`, o todavía no se sabe porque está cargando.
    fn hay_que_leer(&self, h: &Half) -> bool {
        h.state == Load::Loading
            || !h.foot.is_empty()
            || h.blocks.iter().any(|b| !self.leido(h, b).is_empty())
    }

    /// Si algo de la capa `s` se mueve en `ahora`: un cambio de hoja, un cruce o el latido del esqueleto, que con
    /// `reducir` no late.
    pub fn moviendo(&self, s: &Split, ahora: Instant, reducir: bool) -> bool {
        self.cambio
            .as_ref()
            .is_some_and(|(c, _)| hojas::moviendo(c, ahora))
            || self.cruce.iter().flatten().any(|(t, _)| ahora < *t + LENTO)
            || (!reducir
                && [&s.list, &s.detail]
                    .iter()
                    .any(|h| h.state == Load::Loading))
    }
}

/// El botón `b` del detalle de `s` si abre un menú: lo trae, no está apagado y su menú no está vacío.
fn menu_de<'a>(s: &'a Split, b: &str) -> Option<&'a Button> {
    s.detail
        .buttons
        .iter()
        .find(|x| x.button == b && x.off.is_none() && !x.menu.is_empty())
}

// --- En la app ---

impl App {
    /// La capa partida de arriba, si la hay: su plugin, su id y su `Split`.
    pub(crate) fn partida_arriba(&self) -> Option<(&str, &str, &Split)> {
        let Some(Layer::Plugin(name, id)) = self.layers.top() else {
            return None;
        };
        let (_, sheet) = self.sheets.get(&(name.clone(), id.clone()))?;
        Some((name, id, sheet.split.as_deref()?))
    }

    /// Lo que hace llegar la capa `sheet` con la llave `key`: si es partida, le quita los `Block::Md` de más y pone al día
    /// su `Partida` (una nueva si no se veía); si no, suelta la que tenía. Va antes de guardar la hoja nueva, para
    /// comparar con la de antes.
    pub(crate) fn llega_partida(
        &mut self,
        key: &(String, LayerId),
        sheet: &mut Sheet,
        se_veia: bool,
    ) {
        let Some(nueva) = sheet.split.as_deref_mut() else {
            self.partidas.remove(key);
            return;
        };
        recortar(&mut nueva.detail);
        if !se_veia {
            self.partidas.remove(key);
        }
        let antes = se_veia
            .then(|| self.sheets.get(key).and_then(|(_, s)| s.split.as_deref()))
            .flatten();
        let ahora = self.now;
        let p = self
            .partidas
            .entry(key.clone())
            .or_insert_with(|| Partida::nueva(ahora));
        p.llega(antes, nueva, ahora, SystemTime::now());
        p.leer(nueva, self.lang);
    }

    /// Las partidas cuya hoja ya se soltó se sueltan también.
    pub(crate) fn soltar_partidas(&mut self) {
        let sheets = &self.sheets;
        self.partidas.retain(|k, _| sheets.contains_key(k));
    }

    /// Las capas partidas que se ven en `now`, con su `Partida`.
    fn partidas_visibles(&self) -> Vec<(&Split, &Partida)> {
        self.layers
            .visible(self.now)
            .into_iter()
            .filter_map(|l| match l {
                Layer::Plugin(n, i) => Some((n, i)),
                _ => None,
            })
            .filter_map(|key| {
                let s = self.sheets.get(&key)?.1.split.as_deref()?;
                Some((s, self.partidas.get(&key)?))
            })
            .collect()
    }

    /// Si alguna capa partida que se ve se mueve: mientras tanto se piden cuadros.
    pub(crate) fn partidas_moving(&self) -> bool {
        self.partidas_visibles()
            .iter()
            .any(|(s, p)| p.moviendo(s, self.now, self.reducir))
    }

    /// Si alguna capa partida que se ve dice «hace N s»: entonces se dibuja cada segundo.
    pub(crate) fn partidas_cuentan(&self) -> bool {
        self.partidas_visibles()
            .iter()
            .any(|(s, _)| s.conn.since.is_some())
    }

    /// La capa partida `id` de `name`, en `at`, en el instante del último cuadro.
    pub(crate) fn partida_view<'a>(
        &'a self,
        name: &'a str,
        id: &'a str,
        s: &'a Split,
        at: Rect,
    ) -> Element<'a, Message> {
        let key = (name.to_owned(), id.to_owned());
        let Some(p) = self.partidas.get(&key) else {
            return space().into();
        };
        let layer = Layer::Plugin(key.0, key.1);
        let kanji = self
            .tabs
            .get(self.active)
            .and_then(|t| cara_de(self, &t.proyecto).kanji);
        let rise = self.layers.rise(&layer, self.now, self.reducir);
        let c = Ctx {
            name,
            id,
            at: Rect {
                y: at.y + rise,
                ..at
            },
            alpha: self.layers.alpha(&layer, self.now),
            abierta: self.layers.top() == Some(&layer),
            advance: self.ui_advance,
            term: crate::preview::grid_font(&self.family),
            term_advance: crate::font::advance(&self.family, DATO_VALOR[0]) / DATO_VALOR[0],
            kanji,
            lang: self.lang,
            reducir: self.reducir,
        };
        vista(s, p, self.now, &c)
    }

    /// La caja de una capa partida, sobre el área de la terminal (la de `.term` en el boceto): a los lados, la mitad
    /// del margen del cuerpo; arriba y abajo, a `LINE_GAP` de las líneas del encabezado y del pie.
    pub(crate) fn partida_rect(&self) -> Rect {
        let c = &self.chrome;
        let y = c.header.y + c.header.h + LINE_GAP;
        Rect {
            x: c.body.x - INSET / 2.0,
            y,
            w: c.body.w + INSET,
            h: (c.footer.y - LINE_GAP - y).max(0.0),
        }
    }

    /// Abre el menú del botón `menu` de la capa `layer` de `name` (o lo cierra, con `None` o si ya estaba abierto), si
    /// es la de arriba.
    pub(crate) fn partida_menu(&mut self, name: String, layer: LayerId, menu: Option<ButtonId>) {
        if self.layers.top() != Some(&Layer::Plugin(name.clone(), layer.clone())) {
            return;
        }
        if let Some(p) = self.partidas.get_mut(&(name, layer)) {
            p.menu = if p.menu == menu { None } else { menu };
        }
    }

    /// Esc con el menú de una capa partida abierto: lo cierra y la capa se queda.
    pub(crate) fn partida_menu_abierto(&self) -> Option<Message> {
        let (name, id, _) = self.partida_arriba()?;
        let key = (name.to_owned(), id.to_owned());
        self.partidas.get(&key)?.menu.as_ref()?;
        Some(Message::PartidaMenu(key.0, key.1, None))
    }

    /// Las teclas de una capa partida arriba (el `tablist` del boceto): Tab le da el foco a la pestaña activa y
    /// Shift+Tab se lo quita; con el foco, las flechas pasan a la de al lado y la eligen, y Enter o espacio eligen la
    /// del foco. `None` si la tecla no es suya.
    pub(crate) fn partida_tecla(&mut self, key: &Key, mods: Modifiers) -> Option<Task<Message>> {
        let (name, id, s) = self.partida_arriba()?;
        let (name, id) = (name.to_owned(), id.to_owned());
        let botones: Vec<(ButtonId, bool)> = s
            .tabs
            .iter()
            .map(|t| (t.button.clone(), t.active))
            .collect();
        let activa = botones.iter().position(|(_, a)| *a);
        let p = self.partidas.get_mut(&(name.clone(), id.clone()))?;
        let otras = mods.control() || mods.alt() || mods.logo();
        let elegir = |i: usize| {
            let (b, activa) = &botones[i];
            (!activa).then(|| Message::PluginClick(name.clone(), id.clone(), b.clone()))
        };
        let clic = match key {
            _ if otras || botones.is_empty() => return None,
            Key::Named(Named::Tab) if mods.shift() => {
                p.foco = None;
                None
            }
            Key::Named(Named::Tab) => {
                p.foco = Some(activa.unwrap_or(0));
                None
            }
            Key::Named(
                Named::ArrowLeft | Named::ArrowUp | Named::ArrowRight | Named::ArrowDown,
            ) => {
                let foco = p.foco?;
                let paso = match key {
                    Key::Named(Named::ArrowLeft | Named::ArrowUp) => botones.len() - 1,
                    _ => 1,
                };
                let i = (foco + paso) % botones.len();
                p.foco = Some(i);
                elegir(i)
            }
            Key::Named(Named::Enter | Named::Space) => elegir(p.foco?),
            Key::Character(c) if c.as_str() == " " => elegir(p.foco?),
            _ => return None,
        };
        Some(clic.map_or_else(Task::none, |m| self.handle(m)))
    }

    /// Un clic, en cualquier lugar, quita el foco del teclado de las pestañas, como `Tocable` lo quita del resto.
    pub(crate) fn partida_clic(&mut self) {
        for p in self.partidas.values_mut() {
            p.foco = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use iced::advanced::Layout as Placed;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::operation::{Operation, Scrollable};
    use iced::advanced::widget::{Id, Tree};
    use iced::advanced::{Shell, clipboard};
    use iced::{Color, Point, Rectangle, Size, Vector, mouse, window};
    use tsuba_plugin::{Anchor, Art, Conn, FromPlugin, MenuItem, Tab, ToPlugin, Tone, Top};

    use super::*;
    use crate::header::tests::{headless, px, render_en};
    use crate::look::MEDIO;
    use crate::look::tests::poner;
    use crate::panel_proyecto::tests::textos;
    use crate::tab_life::tests::with_tabs;
    use crate::tema::contraste;
    use crate::tema::tests::los_14;
    use crate::tocable::tests::{Viva, mano};

    pub(super) fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn mitad(state: Load) -> Half {
        Half {
            state,
            filters: Vec::new(),
            items: Vec::new(),
            top: None,
            blocks: Vec::new(),
            foot: Vec::new(),
            buttons: Vec::new(),
        }
    }

    fn tab(id: &str, icon: &str, text: &str, active: bool) -> Tab {
        Tab {
            id: id.into(),
            icon: icon.into(),
            text: text.into(),
            count: 4,
            active,
            button: format!("tab:{id}"),
        }
    }

    /// Una capa de GitHub sin nada que no se pida: PR activa, las dos mitades vacías y sin arte.
    pub(super) fn split(issues: bool) -> Split {
        Split {
            face: None,
            owner: "estudio-ana".into(),
            name: "kiosko-api".into(),
            conn: Conn {
                text: "en vivo".into(),
                tone: Tone::Green,
                hollow: false,
                since: None,
            },
            tabs: vec![
                tab("prs", "git-pull-request", "PR", !issues),
                tab("issues", "record", "Issues", issues),
            ],
            list: mitad(Load::Ready),
            detail: mitad(Load::Ready),
            art: Art {
                kanji: None,
                ring: false,
                image: None,
            },
        }
    }

    pub(super) fn boton(text: &str, icon: &str, primary: bool) -> Button {
        Button {
            text: text.into(),
            icon: icon.into(),
            button: text.to_lowercase(),
            primary,
            off: None,
            menu: Vec::new(),
        }
    }

    pub(super) fn capa(s: Split) -> Message {
        Message::Plugin(
            "github".into(),
            FromPlugin::Layer {
                id: "github".into(),
                anchor: Anchor::Center,
                sheet: Sheet {
                    label: "GITHUB".into(),
                    title: "estudio-ana/kiosko-api".into(),
                    max_h: 640.0,
                    split: Some(Box::new(s)),
                    ..Sheet::default()
                },
            },
        )
    }

    pub(super) fn llave() -> (String, LayerId) {
        ("github".into(), "github".into())
    }

    #[test]
    fn the_split_layer_keeps_off_the_header_and_footer_lines() {
        let app = with_tabs(&["a"], 0);
        let (c, at) = (app.chrome, app.partida_rect());
        // A los lados, la mitad del margen del cuerpo; arriba y abajo, 4 px desde la línea del encabezado y la del
        // pie: pegada a una, su borde haría doble línea.
        assert_eq!(at.x, c.body.x - INSET / 2.0);
        assert_eq!(at.x + at.w, c.body.x + c.body.w + INSET / 2.0);
        assert_eq!(at.y - (c.header.y + c.header.h), 4.0);
        assert_eq!(c.footer.y - (at.y + at.h), 4.0);
    }

    #[test]
    fn a_layer_update_with_another_tab_starts_a_change() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(capa(split(false)));
        assert!(
            app.partidas[&llave()].cambio.is_none(),
            "al abrirse no hay cambio"
        );
        // La misma pestaña, otra vez: tampoco.
        let _ = app.update(capa(split(false)));
        assert!(app.partidas[&llave()].cambio.is_none());
        // Issues, a la derecha de PR, entra por la derecha.
        let _ = app.update(capa(split(true)));
        let (cambio, antes) = app.partidas[&llave()].cambio.clone().expect("un cambio");
        assert_eq!((cambio.desde, cambio.hacia), hojas::direccion(0, 1, true));
        assert_eq!(cambio.empezo, app.now);
        assert!(antes.tabs[0].active, "la hoja que sale es la de PR");
        assert!(app.moving(), "mientras se deslizan se piden cuadros");
        // Y de vuelta a PR, por la izquierda.
        let _ = app.update(Message::Frame(app.now + MEDIO));
        let _ = app.update(capa(split(false)));
        let (cambio, _) = app.partidas[&llave()].cambio.clone().expect("otro cambio");
        assert_eq!((cambio.desde, cambio.hacia), hojas::direccion(1, 0, true));
    }

    #[test]
    fn loading_then_ready_crosses_over() {
        let t0 = Instant::now();
        let mut p = Partida::nueva(t0);
        let mut cargando = split(true);
        cargando.list.state = Load::Loading;
        cargando.detail.state = Load::Loading;
        let listo = split(true);
        p.llega(Some(&cargando), &listo, t0, SystemTime::now());
        let cruces: Vec<_> = p
            .cruce
            .iter()
            .map(|c| c.as_ref().map(|(t, h)| (*t, h.state.clone())))
            .collect();
        assert_eq!(
            cruces,
            [Some((t0, Load::Loading)), Some((t0, Load::Loading))]
        );
        assert!(p.cambio.is_none());
        assert!(p.moviendo(&listo, t0 + ms(100), false));
        assert!(!p.moviendo(&listo, t0 + LENTO, false));
    }

    /// Una capa con «Fusionar» y su menú en el detalle.
    fn con_menu(error: Option<&str>) -> Split {
        let mut s = split(false);
        let mut fusionar = boton("Fusionar", "git-merge", true);
        fusionar.button = "fusionar:318".into();
        fusionar.menu = vec![MenuItem {
            text: "Squash y fusionar".into(),
            button: "squash:318".into(),
            checked: Some(true),
            danger: false,
        }];
        if let Some(e) = error {
            fusionar.menu.push(MenuItem {
                text: e.into(),
                button: "nota:318".into(),
                checked: None,
                danger: false,
            });
        }
        fusionar.menu.push(MenuItem {
            text: "Fusionar ahora en main".into(),
            button: "ahora:318:abc".into(),
            checked: None,
            danger: true,
        });
        s.detail.buttons = vec![fusionar];
        s
    }

    #[test]
    fn the_merge_menu_stays_open_until_esc() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(capa(con_menu(None)));
        let abrir = Message::PartidaMenu(
            "github".into(),
            "github".into(),
            Some("fusionar:318".into()),
        );
        let _ = app.update(abrir.clone());
        assert_eq!(app.partidas[&llave()].menu.as_deref(), Some("fusionar:318"));
        // Un clic en «Fusionar ahora» va al plugin, y la capa que llega con el error deja el menú abierto.
        let _ = app.update(Message::PluginClick(
            "github".into(),
            "github".into(),
            "ahora:318:abc".into(),
        ));
        let _ = app.update(capa(con_menu(Some("GitHub no lo fusionó"))));
        assert_eq!(app.partidas[&llave()].menu.as_deref(), Some("fusionar:318"));
        // Esc cierra el menú y la capa se queda; el siguiente, la capa.
        let _ = app.update(Message::Escape);
        assert_eq!(app.partidas[&llave()].menu, None);
        assert!(app.partida_arriba().is_some());
        let _ = app.update(Message::Escape);
        assert!(app.partida_arriba().is_none());
        // Si el botón ya no ofrece su menú (se apagó), se cierra solo.
        let _ = app.update(capa(con_menu(None)));
        let _ = app.update(abrir);
        let mut apagado = con_menu(None);
        apagado.detail.buttons[0].off = Some("La CI falla".into());
        let _ = app.update(capa(apagado));
        assert_eq!(app.partidas[&llave()].menu, None);
    }

    #[test]
    fn the_tabs_take_the_keyboard() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let _ = app.update(capa(split(false)));
        let tecla = |k: Key| iced::keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Tab),
            location: iced::keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        };
        let _ = app.update(Message::Key(tecla(Key::Named(Named::Tab))));
        assert_eq!(
            app.partidas[&llave()].foco,
            Some(0),
            "Tab da el foco a la activa"
        );
        // Lo que la app le manda al plugin: solo los clics en las pestañas.
        let clics = |app: &App| -> Vec<String> {
            app.plugins
                .sent
                .borrow()
                .iter()
                .filter_map(|(to, m)| match m {
                    ToPlugin::Clicked { layer, button }
                        if to.as_deref() == Some("github") && layer == "github" =>
                    {
                        Some(button.clone())
                    }
                    _ => None,
                })
                .collect()
        };
        let _ = app.update(Message::Key(tecla(Key::Named(Named::ArrowRight))));
        assert_eq!(
            app.partidas[&llave()].foco,
            Some(1),
            "la flecha pasa a Issues"
        );
        assert_eq!(clics(&app), ["tab:issues"], "y la elige");
        // El plugin contesta con Issues activa: Enter y espacio sobre la activa no piden nada.
        let _ = app.update(capa(split(true)));
        let _ = app.update(Message::Key(tecla(Key::Named(Named::Enter))));
        let _ = app.update(Message::Key(tecla(Key::Named(Named::Space))));
        assert_eq!(clics(&app), ["tab:issues"]);
        // La flecha de vuelta elige PR; mientras el plugin no conteste, Enter, espacio (con nombre o como letra) la
        // vuelven a pedir.
        let _ = app.update(Message::Key(tecla(Key::Named(Named::ArrowLeft))));
        assert_eq!(app.partidas[&llave()].foco, Some(0));
        let _ = app.update(Message::Key(tecla(Key::Named(Named::Enter))));
        let _ = app.update(Message::Key(tecla(Key::Named(Named::Space))));
        let _ = app.update(Message::Key(tecla(Key::Character(" ".into()))));
        assert_eq!(
            clics(&app),
            ["tab:issues", "tab:prs", "tab:prs", "tab:prs", "tab:prs"]
        );
        let _ = app.update(Message::Key(tecla(Key::Character("a".into()))));
        let al_pty = app
            .sent
            .borrow()
            .iter()
            .filter(|(id, c)| *id == pane && matches!(c, tsuba_term::Cmd::Key(_)))
            .count();
        assert_eq!(al_pty, 0, "con la capa partida, lo escrito no va al PTY");
        // Shift+Tab le quita el foco; sin foco, las flechas no son suyas.
        let mut atras = tecla(Key::Named(Named::Tab));
        if let iced::keyboard::Event::KeyPressed { modifiers, .. } = &mut atras {
            *modifiers = Modifiers::SHIFT;
        }
        let _ = app.update(Message::Key(atras));
        assert_eq!(app.partidas[&llave()].foco, None);
        assert!(
            app.partida_tecla(&Key::Named(Named::ArrowLeft), Modifiers::empty())
                .is_none()
        );
    }

    /// Un clic quita el foco del teclado de las pestañas, como en el resto de la app: el anillo no sigue a la pestaña
    /// que eligió el clic, ni vuelve cuando la capa llega otra vez.
    #[test]
    fn a_click_takes_the_ring_off_the_tabs() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(capa(split(false)));
        let tab = iced::keyboard::Event::KeyPressed {
            key: Key::Named(Named::Tab),
            modified_key: Key::Named(Named::Tab),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Tab),
            location: iced::keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        };
        let clic =
            |status| Message::Pointer(mouse::Event::ButtonPressed(mouse::Button::Left), status);
        // El clic que se queda una pestaña (capturado), y el plugin que contesta con ella activa.
        let _ = app.update(Message::Key(tab.clone()));
        assert_eq!(app.partidas[&llave()].foco, Some(0));
        let _ = app.update(clic(iced::event::Status::Captured));
        assert_eq!(app.partidas[&llave()].foco, None, "el clic en una pestaña");
        let _ = app.update(capa(split(true)));
        assert_eq!(app.partidas[&llave()].foco, None, "ni sigue a la elegida");
        // Un clic en cualquier otro lugar, que nadie captura.
        let _ = app.update(Message::Key(tab));
        assert_eq!(app.partidas[&llave()].foco, Some(1));
        let _ = app.update(clic(iced::event::Status::Ignored));
        assert_eq!(app.partidas[&llave()].foco, None, "un clic fuera");
        let _ = app.update(capa(split(true)));
        assert_eq!(app.partidas[&llave()].foco, None, "ni vuelve con la capa");
    }

    // --- El cuerpo y el pie ---

    /// Para cuando ya nada se mueve.
    const QUIETA: Duration = Duration::from_secs(1);

    /// Un cuerpo con de todo, como el del boceto (`barra-panel-markdown.html`).
    const CUERPO: &str = "\
## Objetivo

<!-- lo que sigue lo llenó el equipo -->
En el mostrador, quien atiende ve en el sistema **la misma fecha de regreso** que trae el recibo del préstamo. Hoy,
si un libro tiene una *renovación* pendiente (#2087), el recibo y los correos dicen `3-1` y el mostrador dice `2-1`.

## Qué cambia

- El mostrador lee la fecha renovada y, si no hay, la original.
- La búsqueda acepta las dos formas.
  - Con guion o sin él.

```json
{
  \"libro\": \"1\",
  \"copia\": \"1\",
  \"regreso\": \"3-1\"
}
```

> [!NOTE]
> Lo cuenta https://example.com/prestamos.

### Dónde se ve

| Dónde | Hoy | Después |
|---|---|---|
| Recibo | 3-1 | 3-1 |
| Mostrador | 2-1 | 3-1 |

## Criterios

- [x] El recibo y el mostrador dicen lo mismo
- [ ] Se puede buscar por cualquiera de las dos
";

    fn md(text: &str) -> Block {
        Block::Md {
            text: text.into(),
            repo: Some("estudio-ana/kiosko-api".into()),
        }
    }

    fn seccion(title: &str) -> Block {
        Block::Section {
            title: title.into(),
        }
    }

    fn fila(left: &str, right: &str) -> Block {
        Block::Row {
            left: left.into(),
            right: right.into(),
            tone: Tone::Green,
            mono: false,
        }
    }

    /// Lo que dice el pie de una acción que salió mal.
    fn aviso() -> Block {
        Block::Row {
            left: "Empezar aquí".into(),
            right: "no se pudo".into(),
            tone: Tone::Rust,
            mono: false,
        }
    }

    fn al_empezar() -> Vec<Block> {
        let datos = [
            ("Rama", "issue/2148-el-prestamo-muestra-la-fecha"),
            ("Desde", "main"),
            ("Worktree", "~/Sites/kiosko-api-2148"),
            ("Esta terminal", "árbol limpio: se puede"),
        ];
        let datos = datos.map(|(label, value)| Block::Data {
            label: label.into(),
            value: value.into(),
        });
        std::iter::once(seccion("Al empezar"))
            .chain(datos)
            .collect()
    }

    /// Una capa con el casco y el aro detrás, y en el detalle el `n` con `blocks` y `foot`.
    fn con_detalle(issues: bool, n: u32, blocks: Vec<Block>, foot: Vec<Block>) -> Split {
        let mut s = split(issues);
        s.art = Art {
            kanji: None,
            ring: true,
            image: Some("casco".into()),
        };
        s.detail.top = Some(Top {
            meta: vec!["Issue".into()],
            chips: vec!["kind:fix".into()],
            number: format!("#{n}"),
            title: "El préstamo muestra la fecha de regreso real".into(),
        });
        s.detail.blocks = blocks;
        s.detail.foot = foot;
        s.detail.buttons = vec![
            boton("GitHub", "arrow-square-out", false),
            boton("Empezar aquí", "terminal-window", false),
            boton("Empezar en worktree", "git-branch", true),
        ];
        s
    }

    fn issue(n: u32, body: &str) -> Split {
        con_detalle(true, n, vec![md(body)], al_empezar())
    }

    /// La app en una ventana, con los widgets que recuerda entre un cuadro y el siguiente.
    struct Pantalla {
        app: App,
        tree: Tree,
    }

    /// Las zonas que se desplazan de la mitad derecha, de arriba abajo: dónde están y cuánto se han corrido.
    struct Corridas(f32, Vec<(Rectangle, f32)>);

    impl Operation for Corridas {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            _: Option<&Id>,
            bounds: Rectangle,
            _: Rectangle,
            corrida: Vector,
            _: &mut dyn Scrollable,
        ) {
            // Ni la lista ni lo que se desplaza a lo ancho dentro del cuerpo.
            if bounds.x > self.0 - 60.0 && bounds.width > self.0 - 60.0 {
                self.1.push((bounds, corrida.y));
            }
        }
    }

    impl Pantalla {
        fn nueva(w: f32, h: f32) -> Pantalla {
            crate::palette::tests::space_mono();
            crate::palette::tests::space_grotesk();
            crate::palette::tests::fraunces();
            let mut app = with_tabs(&["a"], 0);
            let _ = app.update(Message::Window(window::Event::Resized(Size::new(w, h))));
            Pantalla {
                app,
                tree: Tree::empty(),
            }
        }

        /// Llega `s` y pasan `despues`: con `QUIETA`, ya nada se mueve.
        fn llega(&mut self, s: Split, despues: Duration) {
            let _ = self.app.update(capa(s));
            self.foto();
            let _ = self.app.update(Message::Frame(self.app.now + despues));
            self.foto();
        }

        fn foto(&mut self) -> Vec<u8> {
            render_en(&mut self.tree, self.app.view(), self.app.window)
        }

        fn ancho(&self) -> f32 {
            self.app.window.width
        }

        /// La mitad derecha, bajo la barra.
        fn detalle(&self) -> Rectangle {
            let at = self.app.partida_rect();
            let x = at.x + at.w / 2.0;
            Rectangle::new(
                Point::new(x, at.y + 58.0),
                Size::new(at.x + at.w - 1.0 - x, at.h - 59.0),
            )
        }

        fn corridas(&mut self) -> Vec<(Rectangle, f32)> {
            let renderer = headless();
            let mut vista = self.app.view();
            self.tree.diff(vista.as_widget());
            let node = vista.as_widget_mut().layout(
                &mut self.tree,
                &renderer,
                &Limits::new(Size::ZERO, self.app.window),
            );
            let mut corridas = Corridas(self.app.window.width / 2.0, Vec::new());
            vista.as_widget_mut().operate(
                &mut self.tree,
                Placed::new(&node),
                &renderer,
                &mut corridas,
            );
            corridas.1.retain(|(r, _)| r.height > 1.0);
            corridas.1
        }

        /// Los mensajes de `eventos` con el puntero en `p`.
        fn manda(&mut self, p: Point, eventos: &[mouse::Event]) -> Vec<Message> {
            let renderer = headless();
            let size = self.app.window;
            let mut vista = self.app.view();
            self.tree.diff(vista.as_widget());
            let node = vista.as_widget_mut().layout(
                &mut self.tree,
                &renderer,
                &Limits::new(Size::ZERO, size),
            );
            let mut mensajes = Vec::new();
            // Antes de un evento siempre hubo un cuadro.
            let cuadro = iced::Event::Window(window::Event::RedrawRequested(Instant::now()));
            let eventos = eventos.iter().copied().map(iced::Event::Mouse);
            for e in std::iter::once(cuadro).chain(eventos) {
                vista.as_widget_mut().update(
                    &mut self.tree,
                    &e,
                    Placed::new(&node),
                    mouse::Cursor::Available(p),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut mensajes),
                    &Rectangle::with_size(size),
                );
            }
            mensajes
        }

        /// Rueda `y` px hacia abajo sobre `zona`.
        fn rueda(&mut self, zona: Rectangle, y: f32) {
            self.manda(
                zona.center(),
                &[mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -y },
                }],
            );
        }
    }

    /// Los colores de `zona` en `foto`, por renglones.
    fn colores(foto: &[u8], ancho: f32, zona: Rectangle) -> Vec<Vec<[u8; 3]>> {
        let (x0, x1) = (zona.x.ceil() as u32, (zona.x + zona.width).floor() as u32);
        (zona.y.ceil() as u32..(zona.y + zona.height).floor() as u32)
            .map(|y| {
                (x0..x1)
                    .map(|x| px(foto, ancho, x as f32, y as f32))
                    .collect()
            })
            .collect()
    }

    /// Los renglones de `zona` donde hay algo más que su fondo, el color de su esquina.
    fn con_tinta(foto: &[u8], ancho: f32, zona: Rectangle) -> Vec<bool> {
        let filas = colores(foto, ancho, zona);
        let fondo = filas[0][0];
        filas
            .iter()
            .map(|f| f.iter().any(|c| *c != fondo))
            .collect()
    }

    #[test]
    fn the_body_scrolls_and_the_foot_stays() {
        let mut p = Pantalla::nueva(1200.0, 800.0);
        p.llega(issue(2148, CUERPO), QUIETA);
        let zonas = p.corridas();
        let [(cuerpo, 0.0), (pie, 0.0)] = zonas[..] else {
            panic!("{zonas:?}")
        };
        // El pie va justo debajo del cuerpo, sobre los botones, y cabe entero.
        let detalle = p.detalle();
        assert!(cuerpo.y + cuerpo.height <= pie.y, "{cuerpo:?} {pie:?}");
        let botones = detalle.y + detalle.height - 65.0;
        assert!(
            (pie.y + pie.height - botones).abs() < 1.5,
            "{pie:?} {botones}"
        );
        let antes = p.foto();
        assert!(
            con_tinta(&antes, p.ancho(), cuerpo)
                .iter()
                .filter(|t| **t)
                .count()
                > 100
        );
        let (ancho, abajo) = (
            p.ancho(),
            Rectangle {
                y: cuerpo.y + cuerpo.height,
                height: detalle.y + detalle.height - cuerpo.y - cuerpo.height,
                ..detalle
            },
        );
        let datos = textos(&p.app);
        for t in [
            "AL EMPEZAR",
            "~/Sites/kiosko-api-2148",
            "Empezar en worktree",
        ] {
            let r = crate::panel_proyecto::tests::donde(&datos, t);
            assert!(
                r.y >= abajo.y && r.y + r.height <= abajo.y + abajo.height,
                "{t} {r:?}"
            );
        }
        p.rueda(cuerpo, 150.0);
        assert_eq!(p.corridas(), [(cuerpo, 150.0), (pie, 0.0)]);
        let despues = p.foto();
        assert!(colores(&antes, ancho, cuerpo) != colores(&despues, ancho, cuerpo));
        assert!(colores(&antes, ancho, abajo) == colores(&despues, ancho, abajo));
        // Hasta el final: la última casilla se ve, y debajo de ella no queda medio cuerpo vacío.
        p.rueda(cuerpo, 9000.0);
        let foto = p.foto();
        let tinta = con_tinta(&foto, ancho, cuerpo);
        let ultimo = tinta.iter().rposition(|t| *t).expect("algo escrito");
        assert!(tinta.len() - ultimo < 40, "{} de {}", ultimo, tinta.len());
    }

    #[test]
    fn a_low_window_keeps_120_px_of_body() {
        for alto in [500.0, 480.0] {
            let mut p = Pantalla::nueva(1000.0, alto);
            let mut s = issue(2148, CUERPO);
            s.detail.foot.insert(0, aviso());
            p.llega(s, QUIETA);
            let zonas = p.corridas();
            let (cuerpo, pie) = (zonas[0].0, zonas[1].0);
            assert!(cuerpo.height >= 119.0, "{alto}: {cuerpo:?}");
            // Los botones se ven enteros, y del pie, lo primero: lo que dijo la acción.
            let detalle = p.detalle();
            assert!(
                pie.y + pie.height <= detalle.y + detalle.height - 64.0,
                "{pie:?}"
            );
            assert!(pie.height >= 27.0, "{alto}: {pie:?}");
            let foto = p.foto();
            let aviso = Rectangle {
                height: 27.0,
                ..pie
            };
            assert!(con_tinta(&foto, p.ancho(), aviso).contains(&true));
            // Lo demás se alcanza con la rueda, sin mover el cuerpo.
            p.rueda(pie, 9000.0);
            let despues = p.corridas();
            assert!(despues[1].1 > 0.0 && despues[0].1 == 0.0, "{despues:?}");
        }
    }

    #[test]
    fn what_an_action_said_is_seen_in_any_window() {
        let pr = con_detalle(false, 318, vec![md(CUERPO)], vec![aviso()]);
        let mut con_aviso = issue(2148, CUERPO);
        con_aviso.detail.foot.insert(0, aviso());
        for (nombre, s) in [("issue", con_aviso), ("pr", pr)] {
            for alto in [800.0, 460.0, 440.0, 400.0, 300.0] {
                let mut p = Pantalla::nueva(1000.0, alto);
                p.llega(s.clone(), QUIETA);
                let zonas = p.corridas();
                let pie = zonas.last().expect("el pie").0;
                // El aviso entero, con sus letras.
                let vistos = textos(&p.app);
                let dice = crate::panel_proyecto::tests::donde(&vistos, "no se pudo");
                assert!(
                    dice.y >= pie.y && dice.y + dice.height <= pie.y + pie.height,
                    "{nombre}, {alto}: {dice:?} en {pie:?}"
                );
                assert!(con_tinta(&p.foto(), p.ancho(), dice).contains(&true));
                // Debajo, los botones, dentro de la capa.
                let boton = crate::panel_proyecto::tests::donde(&vistos, "GitHub");
                let detalle = p.detalle();
                assert!(boton.y >= pie.y + pie.height, "{nombre}, {alto}: {boton:?}");
                assert!(
                    boton.y + boton.height + 10.0 <= detalle.y + detalle.height,
                    "{nombre}, {alto}: {boton:?} en {detalle:?}"
                );
            }
        }
    }

    #[test]
    fn only_so_many_md_are_read_and_drawn() {
        let mut p = Pantalla::nueva(1200.0, 800.0);
        // Lo que la app guarda de la capa, que es lo que dibuja en cada cuadro.
        let quedan = |p: &Pantalla| {
            let d = &p.app.partida_arriba().expect("la capa").2.detail;
            let md = |b: &&Block| matches!(b, Block::Md { .. });
            [&d.blocks, &d.foot].map(|b| b.iter().filter(md).count())
        };
        let cuerpos = |p: &Pantalla| p.app.partidas[&llave()].cuerpos.len();
        // De más, distintos y repetidos, contando los del pie.
        let muchos = |n: usize| {
            (0..n)
                .map(|i| md(&format!("párrafo {i}")))
                .collect::<Vec<_>>()
        };
        p.llega(con_detalle(true, 1, muchos(5_000), muchos(9)), QUIETA);
        assert_eq!((quedan(&p), cuerpos(&p)), ([32, 0], 32));
        p.llega(
            con_detalle(true, 2, vec![md("x"); 5_000], Vec::new()),
            QUIETA,
        );
        assert_eq!((quedan(&p), cuerpos(&p)), ([32, 0], 1));
        let mut foot = muchos(30);
        foot.insert(0, aviso());
        p.llega(con_detalle(true, 3, muchos(10), foot), QUIETA);
        assert_eq!(quedan(&p), [10, 22]);
        // Y hasta 128 KiB entre todos. De uno cuenta lo que se lee de él.
        let largo = "palabra ".repeat(5_000);
        let blocks = vec![md(&largo), md(&largo), md(&largo), md(&largo), md("x")];
        p.llega(con_detalle(true, 4, blocks, vec![md("x")]), QUIETA);
        assert_eq!(quedan(&p), [3, 0]);
        let enorme = "palabra ".repeat(20_000);
        p.llega(
            con_detalle(true, 5, vec![md(&enorme); 3], Vec::new()),
            QUIETA,
        );
        assert_eq!(quedan(&p), [2, 0]);
        // Lo que no es Markdown se queda.
        let mut blocks = muchos(40);
        blocks.push(fila("lint", "pasa"));
        p.llega(con_detalle(false, 6, blocks, Vec::new()), QUIETA);
        assert!(textos(&p.app).iter().any(|(t, _)| t == "lint"));
    }

    #[test]
    fn the_parsed_body_is_kept() {
        let mut p = Pantalla::nueva(1200.0, 800.0);
        p.llega(issue(2148, CUERPO), QUIETA);
        // Dónde quedó cada cuerpo leído: si se lee otra vez, cambia de lugar.
        let donde = |p: &Pantalla| -> Vec<_> {
            let cuerpos = &p.app.partidas[&llave()].cuerpos;
            cuerpos.iter().map(|c| c.items.as_ptr()).collect()
        };
        let antes = donde(&p);
        assert_eq!(antes.len(), 1);
        let zona = p.corridas()[0].0;
        p.rueda(zona, 150.0);
        // La misma capa, cada 5 s, y otra con lo demás distinto.
        for _ in 0..3 {
            p.llega(issue(2148, CUERPO), QUIETA);
            assert_eq!(donde(&p), antes);
        }
        let mut otra = issue(2148, CUERPO);
        otra.detail.foot.truncate(2);
        otra.conn.text = "sin red".into();
        p.llega(otra, QUIETA);
        assert_eq!(donde(&p), antes);
        assert_eq!(p.corridas()[0].1, 150.0);
        // Editado: se lee otra vez, se ve lo nuevo y no se mueve.
        let zona = p.corridas()[0].0;
        let (foto, ancho) = (p.foto(), p.ancho());
        p.llega(issue(2148, &CUERPO.replace("formas", "maneras")), QUIETA);
        assert_ne!(donde(&p), antes);
        assert_eq!(donde(&p).len(), 1, "el de antes se suelta");
        assert_eq!(p.corridas()[0].1, 150.0);
        let nueva = p.foto();
        assert!(colores(&foto, ancho, zona) != colores(&nueva, ancho, zona));
        // Otro issue, con el mismo texto, empieza arriba; y al volver, también.
        for n in [2149, 2148] {
            p.llega(issue(n, CUERPO), QUIETA);
            assert_eq!(p.corridas()[0].1, 0.0, "{n}");
            let zona = p.corridas()[0].0;
            p.rueda(zona, 90.0);
        }
    }

    #[test]
    fn both_sheets_keep_their_body() {
        let mut p = Pantalla::nueva(1200.0, 800.0);
        let negro = "M".repeat(60);
        // El de antes llena el primer renglón; el que entra, el tercero.
        let (pr, entra) = (format!("{negro}\n\n\n"), format!("x\n\n\n\n---\n\n{negro}"));
        p.llega(con_detalle(false, 318, vec![md(&pr)], Vec::new()), QUIETA);
        let zona = p.corridas()[0].0;
        let renglon = |p: &mut Pantalla, y: f32| {
            let (foto, ancho) = (p.foto(), p.ancho());
            let zona = Rectangle::new(
                Point::new(zona.x + 80.0, zona.y + y),
                Size::new(300.0, 16.0),
            );
            con_tinta(&foto, ancho, zona).iter().filter(|t| **t).count()
        };
        let (arriba, abajo) = (10.0, 10.0 + 24.0 + 22.0 + 1.0 + 22.0);
        assert!(renglon(&mut p, arriba) > 5);
        assert_eq!(renglon(&mut p, abajo), 0);
        let _ = p.app.update(capa(issue(2148, &entra)));
        let leidos = |p: &Pantalla| p.app.partidas[&llave()].cuerpos.len();
        assert_eq!(leidos(&p), 2);
        // A medio cambio se ven los dos.
        let _ = p.app.update(Message::Frame(p.app.now + ms(60)));
        assert!(
            renglon(&mut p, arriba) > 5,
            "la hoja que sale perdió su texto"
        );
        let _ = p.app.update(Message::Frame(p.app.now + ms(60)));
        assert!(renglon(&mut p, abajo) > 5, "la que entra no trae el suyo");
        // La capa llega otra vez a medio cambio: ninguno se pierde.
        let _ = p.app.update(capa(issue(2148, &entra)));
        assert_eq!(leidos(&p), 2);
        // Al terminar, solo el nuevo.
        let _ = p.app.update(Message::Frame(p.app.now + QUIETA));
        assert_eq!(renglon(&mut p, arriba), 0);
        assert!(renglon(&mut p, abajo) > 5);
    }

    #[test]
    fn a_tab_change_keeps_each_scroll() {
        let largo = "un renglón\n\n".repeat(60);
        let mut p = Pantalla::nueva(1200.0, 800.0);
        p.llega(
            con_detalle(false, 318, vec![md(&largo)], Vec::new()),
            QUIETA,
        );
        let zona = p.corridas()[0].0;
        p.rueda(zona, 300.0);
        // La que sale se queda donde iba, y la que entra, arriba, también al acabar el cambio.
        p.llega(issue(2148, &largo), ms(60));
        let mut corridas: Vec<f32> = p.corridas().iter().map(|c| c.1).collect();
        corridas.sort_by(f32::total_cmp);
        assert_eq!(
            corridas,
            [0.0, 0.0, 300.0],
            "el pie, la que entra y la que sale"
        );
        let _ = p.app.update(Message::Frame(p.app.now + QUIETA));
        p.foto();
        assert_eq!(p.corridas()[0].1, 0.0);
    }

    #[test]
    fn another_issue_starts_at_the_top() {
        let largo = "un renglón\n\n".repeat(60);
        let pr = |n| con_detalle(false, n, vec![md(&largo)], Vec::new());
        // Cuánto van corridas las zonas, de la que más a la que menos, sin las que van arriba.
        let corridas = |p: &mut Pantalla| -> Vec<f32> {
            let zonas = p.corridas();
            zonas
                .into_iter()
                .map(|c| c.1)
                .filter(|y| *y > 0.0)
                .collect()
        };
        let corre = |p: &mut Pantalla| {
            let zona = p.corridas()[0].0;
            p.rueda(zona, 300.0);
            assert_eq!(corridas(p), [300.0]);
        };
        // Otro issue a medio cambio de pestaña: el que sale sigue donde iba y el elegido va arriba.
        let mut p = Pantalla::nueva(1200.0, 800.0);
        p.llega(pr(318), QUIETA);
        corre(&mut p);
        for n in [2148, 2149, 2150, 2151, 2152] {
            let _ = p.app.update(capa(issue(n, &largo)));
            // La app fecha la capa con la hora de verdad, y dibujar en una prueba tarda: el cambio apenas va.
            let partida = p.app.partidas.get_mut(&llave()).expect("la partida");
            partida.cambio.as_mut().expect("el cambio").0.empezo = p.app.now;
            p.foto();
            assert_eq!(corridas(&mut p), [300.0], "{n}");
        }
        let _ = p.app.update(Message::Frame(p.app.now + QUIETA));
        p.foto();
        assert!(corridas(&mut p).is_empty());
        // De vuelta a PR a medio cambio: cada uno con el suyo.
        corre(&mut p);
        p.llega(pr(318), ms(20));
        p.llega(issue(2152, &largo), ms(20));
        assert!(corridas(&mut p).is_empty());
        // Varias capas sin que se dibuje un cuadro entre ellas.
        let _ = p.app.update(Message::Frame(p.app.now + QUIETA));
        p.foto();
        corre(&mut p);
        for n in [1, 2, 3] {
            let _ = p.app.update(capa(issue(n, &largo)));
        }
        assert!(corridas(&mut p).is_empty());
        // El mismo número en otro repo.
        corre(&mut p);
        let mut otro = issue(3, &largo);
        otro.name = "kiosko-next".into();
        p.llega(otro, QUIETA);
        assert!(corridas(&mut p).is_empty());
    }

    #[test]
    fn a_pr_body_takes_the_whole_width() {
        let mut p = Pantalla::nueva(1200.0, 800.0);
        let blocks = vec![
            seccion("CI"),
            fila("lint", "pasa"),
            seccion("Revisiones"),
            fila("leo", "aprobó"),
            seccion("Cambios"),
            fila("src/lib.rs", "+18 −2"),
            seccion("Descripción"),
            md(&"palabra ".repeat(60)),
        ];
        p.llega(con_detalle(false, 318, blocks.clone(), Vec::new()), QUIETA);
        let vistos = textos(&p.app);
        let en = |t: &str| crate::panel_proyecto::tests::donde(&vistos, t);
        let (ci, rev, cambios, desc) =
            (en("CI"), en("REVISIONES"), en("CAMBIOS"), en("DESCRIPCIÓN"));
        // Las tres, en dos columnas; «Descripción», debajo de las dos y desde la orilla.
        assert_eq!((ci.y, ci.x), (cambios.y, rev.x));
        assert!(cambios.x > ci.x + 200.0);
        assert_eq!(desc.x, ci.x);
        assert!(
            desc.y > en("aprobó").y && desc.y > en("+18 −2").y,
            "{desc:?}"
        );
        // El texto llega más allá de la mitad, y hasta el margen.
        let (foto, detalle) = (p.foto(), p.detalle());
        let debajo = Rectangle::new(
            Point::new(cambios.x + 20.0, desc.y + desc.height + 6.0),
            Size::new(detalle.x + detalle.width - 24.0 - cambios.x - 20.0, 70.0),
        );
        let tinta = con_tinta(&foto, p.ancho(), debajo);
        assert!(tinta.iter().filter(|t| **t).count() > 20, "{debajo:?}");
        // Uno que no dice nada no deja su título.
        for vacio in ["", "<!-- plantilla -->\n"] {
            let mut blocks = blocks.clone();
            blocks[7] = md(vacio);
            p.llega(con_detalle(false, 318, blocks, Vec::new()), QUIETA);
            let vistos = textos(&p.app);
            assert!(vistos.iter().all(|(t, _)| t != "DESCRIPCIÓN"), "{vacio:?}");
            assert!(vistos.iter().any(|(t, _)| t == "CAMBIOS"));
        }
    }

    #[test]
    fn the_layer_says_there_is_more_in_github() {
        let mut p = Pantalla::nueva(1200.0, 800.0);
        let hondo = format!("{}x", "> ".repeat(40));
        // El mismo texto en los dos: cada uno enlaza al suyo.
        for n in [2148, 2149] {
            p.llega(issue(n, &hondo), QUIETA);
            // El último renglón es el enlace, a 18 px del fondo: un clic lo abre.
            let zona = p.corridas()[0].0;
            p.rueda(zona, 9000.0);
            let en = Point::new(zona.x + 24.0 + 30.0, zona.y + zona.height - 18.0 - 12.0);
            let clic = [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ];
            let url = format!("https://github.com/estudio-ana/kiosko-api/issues/{n}");
            let mensajes = p.manda(en, &clic);
            assert!(
                mensajes
                    .iter()
                    .any(|m| matches!(m, Message::Enlace(u) if *u == url)),
                "{n}: {mensajes:?}"
            );
        }
    }

    /// `s` sin nada detrás del detalle.
    fn sin_arte(s: &Split) -> Split {
        Split {
            art: split(true).art,
            ..s.clone()
        }
    }

    /// El contraste de cada palabra de `zona` con lo que lleva detrás: el más alto de sus px contra el color que más se
    /// repite en su caja. Sin las rayas ni lo que mide menos de 12 px de ancho, que en estos tamaños no llega a su color.
    fn palabras(foto: &[u8], ancho: f32, zona: Rectangle) -> Vec<f32> {
        const AIRE: usize = 3;
        let filas = colores(foto, ancho, zona);
        let hoja = filas[0][0];
        let (w, h) = (filas[0].len(), filas.len());
        let mut contrastes = Vec::new();
        let mut y = 0;
        while y < h {
            let alto = filas[y..]
                .iter()
                .take_while(|f| f.iter().any(|c| *c != hoja))
                .count();
            let banda = &filas[y..y + alto];
            let mut x = 0;
            let hay = |x: usize| banda.iter().any(|f| f[x] != hoja);
            while alto > 2 && x < w {
                if !hay(x) {
                    x += 1;
                    continue;
                }
                let (desde, mut hasta) = (x, x);
                while x < w && x - hasta <= AIRE {
                    if hay(x) {
                        hasta = x;
                    }
                    x += 1;
                }
                let caja: Vec<[u8; 3]> = banda
                    .iter()
                    .flat_map(|f| &f[desde.saturating_sub(AIRE)..(hasta + AIRE).min(w)])
                    .copied()
                    .collect();
                // Una raya que sigue al texto del renglón: un solo px de alto.
                let mas_alta = (desde..=hasta)
                    .map(|x| banda.iter().filter(|f| f[x] != hoja).count())
                    .max();
                if hasta - desde < 12 || mas_alta <= Some(2) {
                    continue;
                }
                let mut veces = HashMap::new();
                for c in &caja {
                    *veces.entry(*c).or_insert(0) += 1;
                }
                let (&fondo, _) = veces.iter().max_by_key(|(_, n)| **n).expect("px");
                let color = |[r, g, b]: [u8; 3]| Color::from_rgb8(r, g, b);
                contrastes.push(
                    veces
                        .keys()
                        .map(|c| contraste(color(*c), color(fondo)))
                        .fold(1.0, f32::max),
                );
            }
            y += alto.max(1);
        }
        contrastes
    }

    #[test]
    fn a_long_body_reads_where_it_is_painted() {
        let texto = format!(
            "## Objetivo\n\n{}\n\n- uno **dos** *tres*\n\n",
            "Quien atiende ve la fecha de regreso del recibo ([aquí](https://example.com)). "
                .repeat(6)
        )
        .repeat(4);
        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            let mut p = Pantalla::nueva(1000.0, 700.0);
            let mut s = issue(2148, &texto);
            // En mayúsculas: a 11 px, las minúsculas no llegan a su color.
            let aviso = Block::Row {
                left: "MERGE".into(),
                right: "MMMMMM".into(),
                tone: Tone::Rust,
                mono: false,
            };
            s.detail.foot.insert(0, aviso);
            p.llega(s, QUIETA);
            let zonas = p.corridas();
            for corre in [0.0, 9000.0] {
                p.rueda(zonas[0].0, corre);
                let (foto, ancho) = (p.foto(), p.ancho());
                for (zona, _) in &zonas {
                    let medidas = palabras(&foto, ancho, *zona);
                    assert!(medidas.len() > 8, "{nombre}: {medidas:?}");
                    let peor = medidas.iter().copied().fold(f32::MAX, f32::min);
                    assert!(peor >= 4.5, "{nombre}, {corre}: {peor} en {zona:?}");
                }
            }
        }
    }

    /// Cuánto cambia el detalle por lo que lleva detrás: cuántos px son otros que en la misma capa sin él.
    fn arte(antes: Option<&Split>, s: &Split, despues: Duration) -> usize {
        let en = |sin: bool| {
            let quitado = |s: &Split| if sin { sin_arte(s) } else { s.clone() };
            let mut p = Pantalla::nueva(1000.0, 700.0);
            // Sin el latido del esqueleto, que depende del reloj.
            p.app.reducir = true;
            if let Some(antes) = antes {
                let antes = quitado(antes);
                p.llega(antes, QUIETA);
            }
            let s = quitado(s);
            p.llega(s, despues);
            let (foto, ancho, detalle) = (p.foto(), p.ancho(), p.detalle());
            colores(&foto, ancho, detalle).concat()
        };
        let (con, sin) = (en(false), en(true));
        con.iter().zip(&sin).filter(|(a, b)| a != b).count()
    }

    #[test]
    fn the_engraving_stays_where_there_is_nothing_to_read() {
        let sin_cuerpo = con_detalle(
            false,
            318,
            vec![seccion("CI"), fila("lint", "pasa")],
            Vec::new(),
        );
        let quieto = arte(None, &sin_cuerpo, QUIETA);
        assert!(quieto > 5000, "{quieto}");
        // Un cuerpo que no dice nada tampoco lo quita; un aviso de la capa, tampoco.
        let mut plantilla = sin_cuerpo.clone();
        plantilla
            .detail
            .blocks
            .extend([seccion("Descripción"), md("<!-- plantilla -->")]);
        assert!(arte(None, &plantilla, QUIETA) > 5000);
        let mut aviso = split(false);
        aviso.art = sin_cuerpo.art.clone();
        aviso.detail.blocks = vec![Block::Say {
            text: "Vincular en Ajustes".into(),
        }];
        assert!(arte(None, &aviso, QUIETA) > 5000);
        // Con algo que leer, en el cuerpo o en el pie, no está.
        let pr = con_detalle(
            false,
            318,
            vec![seccion("Descripción"), md("hola")],
            Vec::new(),
        );
        let solo_pie = con_detalle(false, 318, Vec::new(), vec![fila("Aprobar", "no se pudo")]);
        for s in [&issue(2148, CUERPO), &issue(2148, ""), &pr, &solo_pie] {
            assert_eq!(arte(None, s, QUIETA), 0);
        }
        // Mientras carga no se sabe si habrá: no sale para irse enseguida.
        for cargado in [issue(2148, CUERPO), pr.clone()] {
            let mut cargando = cargado.clone();
            cargando.detail.state = Load::Loading;
            cargando.detail.top = None;
            cargando.detail.blocks.clear();
            assert_eq!(arte(None, &cargando, ms(60)), 0);
            assert_eq!(arte(Some(&cargando), &cargado, ms(60)), 0);
        }
        // De una pestaña sin qué leer a otra con, se funde con la hoja que sale.
        let issue = issue(2148, CUERPO);
        assert!(arte(Some(&sin_cuerpo), &issue, ms(30)) > 1000);
        assert_eq!(arte(Some(&sin_cuerpo), &issue, QUIETA), 0);
    }

    // --- Los botones ---

    /// La caja del único botón del detalle, `b`, con el detalle en `estado`: lo que cambia entre la capa con él y sin él.
    fn caja_del_boton(b: &Button, estado: &Load) -> Rectangle {
        let foto = |botones: Vec<Button>| {
            let mut p = Pantalla::nueva(1000.0, 700.0);
            // Sin el latido del esqueleto, que depende del reloj.
            p.app.reducir = true;
            // Y con la misma hora: el reloj del pie (HH:MM) cambia si el minuto pasa entre las dos fotos.
            let _ = p.app.update(Message::Clock(
                UNIX_EPOCH + Duration::from_secs(1_800_000_000),
            ));
            let mut s = split(false);
            s.detail.state = estado.clone();
            s.detail.buttons = botones;
            p.llega(s, QUIETA);
            (p.foto(), p.ancho())
        };
        let ((con, w), (sin, _)) = (foto(vec![b.clone()]), foto(Vec::new()));
        let w = w as usize;
        let (mut x0, mut y0, mut x1, mut y1) = (w, usize::MAX, 0, 0);
        for (i, (p, q)) in con.chunks(4).zip(sin.chunks(4)).enumerate() {
            if p != q {
                let (x, y) = (i % w, i / w);
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
            }
        }
        assert!(x0 < x1, "no se ve el botón");
        let caja = Rectangle::new(
            Point::new(x0 as f32, y0 as f32),
            Size::new((x1 - x0) as f32, (y1 - y0) as f32),
        );
        // 32 de alto; uno lleno se pasa un px arriba y abajo por su orilla suavizada.
        assert!((32.0..=34.0).contains(&caja.height), "{caja:?}");
        caja
    }

    /// La capa con solo `b` en el detalle, en `estado`, ya quieta.
    fn con_boton(b: Button, estado: Load, reducir: bool) -> Pantalla {
        let mut p = Pantalla::nueva(1000.0, 700.0);
        p.app.reducir = reducir;
        let mut s = split(false);
        s.detail.state = estado;
        s.detail.buttons = vec![b];
        p.llega(s, QUIETA);
        p
    }

    #[test]
    fn the_split_layer_buttons_answer_with_time() {
        let b = boton("Empezar aquí", "terminal-window", false);
        let caja = caja_del_boton(&b, &Load::Ready);
        // Un px de su fondo, entre la letra y su borde derecho.
        let en = Point::new(caja.x + caja.width - 4.0, caja.center_y());
        let (fuera, encima) = (mouse::Cursor::Unavailable, mouse::Cursor::Available(en));
        let fondo = |v: &mut Viva<'_>, cursor| px(&v.pixeles(cursor), v.size.width, en.x, en.y);
        let t0 = Instant::now();
        let p = con_boton(b.clone(), Load::Ready, false);
        let mut v = Viva::de(p.app.view(), p.app.window);
        v.cuadro(t0, fuera);
        let reposo = fondo(&mut v, fuera);
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(mouse::Event::CursorMoved { position: en }, encima);
        v.cuadro(t0, encima);
        v.cuadro(t0 + MEDIO / 2, encima);
        let medio = fondo(&mut v, encima);
        v.cuadro(t0 + MEDIO, encima);
        let lleno = fondo(&mut v, encima);
        assert_ne!(reposo, lleno);
        for i in 0..3 {
            let (a, b) = (reposo[i].min(lleno[i]), reposo[i].max(lleno[i]));
            assert!(
                (a..=b).contains(&medio[i]),
                "{reposo:?} {medio:?} {lleno:?}"
            );
        }
        assert!(
            medio != reposo && medio != lleno,
            "{reposo:?} {medio:?} {lleno:?}"
        );
        // Soltarlo encima va al plugin.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::PluginClick(n, i, b)]
                if n == "github" && i == "github" && b == "empezar aquí"),
            "{:?}",
            v.mensajes
        );
        // Con «reducir movimiento», ya en el primer cuadro.
        let q = con_boton(b, Load::Ready, true);
        let mut v = Viva::de(q.app.view(), q.app.window);
        v.cuadro(t0, fuera);
        let quieto = fondo(&mut v, fuera);
        v.raton(mouse::Event::CursorMoved { position: en }, encima);
        v.cuadro(t0, encima);
        let primero = fondo(&mut v, encima);
        v.cuadro(t0 + MEDIO, encima);
        assert_ne!(primero, quieto);
        assert_eq!(primero, fondo(&mut v, encima));
        // El que tiene menú lo abre.
        let fusionar = con_menu(None).detail.buttons.remove(0);
        let caja = caja_del_boton(&fusionar, &Load::Ready);
        let encima = mouse::Cursor::Available(caja.center());
        let r = con_boton(fusionar, Load::Ready, false);
        let mut v = Viva::de(r.app.view(), r.app.window);
        v.cuadro(t0, encima);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::PartidaMenu(n, i, Some(b))]
                if n == "github" && i == "github" && b == "fusionar:318"),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn a_skeleton_button_does_nothing() {
        let b = boton("Empezar aquí", "terminal-window", false);
        let caja = caja_del_boton(&b, &Load::Loading);
        let encima = mouse::Cursor::Available(caja.center());
        let p = con_boton(b, Load::Loading, true);
        let mut v = Viva::de(p.app.view(), p.app.window);
        v.cuadro(Instant::now(), encima);
        // Sin mano: lo que la capa pone en el resto de su fondo.
        assert_ne!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(
            mouse::Event::CursorMoved {
                position: caja.center(),
            },
            encima,
        );
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    }
}
