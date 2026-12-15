//! Lo que abre cada pieza del uso en el pie (`lineas::usage_fields`): un vistazo encima de ella, con lo que llegó de
//! verdad y nada más. El contexto lleva debajo el avance de la pestaña (lo pone la app); el modelo solo informa; los
//! límites y el gasto llevan a la hoja del consumo (⌘⇧U).

use std::time::{Duration, SystemTime};

use tsuba_plugin::{Cifra, Field, Renglon, Vistazo};

use crate::ajustes::{cuando, entero, vivo};
use crate::codex::{Limit, window_name};
use crate::consumo::money;
use crate::hoy::Gasto;
use crate::idioma::t;
use crate::lineas::{
    KEEP_ANILLO, KEEP_COSTO, KEEP_CTX, KEEP_MODELO, KEEP_VENTANA, SEVEN_DAYS, ratio,
};
use crate::panel::span;

/// La capa de los vistazos en `ToPlugin::Clicked`.
pub const CAPA: &str = "vistazo";
/// El renglón que abre la hoja del consumo, como su atajo.
pub const CONSUMO: &str = "consumo";
/// El vistazo del gasto: al abrirlo se lee lo de hoy y la semana (`hoy::gasto`).
pub const GASTO: &str = "gasto";

/// Lo que se sabe del uso del agente de un panel.
#[derive(Debug)]
pub struct Datos<'a> {
    /// «Claude Code» o «Codex».
    pub agente: &'static str,
    /// El nombre que muestra el pie, y el id que dio el agente.
    pub model: &'a str,
    pub model_id: &'a str,
    /// El contexto usado, de 0 a 1, y el tamaño de la ventana en tokens.
    pub ctx: Option<f32>,
    pub ctx_size: Option<u64>,
    /// Lo que lleva la sesión, en dólares y en tiempo.
    pub cost: Option<f64>,
    pub duration: Option<Duration>,
    /// Los límites de la cuenta.
    pub limits: &'a [Limit],
    /// Lo de hoy y la semana, si ya se leyó (tarea 3).
    pub gasto: Option<&'a Gasto>,
}

/// Los vistazos de los campos de `usage_fields`, con `campos` apuntando a su índice en `fields`.
pub fn vistazos(fields: &[Field], d: &Datos, now: SystemTime, lang: &str) -> Vec<Vistazo> {
    // `[ctx, modelo, limites, gasto]`: los campos que abren cada uno.
    let mut campos: [Vec<u8>; 4] = Default::default();
    for (i, f) in fields.iter().enumerate() {
        let Ok(i) = u8::try_from(i) else { break };
        let cual = match f {
            Field::Meter { keep: KEEP_CTX, .. } => 0,
            Field::Text {
                keep: KEEP_MODELO, ..
            } => 1,
            Field::Meter {
                keep: KEEP_VENTANA, ..
            }
            | Field::Ring {
                keep: KEEP_ANILLO, ..
            } => 2,
            Field::Text {
                keep: KEEP_COSTO, ..
            } => 3,
            _ => continue,
        };
        campos[cual].push(i);
    }
    let [ctx, modelo, limites, gasto] = campos;
    let por_ciento = |n: f32| t(lang, "por-ciento").replace("{n}", &entero(n));
    let mut out = Vec::new();
    if let Some(usado) = d.ctx.map(ratio).filter(|_| !ctx.is_empty()) {
        let usado_100 = (usado * 100.0).round();
        let queda = t(lang, "vistazo-queda").replace("{n}", &entero(100.0 - usado_100));
        out.push(Vistazo {
            avance: true,
            medidor: Some(usado),
            cifras: vec![cifra(
                t(lang, "vistazo-ctx-usado"),
                format!("{} · {queda}", por_ciento(usado_100)),
            )],
            ..vistazo(
                "ctx",
                ctx,
                "vistazo-ctx-rotulo",
                t(lang, "vistazo-ctx-titulo"),
                lang,
            )
        });
    }
    if !d.model.is_empty() && !modelo.is_empty() {
        let mut cifras = Vec::new();
        if let Some(size) = d.ctx_size {
            let miles = (size as f64 / 1000.0).round() as u64;
            cifras.push(cifra(t(lang, "vistazo-ventana-ctx"), format!("{miles}k")));
        }
        if !d.model_id.is_empty() && d.model_id != d.model {
            cifras.push(cifra(t(lang, "vistazo-modelo"), d.model_id.to_owned()));
        }
        if let Some(duration) = d.duration {
            cifras.push(cifra(t(lang, "vistazo-en-esta-sesion"), span(duration)));
        }
        out.push(Vistazo {
            cifras,
            pista: t(lang, "vistazo-pista-modelo").replace("{agente}", d.agente),
            ..vistazo("modelo", modelo, "vistazo-modelo-rotulo", d.model, lang)
        });
    }
    if !limites.is_empty() {
        let mut vivos: Vec<&Limit> = d.limits.iter().filter(|l| vivo(l, now)).collect();
        vivos.sort_by_key(|l| l.window_minutes);
        let mut cifras = Vec::new();
        for l in vivos {
            // La de una semana se llama así, no «ventana de 7 d».
            let nombre = if l.window_minutes == SEVEN_DAYS {
                t(lang, "vistazo-semana").to_owned()
            } else {
                t(lang, "vistazo-ventana-de").replace("{v}", &window_name(l.window_minutes))
            };
            cifras.push(cifra(&nombre, por_ciento(l.used)));
            // Sin el verbo: «se renueva · a las 20:40», no «se renueva · se reinicia a las 20:40».
            let renueva = l.resets_at.map(|at| cuando(at, now, lang, false));
            if let Some(renueva) = renueva.filter(|r| !r.is_empty()) {
                cifras.push(cifra(t(lang, "vistazo-se-renueva"), renueva));
            }
        }
        out.push(Vistazo {
            cifras,
            renglones: vec![al_consumo(lang)],
            ..vistazo(
                "limites",
                limites,
                "vistazo-limites-rotulo",
                t(lang, "vistazo-limites-titulo"),
                lang,
            )
        });
    }
    if let Some(cost) = d.cost.filter(|_| !gasto.is_empty()) {
        let g = d.gasto.cloned().unwrap_or_default();
        let cifras = [
            ("vistazo-hoy", g.hoy),
            ("vistazo-esta-semana", g.semana),
            ("vistazo-proyecto-hoy", g.proyecto_hoy),
        ]
        .into_iter()
        .filter_map(|(clave, usd)| Some(cifra(t(lang, clave), money(usd?))))
        .collect();
        let titulo = t(lang, "vistazo-gasto-titulo").replace("{usd}", &money(cost));
        out.push(Vistazo {
            sub: d.model.to_owned(),
            cifras,
            renglones: vec![al_consumo(lang)],
            ..vistazo(GASTO, gasto, "vistazo-gasto-rotulo", &titulo, lang)
        });
    }
    out
}

/// Un vistazo con su id, sus campos, su rótulo (una clave del catálogo) y su título, sin nada más.
fn vistazo(id: &str, campos: Vec<u8>, rotulo: &'static str, titulo: &str, lang: &str) -> Vistazo {
    Vistazo {
        id: id.into(),
        campos,
        rotulo: t(lang, rotulo).into(),
        titulo: titulo.into(),
        sub: String::new(),
        medidor: None,
        cifras: Vec::new(),
        renglones: Vec::new(),
        pista: String::new(),
        avance: false,
    }
}

fn cifra(nombre: &str, valor: String) -> Cifra {
    Cifra {
        nombre: nombre.into(),
        valor,
    }
}

/// «Abrir el consumo», con su atajo como lo escribe la app.
fn al_consumo(lang: &str) -> Renglon {
    let atajo = if cfg!(target_os = "macos") {
        "⌘⇧U ›"
    } else {
        "Ctrl+Shift+U ›"
    };
    Renglon {
        texto: t(lang, "vistazo-abrir-consumo").into(),
        der: atajo.into(),
        button: Some(CONSUMO.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ajustes::tests::{local_at, viernes};
    use crate::lineas::usage_fields;

    fn limit(used: f32, window_minutes: u32, resets_at: SystemTime) -> Limit {
        Limit {
            used,
            window_minutes,
            resets_at: Some(resets_at),
        }
    }

    /// Los límites del boceto, un viernes a las 18:00: 5 h al 10 % y la semana al 33 %.
    fn limites() -> Vec<Limit> {
        vec![
            limit(10.0, 300, local_at(12, 11, 20, 40)),
            limit(33.0, 10080, local_at(12, 14, 9, 0)),
        ]
    }

    /// Lo del boceto: Opus 5.5 de Claude Code con el contexto al 23 %, una ventana de un millón, 1 h 12 min y $12.04.
    fn datos(limits: &[Limit]) -> Datos<'_> {
        Datos {
            agente: "Claude Code",
            model: "Opus 5.5",
            model_id: "claude-opus-5-5",
            ctx: Some(0.23),
            ctx_size: Some(1_000_000),
            cost: Some(12.04),
            duration: Some(Duration::from_secs(72 * 60)),
            limits,
            gasto: None,
        }
    }

    /// Los vistazos de `d` con los campos que el pie haría con lo mismo.
    fn de(d: &Datos, lang: &str) -> Vec<Vistazo> {
        let cost = d.cost.map(crate::consumo::money);
        let fields = usage_fields(d.model, d.ctx, cost, d.limits, viernes(), lang);
        vistazos(&fields, d, viernes(), lang)
    }

    fn el<'a>(v: &'a [Vistazo], id: &str) -> &'a Vistazo {
        v.iter()
            .find(|v| v.id == id)
            .unwrap_or_else(|| panic!("sin «{id}»: {v:?}"))
    }

    fn cifra(nombre: &str, valor: &str) -> Cifra {
        Cifra {
            nombre: nombre.into(),
            valor: valor.into(),
        }
    }

    /// El renglón que abre el consumo, con su atajo como lo escribe la app.
    fn al_consumo() -> Renglon {
        Renglon {
            texto: "Abrir el consumo".into(),
            der: if cfg!(target_os = "macos") {
                "⌘⇧U ›"
            } else {
                "Ctrl+Shift+U ›"
            }
            .into(),
            button: Some("consumo".into()),
        }
    }

    #[test]
    fn each_field_opens_its_glance() {
        let limits = limites();
        let v = de(&datos(&limits), "es");
        let campos: Vec<(&str, &[u8])> = v.iter().map(|v| (v.id.as_str(), &v.campos[..])).collect();
        assert_eq!(
            campos,
            [
                ("ctx", &[0][..]),
                ("modelo", &[1]),
                ("limites", &[2, 3]),
                ("gasto", &[4]),
            ]
        );
        // Con solo la semana, los límites son ese campo.
        let semana = [limits[1].clone()];
        let v = de(&datos(&semana), "es");
        assert_eq!(el(&v, "limites").campos, [2]);
        assert_eq!(el(&v, "gasto").campos, [3]);
        // Lo que no está en el pie no abre nada: sin contexto, sin modelo, sin límites ni costo, ningún vistazo.
        let nada = Datos {
            model: "",
            ctx: None,
            cost: None,
            limits: &[],
            ..datos(&[])
        };
        assert_eq!(de(&nada, "es"), []);
        // Los campos que siguen a los del uso (el aviso de Raccoon, el estado) no abren nada.
        let mut fields = usage_fields("Opus 5.5", Some(0.23), None, &[], viernes(), "es");
        fields.push(Field::Text {
            text: "Raccoon también pregunta".into(),
            tone: tsuba_plugin::Tone::Dim,
            pill: false,
            icon: None,
            keep: 7,
        });
        fields.push(Field::Event {
            state: Some(tsuba_plugin::RunState::Done),
            text: "Listo".into(),
            time: "18:00".into(),
            button: "agent-panel".into(),
            agent: "claude".into(),
            since: None,
            kind: tsuba_plugin::BlockedKind::None,
        });
        let v = vistazos(&fields, &datos(&[]), viernes(), "es");
        let campos: Vec<(&str, &[u8])> = v.iter().map(|v| (v.id.as_str(), &v.campos[..])).collect();
        assert_eq!(campos, [("ctx", &[0][..]), ("modelo", &[1])]);
    }

    #[test]
    fn the_context_glance() {
        let v = de(&datos(&[]), "es");
        assert_eq!(
            el(&v, "ctx"),
            &Vistazo {
                id: "ctx".into(),
                campos: vec![0],
                rotulo: "Contexto y avance".into(),
                titulo: "Contexto".into(),
                sub: String::new(),
                medidor: Some(0.23),
                cifras: vec![cifra("contexto usado", "23 % · queda 77 %")],
                renglones: Vec::new(),
                pista: String::new(),
                avance: true,
            }
        );
        let v = de(&datos(&[]), "en");
        let ctx = el(&v, "ctx");
        assert_eq!(
            (ctx.rotulo.as_str(), ctx.titulo.as_str()),
            ("Context and progress", "Context")
        );
        assert_eq!(ctx.cifras, [cifra("context used", "23% · 77% left")]);
    }

    #[test]
    fn the_model_glance_says_only_what_arrived() {
        let v = de(&datos(&[]), "es");
        assert_eq!(
            el(&v, "modelo"),
            &Vistazo {
                id: "modelo".into(),
                campos: vec![1],
                rotulo: "Modelo del agente".into(),
                titulo: "Opus 5.5".into(),
                sub: String::new(),
                medidor: None,
                cifras: vec![
                    cifra("ventana de contexto", "1000k"),
                    cifra("modelo", "claude-opus-5-5"),
                    cifra("en esta sesión", "1 h 12 min"),
                ],
                renglones: Vec::new(),
                pista: "Una sesión de Claude Code en la terminal.".into(),
                avance: false,
            }
        );
        let doscientos = Datos {
            ctx_size: Some(200_000),
            ..datos(&[])
        };
        assert_eq!(
            el(&de(&doscientos, "es"), "modelo").cifras[0],
            cifra("ventana de contexto", "200k")
        );
        // Lo que no llegó no sale: sin tamaño, sin duración, y con el id igual al nombre o vacío.
        for model_id in ["Opus 5.5", ""] {
            let poco = Datos {
                model_id,
                ctx_size: None,
                duration: None,
                ..datos(&[])
            };
            assert_eq!(el(&de(&poco, "es"), "modelo").cifras, []);
        }
        let codex = Datos {
            agente: "Codex",
            ..datos(&[])
        };
        assert_eq!(
            el(&de(&codex, "es"), "modelo").pista,
            "Una sesión de Codex en la terminal."
        );
        let en = de(&datos(&[]), "en");
        let modelo = el(&en, "modelo");
        assert_eq!(modelo.rotulo, "Agent model");
        assert_eq!(
            modelo.cifras,
            [
                cifra("context window", "1000k"),
                cifra("model", "claude-opus-5-5"),
                cifra("this session", "1 h 12 min"),
            ]
        );
        assert_eq!(modelo.pista, "A Claude Code session in the terminal.");
    }

    #[test]
    fn the_limits_glance() {
        let now = viernes();
        let limits = limites();
        let v = de(&datos(&limits), "es");
        assert_eq!(
            el(&v, "limites"),
            &Vistazo {
                id: "limites".into(),
                campos: vec![2, 3],
                rotulo: "Consumo".into(),
                titulo: "Límites de la cuenta".into(),
                sub: String::new(),
                medidor: None,
                cifras: vec![
                    cifra("ventana de 5 h", "10 %"),
                    cifra("se renueva", "a las 20:40"),
                    cifra("semana", "33 %"),
                    cifra("se renueva", "el lunes"),
                ],
                renglones: vec![al_consumo()],
                pista: String::new(),
                avance: false,
            }
        );
        let en = de(&datos(&limits), "en");
        let en = el(&en, "limites");
        assert_eq!(
            (en.rotulo.as_str(), en.titulo.as_str()),
            ("Usage", "Account limits")
        );
        assert_eq!(en.cifras[0], cifra("5 h window", "10%"));
        assert_eq!(en.cifras[1], cifra("renews", "at 20:40"));
        assert_eq!(en.cifras[3], cifra("renews", "on Monday"));
        assert_eq!(en.cifras[2], cifra("week", "33%"));
        assert_eq!(en.renglones[0].texto, "Open usage");
        // Una ventana que ya se reinició no da cifras; sin hora de reinicio, solo su porcentaje.
        let mut otros = limites();
        otros[0].resets_at = Some(now - Duration::from_secs(1));
        otros[1].resets_at = None;
        let v = de(&datos(&otros), "es");
        assert_eq!(el(&v, "limites").cifras, [cifra("semana", "33 %")]);
    }

    #[test]
    fn the_spend_glance_of_the_session() {
        let v = de(&datos(&[]), "es");
        assert_eq!(
            el(&v, "gasto"),
            &Vistazo {
                id: "gasto".into(),
                campos: vec![2],
                rotulo: "Gasto".into(),
                titulo: "$12.04 en esta sesión".into(),
                sub: "Opus 5.5".into(),
                medidor: None,
                cifras: Vec::new(),
                renglones: vec![al_consumo()],
                pista: String::new(),
                avance: false,
            }
        );
        let en = de(&datos(&[]), "en");
        assert_eq!(el(&en, "gasto").rotulo, "Spent");
        assert_eq!(el(&en, "gasto").titulo, "$12.04 this session");
        // Lo de hoy y la semana, cuando llega, va en ese orden; lo que no se sabe no sale.
        let gasto = Gasto {
            hoy: Some(7.0),
            semana: Some(10.0),
            proyecto_hoy: None,
        };
        let con = Datos {
            gasto: Some(&gasto),
            ..datos(&[])
        };
        assert_eq!(
            el(&de(&con, "es"), "gasto").cifras,
            [cifra("hoy", "$7.00"), cifra("esta semana", "$10.00")]
        );
    }
}
