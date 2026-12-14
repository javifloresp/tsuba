//! La pila de avisos flotantes: qué se ve, en qué orden y cuándo cuenta un clic. Esto es puro: aquí solo la lista del
//! plugin (`FromPlugin::Avisos`) y lo que Javier hizo con ella. La ventana que la muestra está en `ventana.rs` (y lo de
//! AppKit, en `nativa.rs`); el dibujo y el sonido son de otras partes.

#[cfg(target_os = "macos")]
mod nativa;
pub(crate) mod ventana;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tsuba_plugin::{Aviso, BotonAviso, ButtonId, Clase, PaneRef};

/// Un clic no cuenta hasta `GUARDA` después de que el aviso apareció o se movió: así no se aprueba el que subió justo
/// bajo el cursor.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "el candado de los clics: lo usa el dibujo del aviso"
    )
)]
pub const GUARDA: Duration = Duration::from_millis(400);
/// Cuánto se ve un Terminó desde que apareció.
pub const VIVE_TERMINO: Duration = Duration::from_secs(8);
/// Las filas que se ven antes de doblar las demás en «+N».
pub const TOPE: usize = 3;

/// Qué ve Javier ahora.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mirando {
    /// La ventana principal tiene el foco (`App::window_focused`).
    pub ventana: bool,
    /// El panel con el foco.
    pub panel: Option<PaneRef>,
}

/// Una fila de la pila, con lo suyo: la app guarda las últimas para dibujarlas y medir la ventana.
#[derive(Clone, Debug, PartialEq)]
pub enum Fila {
    Aviso {
        aviso: Box<Aviso>,
        botones: Vec<BotonAviso>,
        /// En un Terminó, cuánto le queda: de 1 a 0.
        queda: Option<f32>,
    },
    /// Las que no caben bajo `TOPE`: cuántas y la clase más urgente de ellas.
    Mas { n: usize, clase: Clase },
}

/// Por qué se suelta una pregunta a la terminal. Cada una se manda una vez por aviso, no en cada vuelta.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Razon {
    /// Javier ve su panel.
    Mirando,
    /// Los avisos no se pueden mostrar.
    Apagados,
}

/// La lista del plugin y lo que Javier hizo con ella. Lo de un aviso se olvida cuando deja de venir en la lista.
#[derive(Debug, Default)]
pub struct Pila {
    avisos: Vec<Aviso>,
    /// Los escondidos con «–»: no se ven, pero siguen esperando.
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
    /// Los `soltar` ya mandados, por aviso y razón.
    soltados: HashSet<(String, Razon)>,
    /// «+N» se pulsó: se ven todas.
    desplegada: bool,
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
        self.soltados.retain(|(id, _)| ids.contains(id.as_str()));
        for aviso in &avisos {
            self.aparecio.entry(aviso.id.clone()).or_insert(now);
        }
        self.avisos = avisos;
    }

    /// Lo que se ve ahora, en orden. Un Terminó cuyo panel Javier está viendo queda visto y ya no vuelve.
    pub fn filas(
        &mut self,
        mirando: &Mirando,
        cabe: impl Fn(&Aviso) -> bool,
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
        self.orden = orden;

        let mut salen = Vec::with_capacity(filas.len() + 1);
        for aviso in filas {
            let todo = cabe(aviso);
            if todo {
                self.sin_aprueba.remove(&aviso.id);
            } else {
                self.sin_aprueba.insert(aviso.id.clone());
            }
            let queda = (aviso.clase == Clase::Termino)
                .then(|| 1.0 - self.vivido(aviso, now).as_secs_f32() / VIVE_TERMINO.as_secs_f32());
            salen.push(Fila::Aviso {
                aviso: Box::new((*aviso).clone()),
                botones: aviso
                    .botones
                    .iter()
                    .filter(|b| todo || !b.aprueba)
                    .cloned()
                    .collect(),
                queda,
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

    /// Cuánto lleva en la lista.
    fn vivido(&self, aviso: &Aviso, now: Instant) -> Duration {
        self.aparecio
            .get(&aviso.id)
            .map_or(Duration::ZERO, |&desde| {
                now.saturating_duration_since(desde)
            })
    }

    /// Los `soltar` que hay que mandar: preguntas cuyo panel Javier ve, o todas si los avisos no se pueden mostrar
    /// (`activos` falso). Cada uno, una vez por razón.
    pub fn a_soltar(&mut self, mirando: &Mirando, activos: bool) -> Vec<ButtonId> {
        let mut salen = Vec::new();
        for aviso in &self.avisos {
            let Some(soltar) = &aviso.soltar else {
                continue;
            };
            let razones = [
                (!activos).then_some(Razon::Apagados),
                mirando.ve(&aviso.pane).then_some(Razon::Mirando),
            ];
            let mut nueva = false;
            for razon in razones.into_iter().flatten() {
                nueva |= self.soltados.insert((aviso.id.clone(), razon));
            }
            if nueva {
                salen.push(soltar.clone());
            }
        }
        salen
    }

    /// `Some(button)` si el clic cuenta: el aviso está en las filas, el botón es suyo y se vio, y ya pasó `GUARDA`
    /// desde que apareció y desde que se movió.
    #[cfg_attr(not(test), expect(dead_code, reason = "lo usan los botones del aviso"))]
    pub fn clic(&self, id: &str, button: &str, now: Instant) -> Option<ButtonId> {
        if !self.orden.iter().any(|o| o == id) {
            return None;
        }
        let aviso = self.avisos.iter().find(|a| a.id == id)?;
        let suyo = aviso
            .botones
            .iter()
            .any(|b| b.id == button && !(b.aprueba && self.sin_aprueba.contains(id)))
            || aviso.soltar.as_deref() == Some(button);
        if !suyo {
            return None;
        }
        let desde = [self.aparecio.get(id), self.movio.get(id)]
            .into_iter()
            .flatten()
            .max()?;
        (now.saturating_duration_since(*desde) >= GUARDA).then(|| button.to_owned())
    }

    /// «–»: deja de verse, pero sigue esperando (y contando para Kandy).
    #[cfg_attr(not(test), expect(dead_code, reason = "lo usa «–» del aviso"))]
    pub fn esconder(&mut self, id: &str) {
        self.escondidos.insert(id.to_owned());
    }

    /// «×»: deja de verse y de contar.
    #[cfg_attr(not(test), expect(dead_code, reason = "lo usa «×» del aviso"))]
    pub fn cerrar(&mut self, id: &str) {
        self.cerrados.insert(id.to_owned());
    }

    /// «+N»: se ven todas, hasta que vuelvan a caber bajo `TOPE`.
    #[cfg_attr(not(test), expect(dead_code, reason = "lo usa «+N» del aviso"))]
    pub fn desplegar(&mut self) {
        self.desplegada = true;
    }

    /// Cuántos permisos y preguntas esperan, también los escondidos, y la clase más urgente de ellos.
    #[cfg_attr(not(test), expect(dead_code, reason = "lo usa el anuncio a Kandy"))]
    pub fn esperan(&self) -> (usize, Option<Clase>) {
        let esperan = self
            .avisos
            .iter()
            .filter(|a| a.clase != Clase::Termino && !self.cerrados.contains(&a.id));
        let n = esperan.clone().count();
        (n, esperan.map(|a| a.clase).min_by_key(|&c| urgencia(c)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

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
        let (botones, soltar) = match clase {
            Clase::Permiso => (
                vec![
                    boton("Sí", &format!("permiso:si:{desde}"), true),
                    boton("Siempre", &format!("permiso:siempre:{desde}"), true),
                    boton("No", &format!("permiso:no:{desde}"), false),
                ],
                None,
            ),
            Clase::Pregunta => (
                vec![
                    boton("SQLite", &format!("pregunta:0:{desde}"), false),
                    boton("Postgres", &format!("pregunta:1:{desde}"), false),
                ],
                Some(format!("pregunta:soltar:{desde}")),
            ),
            Clase::Termino => (Vec::new(), None),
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

    fn siempre(_: &Aviso) -> bool {
        true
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
    fn a_hidden_question_is_not_let_go_while_avisos_are_shown() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(vec![aviso("4127-5", Clase::Pregunta, 200)], t0);
        pila.esconder("4127-5:pregunta:200");
        // Escondida con «–» sigue esperando en el aviso, no en la terminal.
        assert!(pila.a_soltar(&nadie(), true).is_empty());
        assert_eq!(pila.esperan(), (1, Some(Clase::Pregunta)));
    }

    #[test]
    fn a_detail_that_does_not_fit_drops_the_buttons_that_approve() {
        let t0 = Instant::now();
        let mut pila = Pila::default();
        pila.poner(vec![aviso("4127-3", Clase::Permiso, 100)], t0);
        let filas = pila.filas(&nadie(), |_| false, t0);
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
            pila.a_soltar(&nadie(), false),
            ["pregunta:soltar:200", "pregunta:soltar:300"]
        );
        assert!(pila.a_soltar(&nadie(), false).is_empty());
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
        assert!(pila.a_soltar(&nadie(), true).is_empty());
        assert_eq!(
            pila.a_soltar(&mirando("4127-5"), true),
            ["pregunta:soltar:200"]
        );
        assert!(pila.a_soltar(&mirando("4127-5"), true).is_empty());
    }
}
