//! Los avisos flotantes (docs/plugins.md, `avisos`): uno a lo más por panel con agente, de lo que el plugin ya sabe.
//! Puro: lee los paneles, las tarjetas de los permisos y las preguntas que esperan, y da la lista entera. La app decide
//! cuáles se ven y cuándo; sus clics vuelven al bucle del plugin (main.rs).

use std::path::Path;
use std::time::UNIX_EPOCH;

use tsuba_plugin::{Aviso, BlockedKind, BotonAviso, Clase, PaneRef, RunState};

use crate::estado::{Agent, Panes, Vista};
use crate::idioma::t;
use crate::permisos::{Ask, Asks};
use crate::preguntas::{self, Pregunta, Preguntas};

/// Los avisos de todos los paneles, ordenados por panel.
pub fn lista(panes: &Panes, asks: &Asks, preguntas: &Preguntas, lang: &str) -> Vec<Aviso> {
    panes
        .refs()
        .filter_map(|pane| aviso(pane, panes.vista(pane)?, asks, preguntas, lang))
        .collect()
}

/// El aviso de un panel con agente y estado: el primero que aplica de su tarjeta de permiso, su pregunta del hook y su
/// estado. El `title` del OSC 7501 solo cuenta en lo que viene del estado.
fn aviso(
    pane: &PaneRef,
    v: Vista<'_>,
    asks: &Asks,
    preguntas: &Preguntas,
    lang: &str,
) -> Option<Aviso> {
    let (run, kind, since) = v.estado;
    let desde = since.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let titulo = |clave| {
        if v.title.is_empty() {
            t(lang, clave).to_owned()
        } else {
            v.title.to_owned()
        }
    };
    let mut a = Aviso {
        id: String::new(),
        pane: pane.clone(),
        clase: Clase::Termino,
        titulo: String::new(),
        detalle: Vec::new(),
        cambio: None,
        nota: None,
        agente: v.agent.name().into(),
        desde,
        botones: Vec::new(),
        soltar: None,
        vence: None,
    };
    // Lo que viene de un hook lleva el número de su pregunta: otra en el mismo segundo es otro aviso.
    let mut n = None;
    if let Some(ask) = asks.tarjeta(pane) {
        permiso(&mut a, ask, lang, asks.suelta(pane));
        n = Some(ask.id);
    } else if let Some((p, _)) = preguntas.de(pane) {
        pregunta(&mut a, p, lang, preguntas.suelta(pane));
        n = Some(p.id);
    } else {
        (a.clase, a.titulo) = match (run, kind) {
            // Ya se contestó desde Tsuba y Claude todavía no lo dice: no es otro permiso.
            (RunState::Blocked, BlockedKind::Permission) if asks.contestada(pane) => return None,
            (RunState::Blocked, BlockedKind::Permission) => {
                (Clase::Permiso, titulo("pide-permiso"))
            }
            (RunState::Blocked, BlockedKind::Auth) => {
                (Clase::Pregunta, t(lang, "espera-sesion").to_owned())
            }
            (RunState::Blocked, BlockedKind::Question | BlockedKind::None) => {
                (Clase::Pregunta, titulo("espera-respuesta"))
            }
            (RunState::Done, _) => {
                let nombre = match v.agent {
                    Agent::Claude => "Claude",
                    Agent::Codex => "Codex",
                };
                let titulo = if v.title.is_empty() { nombre } else { v.title };
                (Clase::Termino, titulo.to_owned())
            }
            (RunState::Error, _) => (Clase::Termino, t(lang, "se-detuvo-error").to_owned()),
            (RunState::Working | RunState::Idle, _) => return None,
        };
        if a.clase == Clase::Termino {
            a.nota = v.said.map(str::to_owned);
        }
    }
    a.id = format!("{pane}:{}:{desde}", nombre(a.clase));
    if let Some(n) = n {
        a.id = format!("{}:{n}", a.id);
    }
    Some(a)
}

/// Una tarjeta de permiso que no se ha contestado: lo que pide, lo que «Sí» aprueba, sus botones y el que la suelta a
/// la terminal al vencer. `suelta`, ya se soltó: sin botones, solo lo recuerda.
fn permiso(a: &mut Aviso, ask: &Ask, lang: &str, suelta: bool) {
    let primera = ask.lines.first().map_or("", |l| l.trim());
    a.clase = Clase::Permiso;
    a.titulo = match ask.tool.as_str() {
        "Bash" if !ask.descripcion.is_empty() => ask.descripcion.clone(),
        "Bash" => primera.to_owned(),
        _ => Path::new(primera)
            .file_name()
            .map_or_else(|| primera.to_owned(), |n| n.to_string_lossy().into_owned()),
    };
    a.detalle.clone_from(&ask.lines);
    a.cambio = ask.cambio;
    if suelta {
        return;
    }
    let id = ask.id;
    a.botones
        .push(boton(t(lang, "si"), format!("permiso:si:{id}"), true, true));
    if ask.always.is_some() {
        let siempre = format!("permiso:siempre:{id}");
        a.botones
            .push(boton(t(lang, "siempre-boton"), siempre, true, false));
    }
    a.botones.push(boton(
        t(lang, "no"),
        format!("permiso:no:{id}"),
        false,
        false,
    ));
    a.vence = Some(format!("permiso:soltar:{id}"));
}

/// Una pregunta que espera en el hook: sus opciones, o aprobar el plan; y el botón que la suelta a la terminal.
/// `suelta`, ya se soltó: sin botones, solo la recuerda.
fn pregunta(a: &mut Aviso, p: &Pregunta, lang: &str, suelta: bool) {
    let id = p.id;
    a.clase = Clase::Pregunta;
    a.titulo.clone_from(&p.texto);
    if p.tool == preguntas::PLAN && a.titulo.is_empty() {
        a.titulo = t(lang, "aprobar-plan").into();
    }
    if suelta {
        return;
    }
    if p.tool == preguntas::PLAN {
        a.botones = vec![
            boton(
                t(lang, "aprobar"),
                format!("pregunta:aprobar:{id}"),
                false,
                true,
            ),
            boton(
                t(lang, "seguir-planeando"),
                format!("pregunta:seguir:{id}"),
                false,
                false,
            ),
        ];
    } else {
        a.botones = p
            .opciones
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let relleno = p.recomendada == Some(i);
                boton(
                    sin_recomendada(o),
                    format!("pregunta:{i}:{id}"),
                    false,
                    relleno,
                )
            })
            .collect();
    }
    a.soltar = Some(format!("pregunta:soltar:{id}"));
    a.vence.clone_from(&a.soltar);
}

/// La opción sin el «(Recommended)» con que Claude marca la recomendada: ese ya lo dice el relleno.
fn sin_recomendada(opcion: &str) -> &str {
    let o = opcion.trim_end();
    for r in preguntas::RECOMENDADA {
        if let Some(corte) = o.len().checked_sub(r.len())
            && o.is_char_boundary(corte)
            && o[corte..].eq_ignore_ascii_case(r)
        {
            return o[..corte].trim_end();
        }
    }
    opcion
}

fn boton(texto: &str, id: String, aprueba: bool, relleno: bool) -> BotonAviso {
    BotonAviso {
        texto: texto.into(),
        id,
        aprueba,
        relleno,
    }
}

/// La clase como va en el `id`, igual que en JSON.
fn nombre(clase: Clase) -> &'static str {
    match clase {
        Clase::Permiso => "permiso",
        Clase::Pregunta => "pregunta",
        Clase::Termino => "termino",
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, SystemTime};

    use tsuba_plugin::{BlockedKind, BotonAviso, RunState, ToPlugin};

    use super::*;
    use crate::codex::CodexEvent;
    use crate::permisos::{Ask, Conn};
    use crate::preguntas::Pregunta;

    const P: &str = "4127-3";
    const DESDE: u64 = 1_797_001_380;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(DESDE + secs)
    }

    /// Una conexión que nadie lee: basta para guardar la pregunta.
    fn conn() -> Conn {
        Conn(UnixStream::pair().unwrap().0)
    }

    /// Lo que sabe el plugin, con un panel abierto.
    struct Mundo {
        panes: Panes,
        asks: Asks,
        preguntas: Preguntas,
        /// El otro lado de la conexión de cada tarjeta, como el hook que espera su respuesta.
        hooks: Vec<UnixStream>,
    }

    impl Mundo {
        fn new() -> Mundo {
            let mut panes = Panes::default();
            panes.apply(
                &ToPlugin::PaneOpened {
                    pane: P.into(),
                    cwd: None,
                },
                at(0),
            );
            Mundo {
                panes,
                asks: Asks::default(),
                preguntas: Preguntas::default(),
                hooks: Vec::new(),
            }
        }

        /// Un OSC 7501 de `app`.
        fn status(
            &mut self,
            app: &str,
            state: RunState,
            kind: BlockedKind,
            title: &str,
            secs: u64,
        ) {
            let msg = ToPlugin::ProgramStatus {
                pane: P.into(),
                id: "s1".into(),
                app: app.into(),
                state,
                kind,
                progress: None,
                title: title.into(),
                message: "Las pruebas de kiosko-api pasan.".into(),
            };
            self.panes.apply(&msg, at(secs));
            // Como main.rs: la tarjeta sigue al estado de su panel.
            if let Some(pane) = self.asks.apply(&msg, |p| self.panes.run(p)) {
                self.panes.asking(&pane, self.asks.waiting(&pane), at(secs));
            }
        }

        /// Una tarjeta de permiso que espera, como la pone main.rs.
        fn pide(&mut self, ask: Ask) {
            let (conn, hook) = UnixStream::pair().unwrap();
            self.hooks.push(hook);
            let blocked = self.panes.run(P) == Some(RunState::Blocked);
            let pane = self.asks.asked(ask, Conn(conn), false, blocked, at(5));
            self.panes.asking(&pane, self.asks.waiting(&pane), at(5));
        }

        /// Una pregunta que espera en el hook, como la pone main.rs.
        fn pregunta(&mut self, p: Pregunta) {
            let pane = self.preguntas.asked(p, conn(), at(6));
            self.panes.preguntando(&pane, Some(at(6)), at(6));
        }

        fn lista(&self, lang: &str) -> Vec<Aviso> {
            lista(&self.panes, &self.asks, &self.preguntas, lang)
        }

        /// El único aviso.
        fn uno(&self) -> Aviso {
            let mut l = self.lista("es");
            assert_eq!(l.len(), 1, "{l:?}");
            l.remove(0)
        }
    }

    fn ask(tool: &str, lines: &[&str], descripcion: &str, always: bool) -> Ask {
        Ask {
            id: 7,
            pane: P.into(),
            tool: tool.into(),
            summary: format!("{tool}: algo"),
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            always: always.then(|| "Bash(npm test:*) en esta sesión".into()),
            session: "s1".into(),
            rules: Vec::new(),
            project: "kiosko-api".into(),
            descripcion: descripcion.into(),
            cambio: (tool == "Edit").then_some((14, 3)),
        }
    }

    fn pregunta(
        tool: &str,
        texto: &str,
        opciones: &[&str],
        recomendada: Option<usize>,
    ) -> Pregunta {
        Pregunta {
            id: 8,
            pane: P.into(),
            tool: tool.into(),
            texto: texto.into(),
            opciones: opciones.iter().map(|o| (*o).to_owned()).collect(),
            recomendada,
        }
    }

    fn boton(texto: &str, id: &str, aprueba: bool, relleno: bool) -> BotonAviso {
        BotonAviso {
            texto: texto.into(),
            id: id.into(),
            aprueba,
            relleno,
        }
    }

    #[test]
    fn each_state_gives_its_aviso() {
        let si = boton("Sí", "permiso:si:7", true, true);
        let siempre = boton("Siempre", "permiso:siempre:7", true, false);
        let no = boton("No", "permiso:no:7", false, false);
        let claude =
            |m: &mut Mundo| m.status("claude-code", RunState::Working, BlockedKind::None, "", 1);
        type Caso = (
            &'static str,
            Box<dyn Fn(&mut Mundo)>,
            Clase,
            &'static str,
            Vec<BotonAviso>,
        );
        let casos: Vec<Caso> = vec![
            (
                "un Bash espera: su descripción",
                Box::new(|m| {
                    m.pide(ask(
                        "Bash",
                        &["npm test", "echo listo"],
                        "Corre las pruebas",
                        true,
                    ))
                }),
                Clase::Permiso,
                "Corre las pruebas",
                vec![si.clone(), siempre.clone(), no.clone()],
            ),
            (
                "un Bash sin descripción: su primera línea",
                Box::new(|m| m.pide(ask("Bash", &["npm test", "echo listo"], "", false))),
                Clase::Permiso,
                "npm test",
                vec![si.clone(), no.clone()],
            ),
            (
                "un Edit: el nombre del archivo",
                Box::new(|m| {
                    m.pide(ask(
                        "Edit",
                        &["/Users/ana/kiosko-api/src/caja.rs"],
                        "",
                        false,
                    ))
                }),
                Clase::Permiso,
                "caja.rs",
                vec![si.clone(), no.clone()],
            ),
            (
                "una pregunta: sus opciones, la recomendada con relleno",
                Box::new(|m| {
                    m.pregunta(pregunta(
                        "AskUserQuestion",
                        "¿El corte lleva las propinas?",
                        &["Aparte", "Dentro (Recommended)", "No"],
                        Some(1),
                    ));
                }),
                Clase::Pregunta,
                "¿El corte lleva las propinas?",
                vec![
                    boton("Aparte", "pregunta:0:8", false, false),
                    boton("Dentro", "pregunta:1:8", false, true),
                    boton("No", "pregunta:2:8", false, false),
                ],
            ),
            (
                "un plan sin título",
                Box::new(|m| m.pregunta(pregunta("ExitPlanMode", "", &[], None))),
                Clase::Pregunta,
                "¿Apruebas el plan?",
                vec![
                    boton("Aprobar", "pregunta:aprobar:8", false, true),
                    boton("Seguir planeando", "pregunta:seguir:8", false, false),
                ],
            ),
            (
                "un plan con título",
                Box::new(|m| m.pregunta(pregunta("ExitPlanMode", "Corte de caja", &[], None))),
                Clase::Pregunta,
                "Corte de caja",
                vec![
                    boton("Aprobar", "pregunta:aprobar:8", false, true),
                    boton("Seguir planeando", "pregunta:seguir:8", false, false),
                ],
            ),
            (
                "pide permiso por 7501, sin título",
                Box::new(|m| {
                    m.status(
                        "claude-code",
                        RunState::Blocked,
                        BlockedKind::Permission,
                        "",
                        2,
                    )
                }),
                Clase::Permiso,
                "Pide permiso",
                Vec::new(),
            ),
            (
                "espera una respuesta por 7501, con título",
                Box::new(|m| {
                    m.status(
                        "claude-code",
                        RunState::Blocked,
                        BlockedKind::Question,
                        "Elige una base",
                        2,
                    );
                }),
                Clase::Pregunta,
                "Elige una base",
                Vec::new(),
            ),
            (
                "espera sin decir qué",
                Box::new(|m| m.status("claude-code", RunState::Blocked, BlockedKind::None, "", 2)),
                Clase::Pregunta,
                "Espera tu respuesta",
                Vec::new(),
            ),
            (
                "espera que inicies sesión: el título no cuenta",
                Box::new(|m| {
                    m.status(
                        "claude-code",
                        RunState::Blocked,
                        BlockedKind::Auth,
                        "Login",
                        2,
                    )
                }),
                Clase::Pregunta,
                "Espera que inicies sesión",
                Vec::new(),
            ),
            (
                "terminó sin título: el nombre del agente",
                Box::new(|m| m.status("claude-code", RunState::Done, BlockedKind::None, "", 2)),
                Clase::Termino,
                "Claude",
                Vec::new(),
            ),
            (
                "terminó con título",
                Box::new(|m| {
                    m.status(
                        "claude-code",
                        RunState::Done,
                        BlockedKind::None,
                        "Listo el corte",
                        2,
                    )
                }),
                Clase::Termino,
                "Listo el corte",
                Vec::new(),
            ),
            (
                "Codex terminó",
                Box::new(|m| {
                    let codex = ToPlugin::Foreground {
                        pane: P.into(),
                        program: Some("codex".into()),
                    };
                    m.panes.apply(&codex, at(1));
                    let fin = [
                        CodexEvent::TaskStarted,
                        CodexEvent::TaskComplete { duration_ms: 1000 },
                    ];
                    m.panes.codex(P, &fin, at(2));
                }),
                Clase::Termino,
                "Codex",
                Vec::new(),
            ),
            (
                "se detuvo con un error",
                Box::new(|m| {
                    m.status("claude-code", RunState::Error, BlockedKind::None, "Bash", 2)
                }),
                Clase::Termino,
                "Se detuvo con un error",
                Vec::new(),
            ),
        ];
        for (caso, prepara, clase, titulo, botones) in casos {
            let mut m = Mundo::new();
            claude(&mut m);
            prepara(&mut m);
            let a = m.uno();
            assert_eq!((a.clase, a.titulo.as_str()), (clase, titulo), "{caso}");
            assert_eq!(a.botones, botones, "{caso}");
            assert_eq!(a.pane, P, "{caso}");
            let (_, _, since) = m.panes.estado(P).unwrap();
            let desde = since
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            assert_eq!(a.desde, desde, "{caso}");
            let nombre = match clase {
                Clase::Permiso => "permiso",
                Clase::Pregunta => "pregunta",
                Clase::Termino => "termino",
            };
            // Lo que viene de un hook (lo que tiene botones) lleva el número de su pregunta.
            let n = match (clase, a.botones.is_empty()) {
                (_, true) => String::new(),
                (Clase::Permiso, false) => ":7".into(),
                _ => ":8".into(),
            };
            assert_eq!(a.id, format!("{P}:{nombre}:{desde}{n}"), "{caso}");
            // Una pregunta del hook se suelta a la terminal con «Ir ›», al verla, al vencer o con «–»; un permiso del
            // hook, solo al vencer o con «–».
            let del_hook = clase == Clase::Pregunta && !a.botones.is_empty();
            assert_eq!(
                a.soltar,
                del_hook.then(|| "pregunta:soltar:8".into()),
                "{caso}"
            );
            let vence = match (clase, a.botones.is_empty()) {
                (_, true) => None,
                (Clase::Permiso, false) => Some("permiso:soltar:7".to_owned()),
                _ => Some("pregunta:soltar:8".to_owned()),
            };
            assert_eq!(a.vence, vence, "{caso}");
        }
    }

    #[test]
    fn a_question_or_permission_let_go_stays_without_buttons() {
        let mut m = Mundo::new();
        m.pregunta(pregunta(
            "AskUserQuestion",
            "¿El corte lleva las propinas?",
            &["Aparte", "Dentro"],
            None,
        ));
        let antes = m.uno();
        assert_eq!(m.preguntas.click("pregunta:soltar:8"), Some(P.into()));
        let despues = m.uno();
        assert_eq!(
            (despues.id.as_str(), despues.clase, despues.titulo.as_str()),
            (antes.id.as_str(), Clase::Pregunta, antes.titulo.as_str())
        );
        assert_eq!(
            (despues.botones, despues.soltar, despues.vence),
            (Vec::new(), None, None)
        );

        let mut m = Mundo::new();
        m.pide(ask("Bash", &["npm test"], "Corre las pruebas", true));
        let antes = m.uno();
        assert_eq!(m.asks.responder_aviso("permiso:soltar:7"), Some(P.into()));
        let despues = m.uno();
        assert_eq!(
            (despues.id.as_str(), despues.clase, despues.titulo.as_str()),
            (antes.id.as_str(), Clase::Permiso, "Corre las pruebas")
        );
        assert_eq!(despues.detalle, antes.detalle);
        assert_eq!(
            (despues.botones, despues.soltar, despues.vence),
            (Vec::new(), None, None)
        );
    }

    #[test]
    fn a_card_carries_what_yes_approves() {
        let mut m = Mundo::new();
        m.pide(ask(
            "Edit",
            &["/Users/ana/kiosko-api/src/caja.rs"],
            "",
            false,
        ));
        let a = m.uno();
        assert_eq!(
            a.detalle,
            vec!["/Users/ana/kiosko-api/src/caja.rs".to_owned()]
        );
        assert_eq!(a.cambio, Some((14, 3)));
        assert_eq!(a.agente, "claude");
        assert_eq!(a.nota, None);
        assert_eq!(a.desde, DESDE + 5);
    }

    #[test]
    fn what_it_said_goes_in_the_note() {
        let mut m = Mundo::new();
        m.status("claude-code", RunState::Done, BlockedKind::None, "", 2);
        assert_eq!(
            m.uno().nota.as_deref(),
            Some("Las pruebas de kiosko-api pasan.")
        );
        m.status("claude-code", RunState::Error, BlockedKind::None, "", 3);
        assert_eq!(
            m.uno().nota.as_deref(),
            Some("Las pruebas de kiosko-api pasan.")
        );
    }

    #[test]
    fn a_card_wins_over_a_question_and_both_over_7501() {
        let mut m = Mundo::new();
        m.status("claude-code", RunState::Done, BlockedKind::None, "Listo", 1);
        m.pregunta(pregunta("ExitPlanMode", "Corte de caja", &[], None));
        assert_eq!(m.uno().clase, Clase::Pregunta);
        m.pide(ask("Bash", &["npm test"], "", false));
        let a = m.uno();
        assert_eq!((a.clase, a.titulo.as_str()), (Clase::Permiso, "npm test"));
    }

    #[test]
    fn an_answered_permission_leaves_no_aviso_behind() {
        let mut m = Mundo::new();
        m.status(
            "claude-code",
            RunState::Blocked,
            BlockedKind::Permission,
            "",
            1,
        );
        m.pide(ask("Bash", &["npm test"], "", false));
        assert_eq!(m.uno().clase, Clase::Permiso);
        // Contestada desde el aviso; el 7501 sigue diciendo que pide permiso.
        let pane = m.asks.responder_aviso("permiso:si:7").unwrap();
        m.panes.asking(&pane, m.asks.waiting(&pane), at(7));
        assert!(m.asks.contestada(P));
        assert_eq!(m.lista("es"), Vec::new());
        m.status("claude-code", RunState::Working, BlockedKind::None, "", 8);
        assert_eq!(m.lista("es"), Vec::new());
        // El turno termina y la tarjeta se retira: lo que sigue sí avisa.
        m.status("claude-code", RunState::Done, BlockedKind::None, "", 9);
        assert!(!m.asks.contestada(P));
        assert_eq!(m.uno().clase, Clase::Termino);
        // Otro permiso por 7501, sin tarjeta, vuelve a avisar.
        m.status(
            "claude-code",
            RunState::Blocked,
            BlockedKind::Permission,
            "",
            10,
        );
        assert_eq!(m.uno().titulo, "Pide permiso");
    }

    #[test]
    fn after_an_answer_another_permission_still_warns() {
        // Contestada desde el aviso, Claude siguió y en el mismo turno pide otro permiso que no tiene tarjeta (una
        // herramienta que el hook no muestra): ese sí avisa, sin botones.
        let mut m = Mundo::new();
        m.status(
            "claude-code",
            RunState::Blocked,
            BlockedKind::Permission,
            "",
            1,
        );
        m.pide(ask("Bash", &["npm test"], "", false));
        let pane = m.asks.responder_aviso("permiso:si:7").unwrap();
        m.panes.asking(&pane, m.asks.waiting(&pane), at(7));
        m.status("claude-code", RunState::Working, BlockedKind::None, "", 8);
        assert!(!m.asks.contestada(P));
        m.status(
            "claude-code",
            RunState::Blocked,
            BlockedKind::Permission,
            "WebFetch",
            9,
        );
        let a = m.uno();
        assert_eq!((a.clase, a.titulo.as_str()), (Clase::Permiso, "WebFetch"));
        assert_eq!(a.botones, Vec::new());
    }

    #[test]
    fn a_new_question_in_the_same_second_is_a_new_aviso() {
        // Otra tarjeta que reemplaza a la de antes en el mismo segundo.
        let mut m = Mundo::new();
        m.status("claude-code", RunState::Working, BlockedKind::None, "", 1);
        m.pide(ask("Bash", &["npm test"], "", false));
        let primera = m.uno();
        let mut otra = ask("Bash", &["npm run build"], "", false);
        otra.id = 9;
        m.pide(otra);
        let segunda = m.uno();
        assert_eq!(primera.desde, segunda.desde);
        assert_ne!(primera.id, segunda.id);
        assert!(segunda.id.ends_with(":9"), "{}", segunda.id);
        // El aviso del 7501, sin botones, y la tarjeta que llega en ese mismo segundo.
        let mut m = Mundo::new();
        m.status(
            "claude-code",
            RunState::Blocked,
            BlockedKind::Permission,
            "",
            5,
        );
        let del_7501 = m.uno();
        m.pide(ask("Bash", &["npm test"], "", false));
        let tarjeta = m.uno();
        assert_eq!(del_7501.desde, tarjeta.desde);
        assert_ne!(del_7501.id, tarjeta.id);
        // Y una pregunta del hook también lleva su número.
        let mut m = Mundo::new();
        m.pregunta(pregunta("ExitPlanMode", "", &[], None));
        assert_eq!(m.uno().id, format!("{P}:pregunta:{}:8", DESDE + 6));
    }

    #[test]
    fn a_new_turn_is_a_new_aviso() {
        let mut m = Mundo::new();
        m.status("claude-code", RunState::Done, BlockedKind::None, "", 1);
        let primero = m.uno();
        m.status("claude-code", RunState::Working, BlockedKind::None, "", 2);
        assert_eq!(m.lista("es"), Vec::new());
        m.status("claude-code", RunState::Done, BlockedKind::None, "", 3);
        let segundo = m.uno();
        assert_eq!(
            (primero.clase, segundo.clase),
            (Clase::Termino, Clase::Termino)
        );
        assert_ne!(primero.id, segundo.id);
    }

    #[test]
    fn english_buttons_in_english() {
        let mut m = Mundo::new();
        m.pide(ask("Bash", &["npm test"], "", true));
        let textos = |a: &Aviso| {
            a.botones
                .iter()
                .map(|b| b.texto.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(textos(&m.lista("en")[0]), ["Yes", "Always", "No"]);
        let mut m = Mundo::new();
        m.pregunta(pregunta("ExitPlanMode", "", &[], None));
        let a = &m.lista("en")[0];
        assert_eq!(textos(a), ["Approve", "Keep planning"]);
        assert_eq!(a.titulo, "Approve the plan?");
    }

    #[test]
    fn nothing_without_an_agent() {
        let mut m = Mundo::new();
        m.status(
            "vim",
            RunState::Blocked,
            BlockedKind::Question,
            "¿Guardar?",
            1,
        );
        assert_eq!(m.lista("es"), Vec::new());
        m.status("vim", RunState::Done, BlockedKind::None, "", 2);
        assert_eq!(m.lista("es"), Vec::new());
    }

    #[test]
    fn working_and_idle_say_nothing() {
        let mut m = Mundo::new();
        m.status(
            "claude-code",
            RunState::Working,
            BlockedKind::None,
            "Bash",
            1,
        );
        assert_eq!(m.lista("es"), Vec::new());
        m.status("claude-code", RunState::Idle, BlockedKind::None, "", 2);
        assert_eq!(m.lista("es"), Vec::new());
    }

    #[test]
    fn sorted_by_pane() {
        let mut m = Mundo::new();
        for pane in ["4127-9", "4127-1"] {
            m.panes.apply(
                &ToPlugin::PaneOpened {
                    pane: pane.into(),
                    cwd: None,
                },
                at(0),
            );
            m.panes.apply(
                &ToPlugin::ProgramStatus {
                    pane: pane.into(),
                    id: "s1".into(),
                    app: "claude-code".into(),
                    state: RunState::Done,
                    kind: BlockedKind::None,
                    progress: None,
                    title: String::new(),
                    message: String::new(),
                },
                at(1),
            );
        }
        let panes: Vec<_> = m.lista("es").into_iter().map(|a| a.pane).collect();
        assert_eq!(panes, ["4127-1", "4127-9"]);
    }
}
