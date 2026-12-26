//! La pila de avisos flotantes: qué se ve, en qué orden y cuándo cuenta un clic. Esto es puro: aquí solo la lista del
//! plugin (`FromPlugin::Avisos`) y lo que Javier hizo con ella. La ventana que la muestra está en `ventana.rs` (y lo de
//! AppKit, en `nativa.rs`), su dibujo, en `vista.rs`, y su sonido, en `sonido.rs`. En Linux también pueden ir como
//! notificaciones del escritorio (`escritorio.rs`).

pub(crate) mod escritorio;
#[cfg(target_os = "linux")]
mod hyprland;
pub(crate) mod kandy;
#[cfg(target_os = "macos")]
mod nativa;
pub(crate) mod sonido;
pub(crate) mod ventana;
pub(crate) mod vista;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tsuba_plugin::{Aviso, BotonAviso, ButtonId, Clase, PaneRef};

/// Un clic no cuenta hasta `GUARDA` después de que el aviso apareció o se movió: así no se aprueba el que subió justo
/// bajo el cursor.
pub const GUARDA: Duration = Duration::from_millis(400);
/// Cuánto se ve un Terminó desde que apareció.
pub const VIVE_TERMINO: Duration = Duration::from_secs(8);
/// Las filas que se ven antes de doblar las demás en «+N».
pub const TOPE: usize = 3;
/// Uno nuevo del mismo panel y clase que otro que salió hace menos de esto no suena: lo reemplaza (el permiso sin
/// botones y, enseguida, su tarjeta con otro id).
pub const REEMPLAZA: Duration = Duration::from_secs(3);

/// Qué ve Javier ahora.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mirando {
    /// La ventana principal tiene el foco (`App::window_focused`).
    pub ventana: bool,
    /// El panel con el foco.
    pub panel: Option<PaneRef>,
}

/// Lo que cabe de un aviso en su fila: todo su detalle en `vista::RENGLONES` renglones, y sus botones con «Ir ›» en un
/// renglón (`vista::cabe_en_la_fila`); si no caben, `lista` dice si van uno por renglón en vez de no ir. Depende solo
/// del aviso y de las letras: una fila no cambia mientras tenga su id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cabe {
    pub detalle: bool,
    pub botones: bool,
    pub lista: bool,
}

#[cfg(test)]
impl Cabe {
    /// Todo cabe: para las pruebas que no miden.
    pub const TODO: Cabe = Cabe {
        detalle: true,
        botones: true,
        lista: false,
    };
}

/// Los botones de `aviso` que se ven si su detalle cabe (`detalle`) o no: sin el detalle entero no va ninguno que
/// aprueba.
pub fn sin_los_que_aprueban(aviso: &Aviso, detalle: bool) -> impl Iterator<Item = &BotonAviso> {
    aviso.botones.iter().filter(move |b| detalle || !b.aprueba)
}

/// Una fila de la pila, con lo suyo: la app guarda las últimas para dibujarlas y medir la ventana.
#[derive(Clone, Debug, PartialEq)]
pub enum Fila {
    Aviso {
        aviso: Box<Aviso>,
        botones: Vec<BotonAviso>,
        /// En un Terminó, cuánto le queda: de 1 a 0.
        queda: Option<f32>,
        /// Si sus botones van uno por renglón (`Cabe::lista`).
        lista: bool,
    },
    /// Las que no caben bajo `TOPE`: cuántas y la clase más urgente de ellas.
    Mas { n: usize, clase: Clase },
}

/// La lista del plugin y lo que Javier hizo con ella. Lo de un aviso se olvida cuando deja de venir en la lista.
#[derive(Debug, Default)]
pub struct Pila {
    avisos: Vec<Aviso>,
    /// Los escondidos con «–»: no se ven, pero siguen contando para Kandy.
    escondidos: HashSet<String>,
    /// Los cerrados con «×».
    cerrados: HashSet<String>,
    /// Los Terminó cuyo panel Javier vio: ya no vuelven.
    vistos: HashSet<String>,
    /// Cuándo llegó cada uno.
    aparecio: HashMap<String, Instant>,
    /// Cuándo cambió por última vez su lugar en las filas, o lo que tiene arriba.
    movio: HashMap<String, Instant>,
    /// Los ids de las últimas filas, en orden; los de «+N» no están.
    orden: Vec<String>,
    /// Los que se vieron sin sus botones que aprueban: el clic en uno de esos no cuenta.
    sin_aprueba: HashSet<String>,
    /// Los que se vieron sin ningún botón del plugin, porque no cabían: solo con «Ir ›».
    sin_botones: HashSet<String>,
    /// Desde cuándo está «+N» donde está: apareció o cambió lo que tiene arriba.
    mas_desde: Option<Instant>,
    /// Los que ya se soltaron a la terminal, con `soltar` o con `vence`: cada uno una vez. Ya no se contestan desde el
    /// aviso.
    soltados: HashSet<String>,
    /// «+N» se pulsó: se ven todas.
    desplegada: bool,
    /// Los que ya salieron en las filas, doblados en «+N» también: no vuelven a sonar.
    salieron: HashSet<String>,
    /// Los que salieron por primera vez y aún no se piden con `recien_vistos`, sin los que reemplazan a otro.
    recien: Vec<(String, Clase)>,
    /// Cuándo salió por última vez uno de cada panel y clase, en los últimos `REEMPLAZA`.
    ultimos: Vec<(String, Clase, Instant)>,
}

impl Mirando {
    /// Javier ve el panel `pane`: la ventana tiene el foco y el panel también.
    fn ve(&self, pane: &str) -> bool {
        self.ventana && self.panel.as_deref() == Some(pane)
    }
}

/// El orden de las clases: la más urgente primero.
fn urgencia(clase: Clase) -> u8 {
    match clase {
        Clase::Permiso => 0,
        Clase::Pregunta => 1,
        Clase::Termino => 2,
    }
}

impl Pila {
    /// La lista nueva del plugin, entera.
    pub fn poner(&mut self, avisos: Vec<Aviso>, now: Instant) {
        let ids: HashSet<&str> = avisos.iter().map(|a| a.id.as_str()).collect();
        self.escondidos.retain(|id| ids.contains(id.as_str()));
        self.cerrados.retain(|id| ids.contains(id.as_str()));
        self.vistos.retain(|id| ids.contains(id.as_str()));
        self.aparecio.retain(|id, _| ids.contains(id.as_str()));
        self.movio.retain(|id, _| ids.contains(id.as_str()));
        self.sin_aprueba.retain(|id| ids.contains(id.as_str()));
        self.sin_botones.retain(|id| ids.contains(id.as_str()));
        self.soltados.retain(|id| ids.contains(id.as_str()));
        self.salieron.retain(|id| ids.contains(id.as_str()));
        for aviso in &avisos {
            self.aparecio.entry(aviso.id.clone()).or_insert(now);
        }
        self.avisos = avisos;
    }

    /// Lo que se ve ahora, en orden. Un Terminó cuyo panel Javier está viendo queda visto y ya no vuelve.
    pub fn filas(
        &mut self,
        mirando: &Mirando,
        cabe: impl Fn(&Aviso) -> Cabe,
        now: Instant,
    ) -> Vec<Fila> {
        let mut visibles: Vec<&Aviso> = Vec::new();
        for aviso in &self.avisos {
            if self.escondidos.contains(&aviso.id) || self.cerrados.contains(&aviso.id) {
                continue;
            }
            if aviso.clase == Clase::Termino {
                if self.vistos.contains(&aviso.id) || self.vivido(aviso, now) >= VIVE_TERMINO {
                    continue;
                }
                if mirando.ve(&aviso.pane) {
                    self.vistos.insert(aviso.id.clone());
                    continue;
                }
            } else if mirando.ve(&aviso.pane) {
                continue;
            }
            visibles.push(aviso);
        }
        // Estable: dos del mismo segundo quedan como los mandó el plugin.
        visibles.sort_by_key(|a| (urgencia(a.clase), a.desde));

        self.ultimos
            .retain(|(_, _, cuando)| now.saturating_duration_since(*cuando) < REEMPLAZA);
        for aviso in &visibles {
            if !self.salieron.insert(aviso.id.clone()) {
                continue;
            }
            let mismo = |(pane, clase, _): &(String, Clase, Instant)| {
                *pane == aviso.pane && *clase == aviso.clase
            };
            if !self.ultimos.iter().any(mismo) {
                self.recien.push((aviso.id.clone(), aviso.clase));
            }
            self.ultimos.retain(|u| !mismo(u));
            self.ultimos.push((aviso.pane.clone(), aviso.clase, now));
        }

        if visibles.len() <= TOPE {
            self.desplegada = false;
        }
        let (filas, resto) = if self.desplegada {
            (visibles.as_slice(), &[][..])
        } else {
            visibles.split_at(visibles.len().min(TOPE))
        };

        // Se movió si cambió su índice o lo que tiene arriba: las filas no miden lo mismo, y otro aviso en el lugar
        // del de arriba la corre aunque su índice siga igual.
        let orden: Vec<String> = filas.iter().map(|a| a.id.clone()).collect();
        for (i, id) in orden.iter().enumerate() {
            if self.orden.get(..=i) != Some(&orden[..=i]) {
                self.movio.insert(id.clone(), now);
            }
        }
        if resto.is_empty() {
            self.mas_desde = None;
        } else if self.mas_desde.is_none() || self.orden != orden {
            self.mas_desde = Some(now);
        }
        self.orden = orden;

        let mut salen = Vec::with_capacity(filas.len() + 1);
        for aviso in filas {
            let cabe = cabe(aviso);
            for (cabe, sin) in [
                (cabe.detalle, &mut self.sin_aprueba),
                (cabe.botones, &mut self.sin_botones),
            ] {
                if cabe {
                    sin.remove(&aviso.id);
                } else {
                    sin.insert(aviso.id.clone());
                }
            }
            let queda = (aviso.clase == Clase::Termino)
                .then(|| 1.0 - self.vivido(aviso, now).as_secs_f32() / VIVE_TERMINO.as_secs_f32());
            salen.push(Fila::Aviso {
                aviso: Box::new((*aviso).clone()),
                botones: if cabe.botones && !self.soltados.contains(&aviso.id) {
                    sin_los_que_aprueban(aviso, cabe.detalle).cloned().collect()
                } else {
                    Vec::new()
                },
                queda,
                lista: cabe.lista,
            });
        }
        if let Some(primero) = resto.first() {
            salen.push(Fila::Mas {
                n: resto.len(),
                clase: primero.clase,
            });
        }
        salen
    }

    /// Los que salieron en las filas por primera vez desde la última vez que se pidió, cada uno una vez. Uno que no
    /// salió porque Javier mira su panel no está, ni uno que reemplaza a otro de su panel y clase (`REEMPLAZA`).
    pub fn recien_vistos(&mut self) -> Vec<(String, Clase)> {
        std::mem::take(&mut self.recien)
    }

    /// Cuánto lleva en la lista.
    fn vivido(&self, aviso: &Aviso, now: Instant) -> Duration {
        self.aparecio
            .get(&aviso.id)
            .map_or(Duration::ZERO, |&desde| {
                now.saturating_duration_since(desde)
            })
    }

    /// Los botones que sueltan preguntas a la terminal, cada uno una vez por aviso: `soltar` si Javier ve su panel o si
    /// los avisos no se pueden mostrar (`activos` falso), y `vence` si lleva `esperar` en la lista o se escondió con
    /// «–». Un permiso solo trae `vence`: mientras tanto, su tarjeta del panel del agente también lo contesta.
    pub fn a_soltar(
        &mut self,
        mirando: &Mirando,
        activos: bool,
        esperar: Duration,
        now: Instant,
    ) -> Vec<ButtonId> {
        let mut salen = Vec::new();
        for aviso in &self.avisos {
            if self.soltados.contains(&aviso.id) {
                continue;
            }
            let ya = !activos || mirando.ve(&aviso.pane);
            let vencio = self.vivido(aviso, now) >= esperar || self.escondidos.contains(&aviso.id);
            let boton = [(ya, &aviso.soltar), (vencio, &aviso.vence)]
                .into_iter()
                .find_map(|(toca, boton)| boton.as_ref().filter(|_| toca));
            if let Some(boton) = boton {
                self.soltados.insert(aviso.id.clone());
                salen.push(boton.clone());
            }
        }
        salen
    }

    /// Cuándo vence el primero que espera su `vence`, con `esperar`: a esa hora hay que volver a mirar, se vea o no.
    pub fn vence_primero(&self, esperar: Duration) -> Option<Instant> {
        let espera = |a: &&Aviso| a.vence.is_some() && !self.soltados.contains(&a.id);
        let vence = |a: &Aviso| Some(*self.aparecio.get(&a.id)? + esperar);
        self.avisos.iter().filter(espera).filter_map(vence).min()
    }

    /// Si el aviso `id` ya se soltó a la terminal: solo lo recuerda, y se cierra con «×».
    pub fn soltado(&self, id: &str) -> bool {
        self.soltados.contains(id)
    }

    /// `Some(button)` si el clic cuenta: el botón es suyo y se vio, el aviso no se ha soltado y está `quieto`.
    pub fn clic(&self, id: &str, button: &str, now: Instant) -> Option<ButtonId> {
        if self.soltados.contains(id) {
            return None;
        }
        let aviso = self.avisos.iter().find(|a| a.id == id)?;
        let se_vio = |b: &BotonAviso| {
            !self.sin_botones.contains(id) && !(b.aprueba && self.sin_aprueba.contains(id))
        };
        let suyo = aviso.botones.iter().any(|b| b.id == button && se_vio(b))
            || aviso.soltar.as_deref() == Some(button);
        (suyo && self.quieto(id, now)).then(|| button.to_owned())
    }

    /// Si un clic en el aviso `id` cuenta, sea en un botón, en «Ir ›», en su cuerpo, «–» o «×»: está en las filas y
    /// ya pasó `GUARDA` desde que apareció y desde que se movió.
    pub fn quieto(&self, id: &str, now: Instant) -> bool {
        if !self.orden.iter().any(|o| o == id) {
            return false;
        }
        [self.aparecio.get(id), self.movio.get(id)]
            .into_iter()
            .flatten()
            .max()
            .is_some_and(|desde| now.saturating_duration_since(*desde) >= GUARDA)
    }

    /// Si un clic en «+N» cuenta: está en las filas y ya pasó `GUARDA` desde que apareció o cambió lo de arriba.
    pub fn mas_quieto(&self, now: Instant) -> bool {
        self.mas_desde
            .is_some_and(|desde| now.saturating_duration_since(desde) >= GUARDA)
    }

    /// La ventana se puso al frente en `now`: lo que se calculó antes no se veía, así que el candado de cada fila y el
    /// de «+N» cuentan desde aquí.
    pub fn a_la_vista(&mut self, now: Instant) {
        for id in &self.orden {
            self.movio.insert(id.clone(), now);
        }
        if self.mas_desde.is_some() {
            self.mas_desde = Some(now);
        }
    }

    /// «–»: deja de verse, y la que espera se suelta a la terminal (`a_soltar`); sigue contando para Kandy.
    pub fn esconder(&mut self, id: &str) {
        self.escondidos.insert(id.to_owned());
    }

    /// «×»: deja de verse y de contar.
    pub fn cerrar(&mut self, id: &str) {
        self.cerrados.insert(id.to_owned());
    }

    /// Si hay algo que la campana vuelva a mostrar: alguno que espera, sigue en la lista, no se cerró con «×» y se
    /// escondió con «–».
    pub fn hay_escondidos(&self) -> bool {
        self.que_esperan().any(|a| self.escondidos.contains(&a.id))
    }

    /// La campana del riel: los que esperan y se escondieron con «–» se vuelven a ver en su lugar de la pila, sin
    /// sonar. Uno con `vence` se soltó a la terminal al esconderse (`a_soltar`) y vuelve como recordatorio, solo con
    /// «Ir ›» y «×»; uno sin `vence` no se soltó y vuelve como estaba, con sus botones y su «–». Solo se esconde lo que
    /// espera (un Terminó y uno soltado llevan «×»), así que son todos los escondidos.
    pub fn mostrar_los_que_esperan(&mut self) {
        self.escondidos.clear();
    }

    /// «+N»: se ven todas, hasta que vuelvan a caber bajo `TOPE`.
    pub fn desplegar(&mut self) {
        self.desplegada = true;
    }

    /// Los permisos y preguntas que esperan, también los escondidos.
    fn que_esperan(&self) -> impl Iterator<Item = &Aviso> + Clone {
        self.avisos
            .iter()
            .filter(|a| a.clase != Clase::Termino && !self.cerrados.contains(&a.id))
    }

    /// Cuántos permisos y preguntas esperan, también los escondidos, y la clase más urgente de ellos.
    pub fn esperan(&self) -> (usize, Option<Clase>) {
        let esperan = self.que_esperan();
        let n = esperan.clone().count();
        (n, esperan.map(|a| a.clase).min_by_key(|&c| urgencia(c)))
    }

    /// El primero que espera en el orden de la pila, también si está escondido.
    pub fn primero_que_espera(&self) -> Option<&Aviso> {
        self.que_esperan()
            .min_by_key(|a| (urgencia(a.clase), a.desde))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    /// `[avisos] esperar` de fábrica.
    const ESPERA: Duration = Duration::from_secs(60);

    fn boton(texto: &str, id: &str, aprueba: bool) -> BotonAviso {
        BotonAviso {
            texto: texto.into(),
            id: id.into(),
            aprueba,
            relleno: false,
        }
    }

    /// Un aviso de `pane` con el id que le pondría `tsuba-agentes`.
    fn aviso(pane: &str, clase: Clase, desde: u64) -> Aviso {
        let nombre = match clase {
            Clase::Permiso => "permiso",
            Clase::Pregunta => "pregunta",
            Clase::Termino => "termino",
        };
        let (botones, soltar, vence) = match clase {
            Clase::Permiso => (
                vec![
                    boton("Sí", &format!("permiso:si:{desde}"), true),
                    boton("Siempre", &format!("permiso:siempre:{desde}"), true),
                    boton("No", &format!("permiso:no:{desde}"), false),
                ],
                None,
                Some(format!("permiso:soltar:{desde}")),
            ),
            Clase::Pregunta => (
                vec![
                    boton("SQLite", &format!("pregunta:0:{desde}"), false),
                    boton("Postgres", &format!("pregunta:1:{desde}"), false),
                ],
                Some(format!("pregunta:soltar:{desde}")),
                Some(format!("pregunta:soltar:{desde}")),
            ),
            Clase::Termino => (Vec::new(), None, None),
        };
        Aviso {
            id: format!("{pane}:{nombre}:{desde}"),
            pane: pane.into(),
            clase,
            titulo: "Editar un archivo".into(),
            detalle: vec!["/Users/ana/Sites/kiosko-api/src/caja.rs".into()],
            cambio: None,
            nota: None,
            agente: "claude".into(),
            desde,
            botones,
            soltar,
            vence,
        }
    }

    fn nadie() -> Mirando {
        Mirando {
            ventana: false,
            panel: None,
        }
    }

    fn mirando(pane: &str) -> Mirando {
        Mirando {
            ventana: true,
            panel: Some(pane.into()),
        }
    }

    fn siempre(_: &Aviso) -> Cabe {
        Cabe::TODO
    }

    /// Los ids de las filas, y «+N» para la doblada.
    fn ids(filas: &[Fila]) -> Vec<String> {
        filas
            .iter()
            .map(|fila| match fila {
                Fila::Aviso { aviso, .. } => aviso.id.clone(),
                Fila::Mas { n, .. } => format!("+{n}"),
            })
            .collect()
    }

    #[test]
    fn the_stack_goes_permission_question_finished_oldest_first() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-1", Clase::Termino, 100),
                aviso("4127-2", Clase::Pregunta, 300),
                aviso("4127-3", Clase::Permiso, 200),
                aviso("4127-4", Clase::Pregunta, 150),
                aviso("4127-5", Clase::Permiso, 50),
            ],
            t0,
        );
        pila.desplegar();
        let filas = pila.filas(&nadie(), siempre, t0);
        assert_eq!(
            ids(&filas),
            [
                "4127-5:permiso:50",
                "4127-3:permiso:200",
                "4127-4:pregunta:150",
                "4127-2:pregunta:300",
                "4127-1:termino:100",
            ]
        );
    }

    #[test]
    fn the_pane_you_are_looking_at_has_no_aviso() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-5", Clase::Pregunta, 200),
            ],
            t0,
        );
        assert_eq!(
            ids(&pila.filas(&mirando("4127-3"), siempre, t0)),
            ["4127-5:pregunta:200"]
        );
        // Con Ajustes al frente u otra app, la ventana no tiene el foco: Javier no está viendo el panel.
        let fuera = Mirando {
            ventana: false,
            panel: Some("4127-3".into()),
        };
        assert_eq!(
            ids(&pila.filas(&fuera, siempre, t0)),
            ["4127-3:permiso:100", "4127-5:pregunta:200"]
        );
        // Un Terminó que se vio no vuelve; un permiso sí.
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-7", Clase::Termino, 300),
            ],
            t0,
        );
        assert_eq!(
            ids(&pila.filas(&mirando("4127-7"), siempre, t0)),
            ["4127-3:permiso:100"]
        );
        assert_eq!(
            ids(&pila.filas(&nadie(), siempre, t0)),
            ["4127-3:permiso:100"]
        );
    }

    #[test]
    fn finished_goes_away_after_eight_seconds() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(vec![aviso("4127-7", Clase::Termino, 100)], t0);
        let filas = pila.filas(&nadie(), siempre, t0 + 7900 * MS);
        let [Fila::Aviso { queda, .. }] = filas.as_slice() else {
            panic!("{filas:?}");
        };
        let queda = queda.expect("un Terminó dice cuánto le queda");
        assert!((queda - 0.01).abs() < 0.005, "{queda}");
        assert!(pila.filas(&nadie(), siempre, t0 + 8000 * MS).is_empty());
    }

    #[test]
    fn more_than_three_fold_into_more() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-1", Clase::Permiso, 100),
                aviso("4127-2", Clase::Permiso, 200),
                aviso("4127-3", Clase::Pregunta, 300),
                aviso("4127-4", Clase::Termino, 400),
                aviso("4127-5", Clase::Pregunta, 500),
            ],
            t0,
        );
        let filas = pila.filas(&nadie(), siempre, t0);
        assert_eq!(filas.len(), 4);
        assert_eq!(
            filas[3],
            Fila::Mas {
                n: 2,
                clase: Clase::Pregunta
            }
        );
        pila.desplegar();
        let filas = pila.filas(&nadie(), siempre, t0);
        assert_eq!(filas.len(), 5);
        assert!(filas.iter().all(|fila| matches!(fila, Fila::Aviso { .. })));
    }

    #[test]
    fn the_guard_starts_again_when_the_window_shows() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        let avisos: Vec<Aviso> = (1..=4)
            .map(|i| aviso(&format!("4127-{i}"), Clase::Permiso, i * 100))
            .collect();
        pila.poner(avisos.clone(), t0);
        pila.filas(&nadie(), siempre, t0);
        // La ventana se ve 300 ms después de las filas.
        let vista = t0 + 300 * MS;
        pila.a_la_vista(vista);
        for aviso in &avisos[..TOPE] {
            assert!(!pila.quieto(&aviso.id, vista + 399 * MS), "{}", aviso.id);
            assert!(pila.quieto(&aviso.id, vista + GUARDA), "{}", aviso.id);
        }
        assert!(!pila.mas_quieto(vista + 399 * MS));
        assert!(pila.mas_quieto(vista + GUARDA));
        // Sin «+N» no hay candado de «+N» que reiniciar.
        let mut corta = Pila::default();
        corta.poner(avisos[..1].to_vec(), t0);
        corta.filas(&nadie(), siempre, t0);
        corta.a_la_vista(vista);
        assert!(!corta.mas_quieto(vista + GUARDA));
    }

    #[test]
    fn a_click_right_after_the_stack_moves_is_ignored() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        let primero = aviso("4127-3", Clase::Permiso, 100);
        let segundo = aviso("4127-5", Clase::Permiso, 200);
        pila.poner(vec![primero, segundo.clone()], t0);
        pila.filas(&nadie(), siempre, t0);
        // Ya pasó la guarda de cuando aparecieron.
        let t1 = t0 + Duration::from_secs(5);
        assert_eq!(
            pila.clic(&segundo.id, "permiso:si:200", t1),
            Some("permiso:si:200".into())
        );
        // El de arriba se va y el segundo sube.
        pila.poner(vec![segundo.clone()], t1);
        pila.filas(&nadie(), siempre, t1);
        assert_eq!(
            pila.clic(&segundo.id, "permiso:si:200", t1 + 399 * MS),
            None
        );
        assert_eq!(
            pila.clic(&segundo.id, "permiso:si:200", t1 + 400 * MS),
            Some("permiso:si:200".into())
        );
    }

    #[test]
    fn a_row_whose_neighbour_above_changes_is_guarded_again() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        let segundo = aviso("4127-5", Clase::Permiso, 200);
        pila.poner(
            vec![aviso("4127-3", Clase::Permiso, 100), segundo.clone()],
            t0,
        );
        pila.filas(&nadie(), siempre, t0);
        // Otro toma el lugar del de arriba en la misma lista: el segundo sigue en el índice 1, pero las filas tienen
        // alto distinto y bajo el cursor ya no está lo mismo.
        let t1 = t0 + Duration::from_secs(5);
        pila.poner(
            vec![aviso("4127-4", Clase::Permiso, 150), segundo.clone()],
            t1,
        );
        let filas = pila.filas(&nadie(), siempre, t1);
        assert_eq!(ids(&filas), ["4127-4:permiso:150", "4127-5:permiso:200"]);
        assert_eq!(
            pila.clic(&segundo.id, "permiso:si:200", t1 + 399 * MS),
            None
        );
        assert_eq!(
            pila.clic(&segundo.id, "permiso:si:200", t1 + 400 * MS),
            Some("permiso:si:200".into())
        );
    }

    #[test]
    fn a_row_unfolded_from_more_is_guarded() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            (1..=5)
                .map(|n| aviso(&format!("4127-{n}"), Clase::Permiso, n * 100))
                .collect(),
            t0,
        );
        pila.filas(&nadie(), siempre, t0);
        let t1 = t0 + Duration::from_secs(5);
        // Doblado en «+2», su clic no cuenta.
        assert_eq!(pila.clic("4127-5:permiso:500", "permiso:si:500", t1), None);
        pila.desplegar();
        pila.filas(&nadie(), siempre, t1);
        assert_eq!(
            pila.clic("4127-5:permiso:500", "permiso:si:500", t1 + 399 * MS),
            None
        );
        assert_eq!(
            pila.clic("4127-5:permiso:500", "permiso:si:500", t1 + 400 * MS),
            Some("permiso:si:500".into())
        );
    }

    #[test]
    fn hiding_lets_it_go_at_once() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-5", Clase::Pregunta, 200),
            ],
            t0,
        );
        pila.filas(&nadie(), siempre, t0);
        pila.esconder("4127-3:permiso:100");
        pila.esconder("4127-5:pregunta:200");
        // Escondida con «–» ya no espera en el aviso: vuelve a la terminal, y sigue contando para Kandy.
        assert_eq!(
            pila.a_soltar(&nadie(), true, ESPERA, t0),
            ["permiso:soltar:100", "pregunta:soltar:200"]
        );
        assert!(pila.a_soltar(&nadie(), true, ESPERA, t0).is_empty());
        assert_eq!(pila.esperan(), (2, Some(Clase::Permiso)));
    }

    #[test]
    fn what_is_not_answered_lets_go_after_the_wait() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-5", Clase::Pregunta, 200),
                aviso("4127-7", Clase::Termino, 300),
            ],
            t0,
        );
        pila.filas(&nadie(), siempre, t0);
        // Cuenta desde que llegó: uno que llega después, vence después.
        let t1 = t0 + Duration::from_secs(20);
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-5", Clase::Pregunta, 200),
                aviso("4127-6", Clase::Pregunta, 400),
            ],
            t1,
        );
        assert!(
            pila.a_soltar(&nadie(), true, ESPERA, t0 + ESPERA - MS)
                .is_empty()
        );
        assert_eq!(
            pila.a_soltar(&nadie(), true, ESPERA, t0 + ESPERA),
            ["permiso:soltar:100", "pregunta:soltar:200"]
        );
        assert!(
            pila.a_soltar(&nadie(), true, ESPERA, t1 + ESPERA - MS)
                .is_empty()
        );
        assert_eq!(
            pila.a_soltar(&nadie(), true, ESPERA, t1 + ESPERA),
            ["pregunta:soltar:400"]
        );
        // Cada uno, una vez.
        assert!(
            pila.a_soltar(&nadie(), true, ESPERA, t1 + 2 * ESPERA)
                .is_empty()
        );
        // Otra espera, de `[avisos] esperar`.
        let mut corta = Pila::default();
        corta.poner(vec![aviso("4127-5", Clase::Pregunta, 200)], t0);
        let diez = Duration::from_secs(10);
        assert!(
            corta
                .a_soltar(&nadie(), true, diez, t0 + diez - MS)
                .is_empty()
        );
        assert_eq!(
            corta.a_soltar(&nadie(), true, diez, t0 + diez),
            ["pregunta:soltar:200"]
        );
    }

    #[test]
    fn a_permission_waits_in_its_card_while_you_look_or_without_avisos() {
        // Un permiso también se contesta en la tarjeta del panel del agente: no se suelta porque Javier vea su panel o
        // porque los avisos no se puedan mostrar, solo al vencer o con «–».
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 100)], t0);
        assert!(
            pila.a_soltar(&mirando("4127-3"), false, ESPERA, t0)
                .is_empty()
        );
        assert_eq!(
            pila.a_soltar(&mirando("4127-3"), false, ESPERA, t0 + ESPERA),
            ["permiso:soltar:100"]
        );
    }

    #[test]
    fn a_let_go_aviso_stays_without_options_and_only_go() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        let pregunta = aviso("4127-5", Clase::Pregunta, 200);
        let permiso = aviso("4127-3", Clase::Permiso, 100);
        pila.poner(vec![permiso.clone(), pregunta.clone()], t0);
        pila.filas(&nadie(), siempre, t0);
        assert_eq!(pila.recien_vistos().len(), 2);
        let t1 = t0 + ESPERA;
        assert_eq!(pila.a_soltar(&nadie(), true, ESPERA, t1).len(), 2);
        // Se queda, sin opciones: solo «Ir ›», que la vista pone en todo lo que espera.
        let filas = pila.filas(&nadie(), siempre, t1);
        assert_eq!(ids(&filas), [permiso.id.as_str(), pregunta.id.as_str()]);
        for fila in &filas {
            let Fila::Aviso { botones, .. } = fila else {
                panic!("{fila:?}");
            };
            assert_eq!(botones, &Vec::new());
        }
        // Un clic que ya venía no contesta, ni vuelve a soltar.
        for (id, boton) in [
            (&permiso.id, "permiso:si:100"),
            (&permiso.id, "permiso:soltar:100"),
            (&pregunta.id, "pregunta:0:200"),
            (&pregunta.id, "pregunta:soltar:200"),
        ] {
            assert_eq!(pila.clic(id, boton, t1 + GUARDA), None, "{boton}");
        }
        // El plugin lo manda ya sin botones: sigue siendo el mismo aviso, no vuelve a sonar y sigue esperando.
        let suelto = |a: &Aviso| Aviso {
            botones: Vec::new(),
            soltar: None,
            vence: None,
            ..a.clone()
        };
        pila.poner(vec![suelto(&permiso), suelto(&pregunta)], t1);
        let filas = pila.filas(&nadie(), siempre, t1);
        assert_eq!(ids(&filas), [permiso.id.as_str(), pregunta.id.as_str()]);
        assert!(pila.recien_vistos().is_empty());
        assert_eq!(pila.esperan(), (2, Some(Clase::Permiso)));
        // Hasta que se contesta en la terminal y el plugin ya no lo manda; o se cierra con «×».
        pila.poner(vec![suelto(&pregunta)], t1);
        pila.cerrar(&pregunta.id);
        assert!(pila.filas(&nadie(), siempre, t1).is_empty());
        assert_eq!(pila.esperan(), (0, None));
    }

    #[test]
    fn a_detail_that_does_not_fit_drops_the_buttons_that_approve() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 100)], t0);
        let no_cabe = |_: &Aviso| Cabe {
            detalle: false,
            botones: true,
            lista: false,
        };
        let filas = pila.filas(&nadie(), no_cabe, t0);
        let [Fila::Aviso { botones, .. }] = filas.as_slice() else {
            panic!("{filas:?}");
        };
        let textos: Vec<&str> = botones.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(textos, ["No"]);
        // Y uno que no se vio no cuenta aunque llegue su clic.
        assert_eq!(
            pila.clic("4127-3:permiso:100", "permiso:si:100", t0 + GUARDA),
            None
        );
    }

    #[test]
    fn hidden_still_counts_for_kandy() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-7", Clase::Termino, 200),
            ],
            t0,
        );
        pila.esconder("4127-3:permiso:100");
        assert_eq!(
            ids(&pila.filas(&nadie(), siempre, t0)),
            ["4127-7:termino:200"]
        );
        assert_eq!(pila.esperan(), (1, Some(Clase::Permiso)));
        // Cerrado con «×», ya no.
        pila.cerrar("4127-3:permiso:100");
        assert_eq!(pila.esperan(), (0, None));
    }

    #[test]
    fn the_bell_shows_again_what_waits() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        let permiso = aviso("4127-3", Clase::Permiso, 100);
        let pregunta = aviso("4127-5", Clase::Pregunta, 200);
        let otra = aviso("4127-6", Clase::Pregunta, 300);
        let termino = aviso("4127-7", Clase::Termino, 400);
        pila.poner(
            vec![
                permiso.clone(),
                pregunta.clone(),
                otra.clone(),
                termino.clone(),
            ],
            t0,
        );
        pila.filas(&nadie(), siempre, t0);
        assert_eq!(pila.recien_vistos().len(), 4);
        // Esperan y se ven: la campana no tiene nada que volver a mostrar.
        assert!(!pila.hay_escondidos());
        // El permiso y la pregunta se esconden con «–» y se sueltan a la terminal; la otra se cierra con «×».
        pila.esconder(&permiso.id);
        pila.esconder(&pregunta.id);
        pila.cerrar(&otra.id);
        assert!(pila.hay_escondidos());
        assert_eq!(pila.a_soltar(&nadie(), true, ESPERA, t0).len(), 2);
        assert_eq!(
            ids(&pila.filas(&nadie(), siempre, t0)),
            [termino.id.as_str()]
        );
        // La campana los vuelve a mostrar, en su lugar de la pila; el cerrado no vuelve.
        let t1 = t0 + Duration::from_secs(5);
        pila.mostrar_los_que_esperan();
        assert!(!pila.hay_escondidos());
        let filas = pila.filas(&nadie(), siempre, t1);
        assert_eq!(
            ids(&filas),
            [
                permiso.id.as_str(),
                pregunta.id.as_str(),
                termino.id.as_str()
            ]
        );
        // Ya soltados: vuelven como recordatorio, sin opciones, y no suenan otra vez.
        for fila in &filas[..2] {
            let Fila::Aviso { botones, .. } = fila else {
                panic!("{fila:?}");
            };
            assert_eq!(botones, &Vec::new());
        }
        assert!(pila.soltado(&permiso.id) && pila.soltado(&pregunta.id));
        assert!(pila.recien_vistos().is_empty());
        assert_eq!(pila.esperan(), (2, Some(Clase::Permiso)));
        // Recién vueltos, el candado de los clics cuenta desde aquí.
        assert!(!pila.quieto(&permiso.id, t1 + GUARDA - MS));
        assert!(pila.quieto(&permiso.id, t1 + GUARDA));
        // Uno escondido que luego se cierra con «×», o que el plugin ya no manda, no cuenta.
        pila.esconder(&permiso.id);
        pila.cerrar(&permiso.id);
        assert!(!pila.hay_escondidos());
        pila.esconder(&pregunta.id);
        pila.poner(vec![termino.clone()], t1);
        assert!(!pila.hay_escondidos());
    }

    #[test]
    fn a_hidden_aviso_without_vence_comes_back_as_it_was() {
        // Una pregunta sin `vence` no se suelta al esconderla: la campana la devuelve con sus botones.
        let t0 = Instant::now();
        let mut pila = Pila::default();
        let pregunta = Aviso {
            vence: None,
            ..aviso("4127-5", Clase::Pregunta, 200)
        };
        pila.poner(vec![pregunta.clone()], t0);
        pila.filas(&nadie(), siempre, t0);
        pila.esconder(&pregunta.id);
        assert!(pila.a_soltar(&nadie(), true, ESPERA, t0).is_empty());
        pila.mostrar_los_que_esperan();
        let filas = pila.filas(&nadie(), siempre, t0);
        let [Fila::Aviso { botones, .. }] = filas.as_slice() else {
            panic!("{filas:?}");
        };
        assert_eq!(botones.len(), 2);
        assert!(!pila.soltado(&pregunta.id));
    }

    #[test]
    fn the_first_that_waits_follows_the_stack_hidden_too() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        assert!(pila.primero_que_espera().is_none());
        pila.poner(
            vec![
                aviso("4127-7", Clase::Termino, 50),
                aviso("4127-5", Clase::Pregunta, 100),
                aviso("4127-3", Clase::Permiso, 300),
                aviso("4127-4", Clase::Permiso, 200),
            ],
            t0,
        );
        let primero = |pila: &Pila| pila.primero_que_espera().map(|a| a.id.clone());
        assert_eq!(primero(&pila).as_deref(), Some("4127-4:permiso:200"));
        pila.esconder("4127-4:permiso:200");
        assert_eq!(primero(&pila).as_deref(), Some("4127-4:permiso:200"));
        pila.cerrar("4127-4:permiso:200");
        pila.cerrar("4127-3:permiso:300");
        assert_eq!(primero(&pila).as_deref(), Some("4127-5:pregunta:100"));
        pila.cerrar("4127-5:pregunta:100");
        assert!(primero(&pila).is_none());
    }

    #[test]
    fn without_avisos_every_question_goes_back_to_the_terminal() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-5", Clase::Pregunta, 200),
                aviso("4127-6", Clase::Pregunta, 300),
            ],
            t0,
        );
        assert_eq!(
            pila.a_soltar(&nadie(), false, ESPERA, t0),
            ["pregunta:soltar:200", "pregunta:soltar:300"]
        );
        assert!(pila.a_soltar(&nadie(), false, ESPERA, t0).is_empty());
    }

    #[test]
    fn looking_at_the_pane_lets_its_question_go() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-5", Clase::Pregunta, 200),
                aviso("4127-6", Clase::Pregunta, 300),
            ],
            t0,
        );
        assert!(pila.a_soltar(&nadie(), true, ESPERA, t0).is_empty());
        assert_eq!(
            pila.a_soltar(&mirando("4127-5"), true, ESPERA, t0),
            ["pregunta:soltar:200"]
        );
        assert!(
            pila.a_soltar(&mirando("4127-5"), true, ESPERA, t0)
                .is_empty()
        );
    }

    #[test]
    fn a_new_aviso_rings_once_when_it_first_shows() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 100)], t0);
        assert!(pila.recien_vistos().is_empty());
        pila.filas(&nadie(), siempre, t0);
        assert_eq!(
            pila.recien_vistos(),
            [("4127-3:permiso:100".to_owned(), Clase::Permiso)]
        );
        assert!(pila.recien_vistos().is_empty());
        // Sigue en las filas, y aunque llegue otro, no vuelve a sonar.
        let t1 = t0 + Duration::from_secs(5);
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-7", Clase::Termino, 200),
            ],
            t1,
        );
        pila.filas(&nadie(), siempre, t1);
        assert_eq!(
            pila.recien_vistos(),
            [("4127-7:termino:200".to_owned(), Clase::Termino)]
        );
    }

    #[test]
    fn an_aviso_hidden_because_you_look_at_its_pane_does_not_ring() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 100),
                aviso("4127-7", Clase::Termino, 200),
            ],
            t0,
        );
        pila.filas(&mirando("4127-3"), siempre, t0);
        assert_eq!(
            pila.recien_vistos(),
            [("4127-7:termino:200".to_owned(), Clase::Termino)]
        );
        // Un Terminó que se vio no sale nunca: no suena.
        pila.poner(vec![aviso("4127-8", Clase::Termino, 300)], t0);
        pila.filas(&mirando("4127-8"), siempre, t0);
        pila.filas(&nadie(), siempre, t0);
        assert!(pila.recien_vistos().is_empty());
        // Un permiso que no salió porque Javier miraba su panel suena cuando sale por primera vez.
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 100)], t0);
        pila.filas(&mirando("4127-3"), siempre, t0);
        assert!(pila.recien_vistos().is_empty());
        pila.filas(&nadie(), siempre, t0);
        assert_eq!(
            pila.recien_vistos(),
            [("4127-3:permiso:100".to_owned(), Clase::Permiso)]
        );
    }

    #[test]
    fn folded_into_more_still_rings_but_unfolding_does_not() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(
            (1..=4)
                .map(|n| aviso(&format!("4127-{n}"), Clase::Permiso, n * 100))
                .collect(),
            t0,
        );
        pila.filas(&nadie(), siempre, t0);
        assert_eq!(pila.recien_vistos().len(), 4);
        pila.desplegar();
        pila.filas(&nadie(), siempre, t0);
        assert!(pila.recien_vistos().is_empty());
    }

    #[test]
    fn a_replacement_from_the_same_pane_and_class_within_three_seconds_does_not_ring() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        // El permiso sin botones y, enseguida, su tarjeta con otro id.
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 100)], t0);
        pila.filas(&nadie(), siempre, t0);
        assert_eq!(pila.recien_vistos().len(), 1);
        let t1 = t0 + 2900 * MS;
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 101)], t1);
        pila.filas(&nadie(), siempre, t1);
        assert!(pila.recien_vistos().is_empty());
        // Otro reemplazo cuenta desde el último que salió, no desde el primero.
        let t2 = t1 + 2900 * MS;
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 102)], t2);
        pila.filas(&nadie(), siempre, t2);
        assert!(pila.recien_vistos().is_empty());
        // De otra clase en el mismo panel, o de otro panel, sí suena.
        pila.poner(
            vec![
                aviso("4127-3", Clase::Permiso, 102),
                aviso("4127-3", Clase::Pregunta, 103),
                aviso("4127-5", Clase::Permiso, 104),
            ],
            t2,
        );
        pila.filas(&nadie(), siempre, t2);
        assert_eq!(
            pila.recien_vistos(),
            [
                ("4127-5:permiso:104".to_owned(), Clase::Permiso),
                ("4127-3:pregunta:103".to_owned(), Clase::Pregunta),
            ]
        );
        // Pasados 3 s, el del mismo panel y clase vuelve a sonar.
        let t3 = t2 + 3000 * MS;
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 105)], t3);
        pila.filas(&nadie(), siempre, t3);
        assert_eq!(
            pila.recien_vistos(),
            [("4127-3:permiso:105".to_owned(), Clase::Permiso)]
        );
    }
}
