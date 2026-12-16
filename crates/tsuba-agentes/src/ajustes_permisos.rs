//! La sección Agentes de la ventana de ajustes: si Tsuba contesta los permisos y las preguntas de Claude Code en sus
//! paneles (el plugin `tsuba` de `paneles/`), y lo que haya quedado de antes fuera de ellos (antes.rs), con el botón
//! «Quitar lo de antes»: el clic es el sí de la persona.
//!
//! Lo de antes se lee cada vez que la sección se muestra o se vuelve a su ventana, y otra vez en el clic: se quita lo
//! que hay en ese momento. Todo corre en el hilo de los ajustes del plugin (main.rs), nunca en el de la app. Nada del
//! archivo ni de las reglas va a un registro.
//!
//! Si una sesión de un panel no cargó el plugin (`sin_cargar`: sin la marca de `inicio`, o un Claude Code más viejo que
//! `CLAUDE_MINIMO`), un renglón en ámbar lo dice. Las capturas son las que ya leyó el hilo de la línea de estado; aquí
//! solo se miran las marcas.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tsuba_plugin::{Button, ButtonId, Dossier, FromPlugin, PaneRef, Tone};

use crate::ajustes::con_casa;
use crate::antes::{self, Antes};
use crate::idioma;
use crate::instalar;
use crate::lineas::{self, Capture};
use crate::permisos::{Concedidas, GUARD, raccoon_asks};
use crate::transcripcion::cut;

/// El id de la sección, y su botón.
pub const ID: &str = "agentes";
pub const QUITAR_ANTES: &str = "quitar-antes";

/// Lo que la ventana de ajustes enseña sin cortar aun en una pantalla chica, de 900 × 620 (`permissions_fit_at_620`,
/// en la app): las letras de un renglón de la caja de código, sus renglones (con más, la sección con lo de antes entero
/// y la nota de Raccoon pasa de la pantalla), y las reglas «Siempre».
const LETRAS: usize = 49;
const RENGLONES: usize = 9;
const SIEMPRE: usize = 4;

/// Lo que hay, para la sección.
pub struct Hay {
    /// El `settings.json`, para mostrarlo.
    pub archivo: String,
    /// Esta build trae el plugin `tsuba` (`paneles/`): la app lo carga en sus paneles.
    pub plugin: bool,
    pub antes: Antes,
    /// El `settings.json` nombra a `tsuba-agentes` pero Tsuba no sabe qué quitar (JSON inválido, una clave repetida).
    pub ajeno: bool,
    pub raccoon: bool,
    /// Claude Code tiene todos los hooks apagados (`disableAllHooks`): también los del plugin y la línea de estado.
    pub apagados: bool,
    /// La carpeta de los respaldos (con `~`), y lo que dejó ahí el último «Quitar lo de antes», relativo a ella.
    pub respaldos: String,
    pub quitado: Vec<String>,
    /// Lo que se copió entero a los respaldos pero sigue a medias donde estaba (con `~`).
    pub a_medias: Vec<String>,
    /// La versión de Claude Code de una sesión de un panel que no cargó el plugin (`sin_cargar`).
    pub sin_cargar: Option<String>,
}

/// La versión de Claude Code de una sesión que corrió en un panel desde que arrancó el plugin y no tiene marca de
/// inicio, o cuya versión es menor que CLAUDE_MINIMO. La más reciente.
///
/// La marca es un archivo de `inicios` con el nombre de la sesión (`inicio::marcar`); un enlace no cuenta. Una versión
/// que no se entiende no es vieja; sin versión ni marca se dice igual, vacía. Lee el disco: solo en el hilo de los
/// ajustes.
pub fn sin_cargar(capturas: &[Capture], inicios: &Path, desde: SystemTime) -> Option<String> {
    let marcada =
        |session: &str| fs::symlink_metadata(inicios.join(session)).is_ok_and(|m| m.is_file());
    capturas
        .iter()
        .filter(|c| c.pane.is_some() && c.at >= desde)
        .filter_map(|c| Some((c, lineas::file_name(&c.session)?)))
        .filter(|(c, session)| {
            let vieja = version(&c.version).is_some_and(|v| v < tsuba_plugin::CLAUDE_MINIMO);
            vieja || !marcada(session)
        })
        .max_by_key(|(c, _)| c.at)
        .map(|(c, _)| c.version.clone())
}

/// Lo que tarda en contar una sesión recién vista: su `inicio` pudo no haber dejado la marca todavía cuando llegó su
/// primera captura.
pub const RECIEN: Duration = Duration::from_secs(5);

/// La captura más nueva de cada panel abierto, de las que leyó el hilo de la línea de estado, y cuándo se vio por
/// primera vez su sesión en ese panel. Vive en el bucle del plugin: no lee el disco.
#[derive(Default)]
pub struct Vistas {
    cada: BTreeMap<PaneRef, (Capture, Instant)>,
}

impl Vistas {
    /// Una captura de un panel abierto, vista en `ahora`. Una más vieja que la que ya hay no la cambia; otra sesión en
    /// el mismo panel vuelve a empezar la cuenta.
    pub fn vista(&mut self, c: &Capture, ahora: Instant) {
        let Some(pane) = &c.pane else {
            return;
        };
        match self.cada.get_mut(pane) {
            Some((u, _)) if u.at > c.at => {}
            Some((u, _)) if u.session == c.session => *u = c.clone(),
            _ => {
                self.cada.insert(pane.clone(), (c.clone(), ahora));
            }
        }
    }

    /// El panel se cerró: lo suyo ya no se puede arreglar ahí.
    pub fn cerrado(&mut self, pane: &str) {
        self.cada.remove(pane);
    }

    /// Las capturas para `sin_cargar`: las de las sesiones vistas hace al menos `RECIEN`.
    pub fn para_la_hoja(&self, ahora: Instant) -> Vec<Capture> {
        let viejas = self.cada.values();
        let viejas = viejas.filter(|(_, desde)| ahora.saturating_duration_since(*desde) >= RECIEN);
        viejas.map(|(c, _)| c.clone()).collect()
    }
}

/// `2.1.347` (o `2.1.347-beta`) como números; otra cosa, `None`.
fn version(texto: &str) -> Option<(u32, u32, u32)> {
    let numeros = texto.split(['-', '+']).next()?;
    let mut partes = numeros.split('.').map(|p| p.parse::<u32>().ok());
    let v = (partes.next()??, partes.next()??, partes.next()??);
    partes.next().is_none().then_some(v)
}

/// De dónde lee y a dónde escribe la sección.
pub struct Permisos {
    /// El `settings.json` de Claude Code, sin resolver enlaces.
    pub settings: PathBuf,
    /// La carpeta de Claude Code: la de `skills/`.
    pub claude: PathBuf,
    pub home: Option<PathBuf>,
    /// La carpeta `paneles/` de esta build (`tsuba_plugin::paneles`), si la trae: la misma que la app da a sus paneles.
    pub paneles: Option<PathBuf>,
    /// La carpeta de las copias de `instalar::apply` y de lo que mueve `antes::quitar`.
    pub respaldos: PathBuf,
    /// Cuándo quedó lista la sección del último cambio.
    pub cambio: Option<Instant>,
    /// El aviso del último clic, y cuándo quedó lista su sección.
    pub aviso: Option<(&'static str, Instant)>,
    /// Lo que respaldó o movió el último «Quitar lo de antes», aunque no haya podido con todo.
    pub quitado: Vec<PathBuf>,
    /// De eso, lo que sigue a medias donde estaba: su original no se pudo quitar entero.
    pub a_medias: Vec<PathBuf>,
    /// Lo que debe pasar entre un cambio y el clic siguiente para que cuente (K4), y lo que dura el aviso de un clic.
    pub guarda: Duration,
    /// La carpeta de las marcas de `inicio` (`<estado>/agentes/inicios`); sin ella no se dice qué sesión no cargó el
    /// plugin.
    pub inicios: Option<PathBuf>,
    /// Cuándo arrancó el plugin: las capturas de antes son de otro arranque.
    pub desde: SystemTime,
}

/// Los avisos de un clic, como claves del catálogo.
const NO_PUDE: &str = "antes-no-pude";
const QUEDA_LINEA: &str = "queda-linea";

impl Permisos {
    /// La de un `claude` y una casa. `paneles` se busca una vez, aquí, junto a `me` (este tsuba-agentes, el de junto a
    /// la app): lee el disco.
    pub fn nueva(
        claude: PathBuf,
        me: Option<&Path>,
        home: Option<PathBuf>,
        respaldos: PathBuf,
    ) -> Permisos {
        Permisos {
            settings: claude.join("settings.json"),
            claude,
            home,
            paneles: me.and_then(Path::parent).and_then(tsuba_plugin::paneles),
            respaldos,
            cambio: None,
            aviso: None,
            quitado: Vec::new(),
            a_medias: Vec::new(),
            guarda: GUARD,
            inicios: None,
            desde: SystemTime::now(),
        }
    }

    /// La sección con lo que hay en `ahora`; con `clic`, después de hacer lo suyo. `None`: ese clic no cuenta, porque
    /// es el segundo de un doble clic (K4). `capturas` son las de la línea de estado que ya se leyeron, para
    /// `sin_cargar`.
    pub fn seccion(
        &mut self,
        clic: Option<&(ButtonId, Instant)>,
        ahora: Instant,
        concedidas: &Concedidas,
        capturas: &[Capture],
        lang: &str,
    ) -> Option<FromPlugin> {
        let (cambio, aviso) = match clic {
            Some((_, at))
                if self
                    .cambio
                    .is_some_and(|c| at.saturating_duration_since(c) < self.guarda) =>
            {
                return None;
            }
            Some((boton, _)) => self.hace(boton),
            // El clic que le da el foco a la ventana llega antes que el foco, que la vuelve a leer: su aviso se queda.
            None => {
                let aviso = self.aviso;
                let guarda = self.guarda;
                let reciente =
                    aviso.filter(|(_, at)| ahora.saturating_duration_since(*at) < guarda);
                (false, reciente.map(|(a, _)| a))
            }
        };
        let hay = self.hay(capturas);
        let d = dossier_permisos(&hay, aviso, concedidas, self.home.as_deref(), lang);
        if cambio {
            self.cambio = Some(Instant::now());
        }
        if clic.is_some() {
            self.aviso = aviso.map(|a| (a, Instant::now()));
        }
        Some(seccion(d, lang))
    }

    /// Lo que hace `boton` con lo de antes como está ahora: si cambió algo, y el aviso de por qué no o de lo que dejó.
    /// Sin nada de antes no hace nada: la sección que sigue ya lo dice.
    fn hace(&mut self, boton: &str) -> (bool, Option<&'static str>) {
        if boton != QUITAR_ANTES {
            return (false, None);
        }
        let antes = antes::leer(&self.settings, &self.claude, self.home.as_deref());
        if antes.nada() {
            return (false, None);
        }
        let antes::Quitado {
            hechos,
            a_medias,
            error,
        } = antes::quitar(&antes, &self.settings, &self.respaldos);
        // Lo que alcanzó a hacer ya está en los respaldos, aunque no haya podido con todo: la caja lo dice.
        let cambio = !hechos.is_empty();
        self.quitado = hechos;
        self.a_medias = a_medias;
        match error {
            // Solo la clase de error: su texto puede traer un renglón del settings.json.
            Some(err) => {
                eprintln!("agentes: no pude quitar lo de antes: {}", err.kind());
                (cambio, Some(NO_PUDE))
            }
            None => {
                // `plan_uninstall` no toca una línea de estado que alguien editó.
                let linea = antes.settings.as_ref();
                let linea = linea.is_some_and(|p| instalar::present(&p.after).0.is_some());
                (cambio, linea.then_some(QUEDA_LINEA))
            }
        }
    }

    fn hay(&self, capturas: &[Capture]) -> Hay {
        let home = self.home.as_deref();
        let antes = antes::leer(&self.settings, &self.claude, home);
        let text = instalar::resolve(&self.settings).ok().and_then(|(_, t)| t);
        let text = text.unwrap_or_default();
        let dice: Value = serde_json::from_str(&text).unwrap_or_default();
        // Apaga también la línea de estado y el hook de Raccoon.
        let apagados = dice.get("disableAllHooks") == Some(&Value::Bool(true));
        let ajeno = antes.settings.is_none()
            && text.contains("tsuba-agentes")
            && instalar::plan_uninstall(&text, Path::new("")).is_err();
        let quitado = self
            .quitado
            .iter()
            .map(|p| match p.strip_prefix(&self.respaldos) {
                Ok(dentro) => dentro.display().to_string(),
                Err(_) => con_casa(p, home),
            });
        Hay {
            archivo: con_casa(&self.settings, home),
            plugin: self.paneles.is_some(),
            antes,
            ajeno,
            raccoon: raccoon_asks(&text) && !apagados,
            apagados,
            respaldos: format!("{}/", con_casa(&self.respaldos, home)),
            quitado: quitado.collect(),
            a_medias: self.a_medias.iter().map(|p| con_casa(p, home)).collect(),
            sin_cargar: self
                .inicios
                .as_deref()
                .and_then(|i| sin_cargar(capturas, i, self.desde)),
        }
    }
}

/// Lo que dice el dossier. `aviso` es la clave del catálogo de lo que pasó con el último clic.
pub fn dossier_permisos(
    hay: &Hay,
    aviso: Option<&'static str>,
    concedidas: &Concedidas,
    home: Option<&Path>,
    lang: &str,
) -> Dossier {
    let t = |clave| idioma::t(lang, clave).to_owned();
    let queda = !hay.antes.nada();
    // Con lo de antes también: el plugin se hace a un lado y contestan los hooks de antes, que también son de Tsuba.
    let contesta = hay.plugin && !hay.apagados;
    let (vivo, tono) = match aviso {
        Some(aviso) => (aviso, Tone::Amber),
        None if queda => ("queda-antes", Tone::Amber),
        None if hay.ajeno => ("ajeno", Tone::Amber),
        None if hay.plugin && hay.apagados => ("hooks-apagados", Tone::Amber),
        None if hay.plugin => ("contesta-paneles", Tone::Green),
        None => ("sin-plugin", Tone::Amber),
    };
    let (buttons, hint) = if queda {
        let boton = Button {
            text: t(QUITAR_ANTES),
            icon: String::new(),
            button: QUITAR_ANTES.into(),
            primary: true,
            off: None,
            menu: Vec::new(),
        };
        // Con la copia que se queda, fuera de Tsuba algo suyo sigue cambiando: la nota no puede decir que ya no.
        let nota = if hay.antes.copia_queda.is_some() {
            "antes-nota-copia"
        } else {
            "antes-nota"
        };
        (vec![boton], t(nota))
    } else {
        (Vec::new(), String::new())
    };
    let code = caja(hay, aviso, home, lang);

    let mut rows = Vec::new();
    let mut notes = Vec::new();
    let en = if contesta { "en-tsuba" } else { "en-terminal" };
    rows.push((t("permisos"), t(en)));
    rows.push((t("preguntas"), t(en)));
    // Con los hooks apagados, Claude Code tampoco corre la línea de estado.
    if !hay.apagados {
        let linea = if hay.plugin {
            "linea-tsuba"
        } else {
            "linea-claude"
        };
        rows.push((t("linea"), t(linea)));
    }
    // Una sesión de un panel no cargó el plugin. Sin el plugin en esta build ningún panel lo carga: lo dice el aviso.
    // Mientras quede lo de antes, esa sesión tiene lo de antes, y con la caja no cabe: se dice cuando se quite.
    let sin_cargar = hay.sin_cargar.as_deref().filter(|_| hay.plugin && !queda);
    if let Some(v) = sin_cargar {
        let claude = if v.is_empty() {
            "Claude Code".to_owned()
        } else {
            format!("Claude Code {v}")
        };
        notes.push((rows.len(), t("sin-cargar-nota"), Tone::Amber));
        rows.push((claude, t("sin-cargar")));
    }
    if hay.raccoon {
        // Que Claude Code espere a los dos hooks no está verificado (B.4): la nota no lo afirma.
        // Con la caja y el aviso de la sesión que no cargó el plugin no cabe su nota: queda solo el ámbar.
        let cabe = sin_cargar.is_none() || code.is_empty();
        let (valor, nota) = if contesta && cabe {
            ("raccoon-pregunta", t("raccoon-nota"))
        } else if contesta {
            ("raccoon-pregunta", String::new())
        } else {
            ("raccoon-dos", String::new())
        };
        notes.push((rows.len(), nota, Tone::Amber));
        rows.push(("Raccoon".into(), t(valor)));
    }
    // Mientras quede lo de antes, o algo de Tsuba que Tsuba no sabe quitar, sí hay algo de Tsuba fuera. Con el aviso de
    // la sesión que no cargó el plugin no cabe (tras «Quitar lo de antes», con la caja de lo quitado), y vale más.
    if !queda && !hay.ajeno && hay.antes.copia_queda.is_none() && sin_cargar.is_none() {
        rows.push((t("fuera"), t("nada-de-tsuba")));
    }
    let mut data = Vec::new();
    // Con lo que se quitaría no caben.
    if contesta && !queda {
        let reglas = concedidas.lista();
        let n = reglas.len();
        let nota = if n == 1 {
            "siempre-una"
        } else {
            "siempre-nota"
        };
        data = vec![
            (
                t("espera"),
                format!("{} min", instalar::TIMEOUT / 60),
                t("espera-nota"),
            ),
            (t("siempre"), n.to_string(), t(nota)),
        ];
        // Con la caja de lo que se quitó no caben.
        if n > 0 && code.is_empty() {
            rows.push((t("siempre-titulo"), String::new()));
            let caben = if n > SIEMPRE { SIEMPRE - 1 } else { n };
            rows.extend(reglas.take(caben).map(|(regla, de)| {
                // Un renglón sin valor se dibuja como título.
                let de = if de.is_empty() { "—" } else { de };
                (regla.to_owned(), de.to_owned())
            }));
            if n > caben {
                let resto = (n - caben).to_string();
                rows.push((String::new(), t("y-mas").replace("{n}", &resto)));
            }
        }
    }
    Dossier {
        label: format!("許 · {}", t("permisos-agentes")),
        status: format!("Claude Code · {}", hay.archivo),
        sub: t("sub-permisos"),
        live: Some((format!("許 · {}", t(vivo)), tono)),
        data,
        abreast: true,
        buttons,
        hint,
        code,
        rows,
        notes,
        image: Some("casco".into()),
        ..Dossier::default()
    }
}

/// La caja: con lo de antes, lo que se quitaría, tachado (la línea de estado que se queda, en verde); tras un «Quitar
/// lo de antes», a dónde fue lo que sí se quitó (sin lo de antes, o si el clic no pudo con todo); y la copia de
/// `~/.local/bin` que se queda porque el settings.json todavía la llama, y quién. Un renglón que no cabe se corta:
/// lo de abajo también tiene que verse. Con más de `RENGLONES`, la línea de estado que se queda (en verde) se va: es
/// lo que menos dice.
fn caja(
    hay: &Hay,
    aviso: Option<&'static str>,
    home: Option<&Path>,
    lang: &str,
) -> Vec<(String, Tone)> {
    let t = |clave| idioma::t(lang, clave).to_owned();
    let mut code = lo_de_antes(hay, home, lang);
    let nada = hay.antes.nada();
    if !hay.quitado.is_empty() && (nada || aviso == Some(NO_PUDE)) {
        let titulo = if nada {
            "antes-quedo"
        } else {
            "antes-quedo-parte"
        };
        code.push((t(titulo), Tone::Dim));
        code.push((cut(hay.respaldos.clone(), LETRAS), Tone::Ink));
        let van = hay.quitado.iter();
        code.extend(van.map(|q| (cut(format!("  {q}"), LETRAS), Tone::Ink)));
        let siguen = hay.a_medias.iter();
        code.extend(siguen.map(|o| {
            (
                cut(t("antes-a-medias").replace("{f}", o), LETRAS),
                Tone::Amber,
            )
        }));
    }
    if let Some((copia, quien)) = &hay.antes.copia_queda {
        let queda = quien.dicho(&con_casa(copia, home)).texto(lang);
        code.push((cut(queda, 2 * LETRAS), Tone::Dim));
    }
    let ocupan: usize = code
        .iter()
        .map(|(l, _)| ocupa(l.strip_prefix("- ").unwrap_or(l)))
        .sum();
    if ocupan > RENGLONES
        && let Some(verde) = code.iter().position(|(_, t)| *t == Tone::Green)
    {
        code.remove(verde);
    }
    code
}

/// Lo que se quitaría, tachado.
fn lo_de_antes(hay: &Hay, home: Option<&Path>, lang: &str) -> Vec<(String, Tone)> {
    let t = |clave| idioma::t(lang, clave).to_owned();
    let mut code = Vec::new();
    if hay.antes.nada() {
        return code;
    }
    // Un texto del JSON, entre sus comillas y con la carpeta de la casa como `~`.
    let casa = home.map(|h| h.join("").display().to_string());
    let dice = |v: &Value, at: &str| {
        let texto = v.pointer(at)?.to_string();
        Some(match &casa {
            Some(casa) => texto.replace(casa, "~/"),
            None => texto,
        })
    };
    // Lo tachado no muestra su «- »: le caben dos letras más.
    let tachado = |s: String| (cut(s, LETRAS + 2), Tone::Dim);
    if let Some(plan) = &hay.antes.settings {
        let titulo = t("antes-quita");
        let mut arriba = titulo.replace("{f}", &hay.archivo);
        if ocupa(&arriba) > 1 {
            arriba = titulo.replace("{f}", "settings.json");
        }
        code.push((arriba, Tone::Dim));
        let linea = "/statusLine/command";
        let (antes, despues) = (dice(&plan.before, linea), dice(&plan.after, linea));
        if antes != despues {
            if let Some(antes) = antes {
                code.push(tachado(format!("- \"statusLine\": {antes}")));
            }
            if let Some(despues) = despues {
                code.push((cut(format!("  {despues}"), LETRAS), Tone::Green));
            }
        }
        // Los hooks en un renglón: cada uno por su subcomando, y los de por dentro, que son el mismo, juntos.
        let (ya, queda) = (
            instalar::present(&plan.before),
            instalar::present(&plan.after),
        );
        let mut van: Vec<String> = [
            ("pide", ya.1.is_some() && queda.1.is_none()),
            ("pregunta", ya.2.is_some() && queda.2.is_none()),
            ("contestada", ya.3.is_some() && queda.3.is_none()),
        ]
        .into_iter()
        .filter(|(_, va)| *va)
        .map(|(sub, _)| sub.to_owned())
        .collect();
        let dentro = instalar::dentro_present(&plan.before).len();
        match dentro.saturating_sub(instalar::dentro_present(&plan.after).len()) {
            0 => {}
            1 => van.push("dentro".into()),
            n => van.push(format!("{n} × dentro")),
        }
        if !van.is_empty() {
            code.push(tachado(format!("- \"hooks\": {}", van.join(", "))));
        }
    }
    let mueve: Vec<&PathBuf> = hay.antes.skills.iter().chain(&hay.antes.copia).collect();
    if !mueve.is_empty() {
        let titulo = if hay.antes.settings.is_some() {
            "antes-skills"
        } else {
            "antes-mueve"
        };
        code.push((t(titulo), Tone::Dim));
        code.extend(
            mueve
                .iter()
                .map(|p| tachado(format!("- {}", con_casa(p, home)))),
        );
    }
    code
}

/// Los renglones que ocupa una línea en la caja.
fn ocupa(linea: &str) -> usize {
    linea.chars().count().div_ceil(LETRAS).max(1)
}

fn seccion(dossier: Dossier, lang: &str) -> FromPlugin {
    FromPlugin::SettingsSection {
        id: ID.into(),
        ghost: "LICENTIA".into(),
        kanji: '許',
        title: idioma::t(lang, "agentes").into(),
        dossier: Box::new(dossier),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::time::Duration;

    use tsuba_plugin::encode;

    use super::*;
    use crate::antes::Llama;
    use crate::inicio::INICIOS;
    use crate::instalar::{line_command, plan_install, plan_uninstall};
    use crate::transcripcion::tests::scratch;

    /// Con línea de estado propia, el hook de Raccoon y claves que no son de Tsuba. `HOME` es la casa de la prueba.
    const AJENO: &str = r#"{
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "bash HOME/.claude/statusline-command.sh"
  },
  "hooks": {
    "PermissionRequest": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "'HOME/.local/bin/mask' agent-ask",
            "timeout": 600
          }
        ]
      }
    ]
  },
  "nota": "café \/ ñ"
}
"#;

    /// Una casa de mentiras en una carpeta temporal: su `.claude/settings.json` y, con `plugin`, el plugin `tsuba` en
    /// `paneles/`. Nunca la casa de quien corre la prueba.
    struct Casa {
        dir: PathBuf,
        p: Permisos,
    }

    fn casa(name: &str, settings: Option<&str>) -> Casa {
        let dir = scratch(&format!("permisos-{name}"));
        let mut p = Permisos::nueva(
            dir.join(".claude"),
            None,
            Some(dir.clone()),
            dir.join("estado/agentes/respaldos"),
        );
        p.paneles = Some(dir.join("Tsuba.app/Contents/Resources/paneles"));
        let casa = Casa { dir, p };
        fs::create_dir_all(casa.dir.join(".claude")).unwrap();
        if let Some(text) = settings {
            fs::write(&casa.p.settings, casa.con_su_casa(text)).unwrap();
        }
        casa
    }

    impl Drop for Casa {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    impl Casa {
        fn con_su_casa(&self, text: &str) -> String {
            text.replace("HOME", self.dir.to_str().unwrap())
        }

        fn texto(&self) -> String {
            fs::read_to_string(&self.p.settings).unwrap()
        }

        /// La copia de antes, en `~/.local/bin`.
        fn fija(&self) -> PathBuf {
            self.dir.join(".local/bin/tsuba-agentes")
        }

        /// Lo que dejaba «Instalar» de un Tsuba de antes, con la copia de `~/.local/bin`, y esa copia.
        fn instalado(&self) {
            let fija = self.fija();
            fs::create_dir_all(fija.parent().unwrap()).unwrap();
            fs::write(&fija, "viejo").unwrap();
            fs::set_permissions(&fija, fs::Permissions::from_mode(0o755)).unwrap();
            let text = fs::read_to_string(&self.p.settings).ok();
            let plan = plan_install(text.as_deref(), &fija).unwrap();
            fs::write(&self.p.settings, plan.text).unwrap();
        }

        /// Un skill de Tsuba de antes en `~/.claude/skills`.
        fn skill(&self, nombre: &str) -> PathBuf {
            let dir = self.dir.join(".claude/skills").join(nombre);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("SKILL.md"), format!("---\nname: {nombre}\n---\n")).unwrap();
            dir
        }

        fn muestra(&mut self) -> Dossier {
            self.leida(Instant::now(), "es")
        }

        /// Sin clic, leída en `ahora`.
        fn leida(&mut self, ahora: Instant, lang: &str) -> Dossier {
            let seccion = self
                .p
                .seccion(None, ahora, &Concedidas::default(), &[], lang);
            match seccion {
                Some(FromPlugin::SettingsSection { dossier, .. }) => *dossier,
                otra => panic!("{otra:?}"),
            }
        }

        fn con(
            &mut self,
            clic: Option<(&str, Instant)>,
            concedidas: &Concedidas,
        ) -> Option<Dossier> {
            let clic = clic.map(|(b, at)| (b.to_owned(), at));
            match self
                .p
                .seccion(clic.as_ref(), Instant::now(), concedidas, &[], "es")?
            {
                FromPlugin::SettingsSection { dossier, .. } => Some(*dossier),
                other => panic!("{other:?}"),
            }
        }

        /// Un clic, pasada la guarda del anterior.
        fn clic(&mut self, button: &str) -> Dossier {
            let at = Instant::now() + GUARD;
            self.con(Some((button, at)), &Concedidas::default())
                .expect("el clic cuenta")
        }
    }

    fn vivo(d: &Dossier) -> (&str, &Tone) {
        let (t, tono) = d.live.as_ref().expect("live");
        (t.as_str(), tono)
    }

    fn botones(d: &Dossier) -> Vec<&str> {
        d.buttons.iter().map(|b| b.button.as_str()).collect()
    }

    fn renglones(d: &Dossier) -> Vec<(&str, &str)> {
        let r = d.rows.iter();
        r.map(|(e, v)| (e.as_str(), v.as_str())).collect()
    }

    fn codigo(d: &Dossier) -> Vec<(&str, &Tone)> {
        d.code.iter().map(|(l, t)| (l.as_str(), t)).collect()
    }

    const CONTESTA: (&str, &Tone) = ("許 · Tsuba contesta en sus paneles", &Tone::Green);
    const QUEDA: (&str, &Tone) = ("許 · Quedó lo de antes en Claude Code", &Tone::Amber);
    const NO_QUITE: (&str, &Tone) = (
        "許 · No pude quitarlo todo: queda lo de abajo",
        &Tone::Amber,
    );

    #[test]
    fn the_sheet_offers_to_remove_the_old_setup() {
        let mut casa = casa("ofrece", Some(AJENO));
        casa.instalado();
        casa.skill("tsuba-avance");
        let instalado = casa.texto();
        let d = casa.muestra();
        assert_eq!(d.label, "許 · Permisos de los agentes");
        assert_eq!(d.status, "Claude Code · ~/.claude/settings.json");
        assert_eq!(vivo(&d), QUEDA);
        assert_eq!(botones(&d), [QUITAR_ANTES]);
        assert_eq!(d.buttons[0].text, "Quitar lo de antes");
        assert!(d.buttons[0].primary);
        assert_eq!(d.hint, "se respalda antes; fuera de Tsuba ya nada cambia");
        assert!(d.data.is_empty());
        let caja = codigo(&d);
        let tachado = |l: &str| {
            (l.starts_with("- ") && l.chars().count() <= LETRAS + 2).then_some(&Tone::Dim)
        };
        assert_eq!(
            caja[0],
            ("// esto se quita de ~/.claude/settings.json", &Tone::Dim)
        );
        assert!(
            caja[1]
                .0
                .starts_with("- \"statusLine\": \"~/.local/bin/tsuba-agentes linea")
        );
        assert!(caja[1].0.ends_with('…'));
        assert_eq!(Some(caja[1].1), tachado(caja[1].0));
        // La línea de la persona se queda, en verde.
        assert_eq!(
            caja[2..],
            [
                (r#"  "bash ~/.claude/statusline-command.sh""#, &Tone::Green),
                (
                    "- \"hooks\": pide, pregunta, contestada, 4 × dentro",
                    &Tone::Dim
                ),
                ("// y esto, a los respaldos:", &Tone::Dim),
                ("- ~/.claude/skills/tsuba-avance", &Tone::Dim),
                ("- ~/.local/bin/tsuba-agentes", &Tone::Dim),
            ]
        );
        // Los hooks de antes también son de Tsuba: contestan en Tsuba; fuera de Tsuba sí hay algo suyo.
        assert_eq!(
            renglones(&d),
            [
                ("Permisos", "en Tsuba"),
                ("Preguntas", "en Tsuba"),
                ("Línea de estado", "la lee Tsuba"),
                ("Raccoon", "también pregunta"),
            ]
        );
        // Mostrarlo no cambió nada.
        assert_eq!(casa.texto(), instalado);
        assert!(casa.fija().exists() && casa.dir.join(".claude/skills/tsuba-avance").exists());
        assert!(!casa.p.respaldos.exists());

        // En inglés.
        let d = casa.leida(Instant::now(), "en");
        assert_eq!(
            vivo(&d),
            ("許 · The old setup is still in Claude Code", &Tone::Amber)
        );
        assert_eq!(d.buttons[0].text, "Remove the old setup");
        assert_eq!(
            d.hint,
            "backed up first; nothing changes outside Tsuba anymore"
        );
        assert_eq!(d.code[0].0, "// this goes from ~/.claude/settings.json");
        assert_eq!(d.code[4].0, "// and these, to the backups:");

        // Solo los skills: sin el título del archivo.
        let mut solo = casa_sin("solo-skills");
        solo.skill("tsuba-pagina");
        let d = solo.muestra();
        assert_eq!(vivo(&d), QUEDA);
        assert_eq!(
            codigo(&d),
            [
                ("// esto va a los respaldos:", &Tone::Dim),
                ("- ~/.claude/skills/tsuba-pagina", &Tone::Dim),
            ]
        );
    }

    /// Una casa sin settings.json de antes.
    fn casa_sin(name: &str) -> Casa {
        casa(name, Some("{\n  \"model\": \"opus\"\n}\n"))
    }

    #[test]
    fn without_the_old_setup_it_answers_in_its_panes() {
        let mut casa = casa_sin("sin-antes");
        let reglas = Concedidas::de(&[
            ("Read(~/Sites/**)", "kiosko-api"),
            ("Bash(npm test:*)", "tsuba"),
        ]);
        let d = casa.con(None, &reglas).unwrap();
        assert_eq!(vivo(&d), CONTESTA);
        assert!(d.buttons.is_empty() && d.hint.is_empty() && d.code.is_empty());
        let cifra = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(
            d.data,
            [
                cifra("Espera", "10 min", "luego pregunta en la terminal"),
                cifra("«Siempre»", "2", "reglas desde que abriste Tsuba"),
            ]
        );
        assert_eq!(
            renglones(&d),
            [
                ("Permisos", "en Tsuba"),
                ("Preguntas", "en Tsuba"),
                ("Línea de estado", "la lee Tsuba"),
                ("Fuera de Tsuba", "nada de Tsuba"),
                ("«Siempre» desde que abriste Tsuba", ""),
                ("Bash(npm test:*)", "tsuba"),
                ("Read(~/Sites/**)", "kiosko-api"),
            ]
        );
        // Sin el plugin, en la terminal; y con los hooks apagados, también.
        casa.p.paneles = None;
        let d = casa.muestra();
        assert_eq!(
            vivo(&d),
            ("許 · No encuentro el plugin de Tsuba", &Tone::Amber)
        );
        assert!(d.data.is_empty());
        assert_eq!(
            renglones(&d),
            [
                ("Permisos", "en la terminal"),
                ("Preguntas", "en la terminal"),
                ("Línea de estado", "la de Claude Code"),
                ("Fuera de Tsuba", "nada de Tsuba"),
            ]
        );
        casa.p.paneles = Some(casa.dir.join("paneles"));
        fs::write(&casa.p.settings, r#"{"disableAllHooks": true}"#).unwrap();
        let d = casa.muestra();
        assert_eq!(
            vivo(&d),
            ("許 · Claude Code tiene los hooks apagados", &Tone::Amber)
        );
        assert_eq!(
            renglones(&d)[..2],
            [
                ("Permisos", "en la terminal"),
                ("Preguntas", "en la terminal")
            ]
        );
        assert!(!renglones(&d).iter().any(|(e, _)| *e == "Línea de estado"));
        // En inglés.
        fs::write(&casa.p.settings, "{}").unwrap();
        let d = casa.leida(Instant::now(), "en");
        assert_eq!(vivo(&d), ("許 · Tsuba answers in its panes", &Tone::Green));
        assert_eq!(renglones(&d)[3], ("Outside Tsuba", "nothing from Tsuba"));
        casa.p.paneles = None;
        let d = casa.leida(Instant::now(), "en");
        assert_eq!(vivo(&d), ("許 · Tsuba's plugin isn't there", &Tone::Amber));
    }

    #[test]
    fn the_click_removes_and_tells_where_it_went() {
        let mut casa = casa("quita", Some(AJENO));
        casa.instalado();
        casa.skill("tsuba-avance");
        let instalado = casa.texto();
        let d = casa.clic(QUITAR_ANTES);
        assert_eq!(
            casa.texto(),
            plan_uninstall(&instalado, Path::new("")).unwrap().text
        );
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
        assert!(!casa.fija().exists() && !casa.dir.join(".claude/skills/tsuba-avance").exists());
        // Ya no queda nada: contesta en sus paneles, sin botón, y la caja dice a dónde fue cada cosa.
        assert_eq!(vivo(&d), CONTESTA);
        assert!(d.buttons.is_empty());
        let codigo = codigo(&d);
        assert_eq!(
            codigo[..2],
            [
                ("// lo quité; quedó en los respaldos:", &Tone::Dim),
                ("~/estado/agentes/respaldos/", &Tone::Ink),
            ]
        );
        let [(copia, _), (avance, _), (agentes, _)] = codigo[2..] else {
            panic!("{codigo:?}");
        };
        assert!(
            copia.starts_with("  settings-") && copia.ends_with(".json"),
            "{copia}"
        );
        assert!(
            avance.starts_with("  antes-") && avance.ends_with("/tsuba-avance"),
            "{avance}"
        );
        assert!(
            agentes.starts_with("  antes-") && agentes.ends_with("/tsuba-agentes"),
            "{agentes}"
        );
        let copia = casa.p.respaldos.join(copia.trim());
        assert_eq!(fs::read_to_string(copia).unwrap(), instalado);
        assert!(
            casa.p
                .respaldos
                .join(avance.trim())
                .join("SKILL.md")
                .is_file()
        );
        assert_eq!(
            fs::read_to_string(casa.p.respaldos.join(agentes.trim())).unwrap(),
            "viejo"
        );
        // Con la caja, las cifras siguen y las reglas no.
        let reglas = Concedidas::de(&[("a", "x")]);
        let d = casa.con(None, &reglas).unwrap();
        assert_eq!(d.data.len(), 2);
        assert!(!renglones(&d).iter().any(|(_, v)| v.is_empty()));
        // Un segundo clic, ya sin nada, no hace nada ni dice nada.
        let d = casa.clic(QUITAR_ANTES);
        assert_eq!(vivo(&d), CONTESTA);
        assert_eq!(fs::read_dir(&casa.p.respaldos).unwrap().count(), 2);
    }

    #[test]
    fn a_double_click_removes_once() {
        let mut casa = casa("doble-clic", Some(AJENO));
        casa.instalado();
        let nada = Concedidas::default();
        let t = Instant::now();
        assert!(casa.con(Some((QUITAR_ANTES, t)), &nada).is_some());
        // Lo de antes vuelve (otra instalación vieja) mientras llega el segundo clic.
        casa.instalado();
        let otra_vez = casa.texto();
        let visto = casa.p.cambio.expect("el cambio");
        for at in [t, visto, visto + GUARD - Duration::from_millis(1)] {
            assert_eq!(casa.con(Some((QUITAR_ANTES, at)), &nada), None);
            assert_eq!(casa.texto(), otra_vez);
        }
        // Volver a leerla, como al regresar a la ventana, no le quita la guarda.
        assert_eq!(vivo(&casa.muestra()), QUEDA);
        assert_eq!(casa.con(Some((QUITAR_ANTES, visto)), &nada), None);
        assert!(
            casa.con(Some((QUITAR_ANTES, visto + GUARD)), &nada)
                .is_some()
        );
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
    }

    #[test]
    fn a_click_that_cannot_write_is_told() {
        let mut casa = casa("sin-permiso", Some(AJENO));
        casa.instalado();
        let instalado = casa.texto();
        // Donde iría la copia hay un archivo: sin copia no se escribe ni se mueve nada.
        fs::create_dir_all(casa.dir.join("estado/agentes")).unwrap();
        fs::write(&casa.p.respaldos, "").unwrap();
        let d = casa.clic(QUITAR_ANTES);
        assert_eq!(vivo(&d), NO_QUITE);
        assert_eq!(botones(&d), [QUITAR_ANTES]);
        assert_eq!(casa.texto(), instalado);
        assert!(casa.fija().exists());
        assert_eq!(casa.p.cambio, None);
        // El aviso sigue al volver a leerla dentro de la guarda, y se va después.
        let (_, visto) = casa.p.aviso.expect("el aviso");
        assert_eq!(vivo(&casa.leida(visto, "es")), NO_QUITE);
        assert_eq!(vivo(&casa.leida(visto + GUARD, "es")), QUEDA);
        // Con los respaldos en su lugar, sale.
        fs::remove_file(&casa.p.respaldos).unwrap();
        assert_eq!(vivo(&casa.clic(QUITAR_ANTES)), CONTESTA);
    }

    /// Una captura de la línea de estado de `session`, con `version`, de `pane`, escrita en `at`.
    fn captura(session: &str, version: &str, pane: Option<&str>, at: SystemTime) -> Capture {
        let json = format!(r#"{{"session_id":"{session}","version":"{version}"}}"#);
        let mut c = crate::lineas::parse(json.as_bytes()).unwrap();
        c.pane = pane.map(str::to_owned);
        c.at = at;
        c
    }

    #[test]
    fn a_session_without_its_mark_is_named() {
        let dir = scratch("sin-cargar");
        let inicios = dir.join(INICIOS);
        fs::create_dir_all(&inicios).unwrap();
        let marca = |s: &str| fs::write(inicios.join(s), "").unwrap();
        let desde = SystemTime::now() - Duration::from_secs(60);
        let luego = desde + Duration::from_secs(10);
        let antes = desde - Duration::from_secs(10);
        let panel = Some("4127-1");
        let una = |c: Capture| sin_cargar(&[c], &inicios, desde);

        // En un panel, después del arranque y sin marca: se nombra su versión.
        assert_eq!(
            una(captura("s-1", "2.1.347", panel, luego)),
            Some("2.1.347".into())
        );
        // Con su marca, cargó.
        marca("s-1");
        assert_eq!(una(captura("s-1", "2.1.347", panel, luego)), None);
        // Una de antes del arranque es de otro arranque.
        assert_eq!(una(captura("s-2", "2.1.347", panel, antes)), None);
        // Más vieja que CLAUDE_MINIMO, aunque tenga marca.
        marca("s-3");
        assert_eq!(
            una(captura("s-3", "2.1.200", panel, luego)),
            Some("2.1.200".into())
        );
        // Justo la mínima, con marca, sí.
        marca("s-4");
        assert_eq!(una(captura("s-4", "2.1.280", panel, luego)), None);
        // Fuera de un panel no cuenta.
        assert_eq!(una(captura("s-5", "2.1.347", None, luego)), None);
        // Sin versión y sin marca: se dice, sin número.
        assert_eq!(una(captura("s-6", "", panel, luego)), Some(String::new()));
        // Una versión que no se entiende no es vieja.
        marca("s-7");
        assert_eq!(una(captura("s-7", "nueva", panel, luego)), None);
        // Un enlace en lugar de la marca no es la marca.
        std::os::unix::fs::symlink(inicios.join("s-1"), inicios.join("s-8")).unwrap();
        assert_eq!(
            una(captura("s-8", "2.1.347", panel, luego)),
            Some("2.1.347".into())
        );
        // Con varias, la más reciente; sin ninguna, nada.
        let varias = [
            captura("s-9", "2.1.100", panel, luego + Duration::from_secs(5)),
            captura("s-1", "2.1.347", panel, luego + Duration::from_secs(9)),
            captura("s-10", "2.1.300", panel, luego + Duration::from_secs(1)),
        ];
        assert_eq!(sin_cargar(&varias, &inicios, desde), Some("2.1.100".into()));
        assert_eq!(sin_cargar(&[], &inicios, desde), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_session_just_seen_waits() {
        let t0 = Instant::now();
        let s = |n| Duration::from_secs(n);
        let ahora = SystemTime::now();
        let mut vistas = Vistas::default();
        let sesiones = |v: &Vistas, at| -> Vec<String> {
            v.para_la_hoja(at).into_iter().map(|c| c.session).collect()
        };
        // Recién vista, su `inicio` pudo no haber marcado todavía: no cuenta hasta RECIEN.
        vistas.vista(&captura("s-1", "2.1.347", Some("4127-1"), ahora), t0);
        assert!(sesiones(&vistas, t0).is_empty());
        assert!(sesiones(&vistas, t0 + RECIEN - Duration::from_millis(1)).is_empty());
        assert_eq!(sesiones(&vistas, t0 + RECIEN), ["s-1"]);
        // Otra captura de la misma sesión no vuelve a empezar la cuenta, y queda la más nueva.
        let nueva = captura("s-1", "2.1.348", Some("4127-1"), ahora + s(1));
        vistas.vista(&nueva, t0 + s(6));
        assert_eq!(vistas.para_la_hoja(t0 + s(6)), std::slice::from_ref(&nueva));
        // Una más vieja no la cambia.
        vistas.vista(&captura("s-1", "2.1.200", Some("4127-1"), ahora), t0 + s(7));
        assert_eq!(vistas.para_la_hoja(t0 + s(7)), [nueva]);
        // Otra sesión en el mismo panel vuelve a empezar.
        vistas.vista(
            &captura("s-2", "2.1.347", Some("4127-1"), ahora + s(2)),
            t0 + s(8),
        );
        assert!(sesiones(&vistas, t0 + s(9)).is_empty());
        assert_eq!(sesiones(&vistas, t0 + s(8) + RECIEN), ["s-2"]);
        // Sin panel no se guarda; otro panel va aparte.
        vistas.vista(&captura("s-3", "2.1.347", None, ahora), t0);
        vistas.vista(&captura("s-4", "2.1.347", Some("4127-2"), ahora), t0);
        assert_eq!(sesiones(&vistas, t0 + s(20)), ["s-2", "s-4"]);
        // Cerrado el panel, lo suyo se va.
        vistas.cerrado("4127-1");
        assert_eq!(sesiones(&vistas, t0 + s(20)), ["s-4"]);
    }

    #[test]
    fn the_sheet_says_it_in_amber() {
        let mut casa = casa_sin("dice-sin-cargar");
        let reglas = Concedidas::default();
        // Sin sesiones, ni el renglón ni su nota.
        let d = casa.con(None, &reglas).unwrap();
        assert!(d.notes.is_empty(), "{:?}", d.notes);
        assert!(
            !renglones(&d)
                .iter()
                .any(|(e, _)| e.starts_with("Claude Code"))
        );

        // Una sesión de un panel sin la marca de `inicio`.
        let inicios = casa.dir.join("estado").join(INICIOS);
        casa.p.inicios = Some(inicios.clone());
        casa.p.desde = SystemTime::now() - Duration::from_secs(60);
        let sesiones = [captura("s-1", "2.1.347", Some("4127-1"), SystemTime::now())];
        let leida = |casa: &mut Casa, lang| {
            let s = casa
                .p
                .seccion(None, Instant::now(), &reglas, &sesiones, lang);
            match s {
                Some(FromPlugin::SettingsSection { dossier, .. }) => *dossier,
                otra => panic!("{otra:?}"),
            }
        };
        for (lang, valor, nota, contesta) in [
            (
                "es",
                "no cargó lo de Tsuba",
                "corre claude update, o abre el panel de nuevo",
                CONTESTA,
            ),
            (
                "en",
                "didn't load Tsuba",
                "run claude update, or open the pane again",
                ("許 · Tsuba answers in its panes", &Tone::Green),
            ),
        ] {
            let d = leida(&mut casa, lang);
            let filas = renglones(&d);
            let i = filas
                .iter()
                .position(|r| *r == ("Claude Code 2.1.347", valor))
                .unwrap_or_else(|| panic!("{lang}: {filas:?}"));
            assert_eq!(d.notes, [(i, nota.to_owned(), Tone::Amber)], "{lang}");
            // La hoja contesta en sus paneles; el aviso ocupa el lugar de «Fuera de Tsuba».
            assert_eq!(vivo(&d), contesta);
            assert_eq!(filas.len(), 4, "{lang}: {filas:?}");
        }
        // Con su marca, se va.
        fs::create_dir_all(&inicios).unwrap();
        fs::write(inicios.join("s-1"), "").unwrap();
        let d = leida(&mut casa, "es");
        assert!(d.notes.is_empty(), "{:?}", d.notes);
        assert!(
            !renglones(&d)
                .iter()
                .any(|(e, _)| e.starts_with("Claude Code"))
        );
        // Sin versión, solo «Claude Code».
        let hay = Hay {
            sin_cargar: Some(String::new()),
            ..casa.p.hay(&[])
        };
        let d = dossier_permisos(&hay, None, &reglas, None, "es");
        assert!(
            renglones(&d).contains(&("Claude Code", "no cargó lo de Tsuba")),
            "{:?}",
            d.rows
        );
        // Sin el plugin en esta build, los paneles no lo cargan: lo dice el aviso de arriba, no este renglón.
        let hay = Hay {
            plugin: false,
            sin_cargar: Some("2.1.347".into()),
            ..casa.p.hay(&[])
        };
        let d = dossier_permisos(&hay, None, &reglas, None, "es");
        assert!(
            !renglones(&d)
                .iter()
                .any(|(e, _)| e.starts_with("Claude Code"))
        );
        // Justo tras «Quitar lo de antes», con la caja de lo quitado y Raccoon: la nota de Raccoon no cabe y queda solo
        // su ámbar; la del aviso, entera.
        let hay = Hay {
            quitado: vec!["settings-2026-12-16-101010.json".into()],
            raccoon: true,
            sin_cargar: Some("2.1.347".into()),
            ..casa.p.hay(&[])
        };
        let d = dossier_permisos(&hay, None, &reglas, None, "es");
        assert!(!d.code.is_empty());
        assert_eq!(
            renglones(&d),
            [
                ("Permisos", "en Tsuba"),
                ("Preguntas", "en Tsuba"),
                ("Línea de estado", "la lee Tsuba"),
                ("Claude Code 2.1.347", "no cargó lo de Tsuba"),
                ("Raccoon", "también pregunta"),
            ]
        );
        let nota = "corre claude update, o abre el panel de nuevo";
        assert_eq!(
            d.notes,
            [
                (3, nota.to_owned(), Tone::Amber),
                (4, String::new(), Tone::Amber)
            ]
        );
        // Sin el aviso, la nota de Raccoon y «Fuera de Tsuba» vuelven.
        let d = dossier_permisos(
            &Hay {
                sin_cargar: None,
                ..hay
            },
            None,
            &reglas,
            None,
            "es",
        );
        assert_eq!(
            d.notes[0].1,
            "Si los dos preguntan, contesta en cualquiera."
        );
        assert_eq!(
            renglones(&d).last(),
            Some(&("Fuera de Tsuba", "nada de Tsuba"))
        );
        // Con lo de antes, esa sesión lo tiene, y la caja no deja lugar: se dirá cuando se quite.
        casa.instalado();
        let hay = Hay {
            sin_cargar: Some("2.1.347".into()),
            ..casa.p.hay(&[])
        };
        let d = dossier_permisos(&hay, None, &reglas, None, "es");
        assert_eq!(vivo(&d), QUEDA);
        assert!(
            !renglones(&d)
                .iter()
                .any(|(e, _)| e.starts_with("Claude Code"))
        );
    }

    #[test]
    fn a_status_line_they_changed_is_told() {
        let mut casa = casa("linea-suya", Some(AJENO));
        casa.instalado();
        let mut todo: Value = serde_json::from_str(&casa.texto()).unwrap();
        let linea = format!("{} | cat", todo["statusLine"]["command"].as_str().unwrap());
        todo["statusLine"]["command"] = linea.clone().into();
        fs::write(&casa.p.settings, todo.to_string()).unwrap();
        // La caja no la tacha.
        let d = casa.muestra();
        assert!(
            !d.code.iter().any(|(l, _)| l.contains("statusLine")),
            "{:?}",
            d.code
        );
        let d = casa.clic(QUITAR_ANTES);
        assert_eq!(
            vivo(&d),
            (
                "許 · Quité lo demás; la línea de estado la cambiaste tú",
                &Tone::Amber
            )
        );
        let quedo: Value = serde_json::from_str(&casa.texto()).unwrap();
        assert_eq!(quedo["statusLine"]["command"], linea);
        assert!(!casa.texto().contains("tsuba-agentes pide"));
        // La línea editada llama a la copia de ~/.local/bin: se queda en su lugar, y la caja lo dice.
        assert_eq!(fs::read_to_string(casa.fija()).unwrap(), "viejo");
        let queda = (
            "// ~/.local/bin/tsuba-agentes se queda: la llama la línea de estado",
            &Tone::Dim,
        );
        assert_eq!(codigo(&d).last(), Some(&queda));
        assert!(
            !codigo(&d)
                .iter()
                .any(|(l, _)| l.ends_with("/tsuba-agentes") && l.contains("antes-"))
        );
        // Ya no hay nada que quitar, pero fuera de Tsuba algo suyo sigue: no se dice «nada de Tsuba».
        let d = casa.leida(Instant::now() + GUARD, "es");
        assert_eq!(vivo(&d), CONTESTA);
        assert!(d.buttons.is_empty());
        // La caja sigue diciendo a dónde fue lo que sí se quitó, y al final, la copia que se queda.
        assert_eq!(codigo(&d)[0].0, "// lo quité; quedó en los respaldos:");
        assert_eq!(codigo(&d).last(), Some(&queda));
        assert!(!renglones(&d).iter().any(|(e, _)| *e == "Fuera de Tsuba"));
    }

    #[test]
    fn a_half_done_click_says_what_it_did() {
        let mut casa = casa("a-medias", Some(AJENO));
        casa.instalado();
        casa.skill("tsuba-avance");
        let instalado = casa.texto();
        // La copia no se puede mover: su carpeta no deja escribir.
        let bin = casa.fija().parent().unwrap().to_path_buf();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).unwrap();
        let d = casa.clic(QUITAR_ANTES);
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(vivo(&d), NO_QUITE);
        assert_eq!(botones(&d), [QUITAR_ANTES]);
        // Lo que sí quitó: el settings.json, con su respaldo, y el skill.
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
        assert!(!casa.dir.join(".claude/skills/tsuba-avance").exists());
        assert!(casa.fija().is_file());
        // La caja: lo que queda por quitar, y dónde quedó lo que sí se quitó.
        let caja = codigo(&d);
        assert_eq!(
            caja[..4],
            [
                ("// esto va a los respaldos:", &Tone::Dim),
                ("- ~/.local/bin/tsuba-agentes", &Tone::Dim),
                ("// lo que sí quité quedó en los respaldos:", &Tone::Dim),
                ("~/estado/agentes/respaldos/", &Tone::Ink),
            ]
        );
        let [(respaldo, _), (skill, _)] = caja[4..] else {
            panic!("{caja:?}");
        };
        assert!(respaldo.starts_with("  settings-"), "{respaldo}");
        assert!(
            skill.starts_with("  antes-") && skill.ends_with("/tsuba-avance"),
            "{skill}"
        );
        let respaldo = casa.p.respaldos.join(respaldo.trim());
        assert_eq!(fs::read_to_string(respaldo).unwrap(), instalado);
        // Cambió algo: la guarda empezó.
        assert!(casa.p.cambio.is_some());
        // Con permiso, el segundo clic quita lo que faltaba.
        let d = casa.clic(QUITAR_ANTES);
        assert_eq!(vivo(&d), CONTESTA);
        assert!(!casa.fija().exists());
    }

    #[test]
    fn odd_settings_never_break_the_section() {
        // Lo que Tsuba no sabe leer: si nombra a tsuba-agentes, lo dice; si no, no es asunto suyo.
        for (i, (raro, ajeno)) in [
            ("{\n  \"model\": tru\n}\n", false),
            ("", false),
            ("[1]", false),
            ("{\"x\": \"tsuba-agentes pide\", tru}", true),
        ]
        .iter()
        .enumerate()
        {
            let mut casa = casa(&format!("raro-{i}"), Some(raro));
            let d = casa.muestra();
            let esperado = if *ajeno {
                ("許 · Tsuba no puede cambiar este archivo", &Tone::Amber)
            } else {
                CONTESTA
            };
            assert_eq!(vivo(&d), esperado, "{raro}");
            assert!(d.buttons.is_empty() && d.code.is_empty());
            assert_eq!(
                renglones(&d).iter().any(|(e, _)| *e == "Fuera de Tsuba"),
                !ajeno
            );
            casa.clic(QUITAR_ANTES);
            assert_eq!(casa.texto(), *raro);
            assert!(!casa.p.respaldos.exists());
        }
        // Un enlace roto se queda como está; los skills de antes, igual se ofrecen.
        let mut roto = casa("raro-enlace", None);
        symlink(roto.dir.join("no-existe.json"), &roto.p.settings).unwrap();
        roto.skill("tsuba-taisho");
        assert_eq!(vivo(&roto.muestra()), QUEDA);
        roto.clic(QUITAR_ANTES);
        assert!(fs::symlink_metadata(&roto.p.settings).unwrap().is_symlink());
        assert!(!roto.dir.join(".claude/skills/tsuba-taisho").exists());
        // Un settings.json enlazado (dotfiles): se cambia el archivo y el enlace se queda.
        let mut enlace = casa("enlace", Some(AJENO));
        enlace.instalado();
        let real = enlace.dir.join("dotfiles.json");
        fs::rename(&enlace.p.settings, &real).unwrap();
        symlink(&real, &enlace.p.settings).unwrap();
        enlace.clic(QUITAR_ANTES);
        assert_eq!(fs::read_link(&enlace.p.settings).unwrap(), real);
        assert_eq!(enlace.texto(), enlace.con_su_casa(AJENO));
    }

    /// Las secciones más altas, como las manda el plugin, en los dos idiomas.
    fn casos() -> String {
        let home = Path::new("/Users/ana");
        let fija = home.join(".local/bin/tsuba-agentes");
        let larga = format!("bash -c '{}'", "printf hola; ".repeat(40));
        let con_larga = AJENO.replace("bash HOME/.claude/statusline-command.sh", &larga);
        let instalado = plan_install(Some(&con_larga), &fija).unwrap().text;
        let plan = || plan_uninstall(&instalado, &fija).ok();
        let skills = || {
            ["tsuba-taisho", "tsuba-avance", "tsuba-pagina"]
                .map(|s| home.join(".claude/skills").join(s))
        };
        let nada = || Antes {
            settings: None,
            skills: Vec::new(),
            copia: None,
            copia_queda: None,
        };
        let todo = || Antes {
            settings: plan(),
            skills: skills().to_vec(),
            copia: Some(fija.clone()),
            copia_queda: None,
        };
        let hay = |antes| Hay {
            archivo: "~/.claude/settings.json".into(),
            plugin: true,
            antes,
            ajeno: false,
            raccoon: true,
            apagados: false,
            respaldos: "~/.local/state/tsuba/agentes/respaldos/".into(),
            quitado: Vec::new(),
            a_medias: Vec::new(),
            sin_cargar: None,
        };
        // Quitado el hook, se queda una línea que alguien editó.
        let mut editada: Value = serde_json::from_str(&instalado).unwrap();
        let de_tsuba = line_command(fija.to_str().unwrap(), Some(&larga));
        editada["statusLine"]["command"] = format!("{de_tsuba} | cat").into();
        let editada = plan_uninstall(&editada.to_string(), &fija).ok();
        let cinco = Concedidas::de(&[("Bash(npm test:*)", "tsuba"); 5]);
        let quitado = [
            "settings-2026-12-16-101010.json",
            "antes-2026-12-16-101010/tsuba-taisho",
            "antes-2026-12-16-101010/tsuba-avance",
            "antes-2026-12-16-101010/tsuba-pagina",
            "antes-2026-12-16-101010/tsuba-agentes",
        ];
        // Un hook que Tsuba no reconoce llama a la copia: se queda.
        let se_queda = || Antes {
            copia: None,
            copia_queda: Some((fija.clone(), Llama::Hook("PermissionRequest".into()))),
            ..todo()
        };
        let a_medias = Hay {
            quitado: quitado[..2].iter().map(|q| (*q).to_owned()).collect(),
            a_medias: vec!["~/.claude/skills/tsuba-taisho".into()],
            ..hay(Antes {
                settings: None,
                skills: skills()[1..].to_vec(),
                ..todo()
            })
        };
        let casos = [
            (hay(nada()), None),
            // Con las reglas «Siempre» y una sesión que no cargó el plugin.
            (
                Hay {
                    sin_cargar: Some("2.1.347".into()),
                    ..hay(nada())
                },
                None,
            ),
            (hay(todo()), None),
            (hay(todo()), Some(NO_PUDE)),
            (
                Hay {
                    plugin: false,
                    ..hay(todo())
                },
                None,
            ),
            (
                hay(Antes {
                    settings: editada,
                    ..todo()
                }),
                None,
            ),
            (
                hay(Antes {
                    settings: None,
                    ..todo()
                }),
                None,
            ),
            (
                Hay {
                    quitado: quitado.map(String::from).to_vec(),
                    ..hay(nada())
                },
                None,
            ),
            (
                Hay {
                    quitado: quitado.map(String::from).to_vec(),
                    ..hay(nada())
                },
                Some(QUEDA_LINEA),
            ),
            // Justo tras «Quitar lo de antes», con un panel de antes sin la marca: la caja de lo quitado y el aviso, sin
            // «Fuera de Tsuba». Lo que se ve al instalar.
            (
                Hay {
                    quitado: quitado.map(String::from).to_vec(),
                    sin_cargar: Some("2.1.347".into()),
                    ..hay(nada())
                },
                None,
            ),
            (
                Hay {
                    plugin: false,
                    ..hay(nada())
                },
                None,
            ),
            (
                Hay {
                    apagados: true,
                    raccoon: false,
                    ..hay(nada())
                },
                None,
            ),
            (
                Hay {
                    ajeno: true,
                    ..hay(nada())
                },
                None,
            ),
            (hay(se_queda()), None),
            (a_medias, Some(NO_PUDE)),
            (
                hay(Antes {
                    settings: None,
                    skills: Vec::new(),
                    ..se_queda()
                }),
                None,
            ),
        ];
        let mut out = String::new();
        for (hay, aviso) in &casos {
            for lang in ["es", "en"] {
                let d = dossier_permisos(hay, *aviso, &cinco, Some(home), lang);
                out.push_str(&encode(&seccion(d, lang)));
            }
        }
        out
    }

    /// La app mide estos casos en su ventana más chica, de 900 × 620 (`permissions_fit_at_620`), sin depender de este
    /// crate: lee el archivo. Con `TSUBA_CASOS=1` se escribe otra vez, tras un cambio a propósito.
    #[test]
    fn the_tall_cases_are_the_ones_the_app_measures() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ajustes-permisos.jsonl");
        let casos = casos();
        if std::env::var_os("TSUBA_CASOS").is_some() {
            fs::write(&path, &casos).unwrap();
        }
        let medidos = fs::read_to_string(&path).unwrap();
        assert!(casos == medidos, "corre esta prueba con TSUBA_CASOS=1");
    }

    #[test]
    fn the_box_fits_and_cuts_only_long_lines() {
        let mut cortadas = 0;
        for caso in casos().lines() {
            let FromPlugin::SettingsSection { dossier, .. } = tsuba_plugin::decode(caso).unwrap()
            else {
                panic!("{caso}");
            };
            let total: usize = dossier
                .code
                .iter()
                .map(|(l, _)| ocupa(l.strip_prefix("- ").unwrap_or(l)))
                .sum();
            assert!(total <= RENGLONES, "{:?}", dossier.code);
            // Cada renglón en uno solo, salvo el de la copia que se queda; lo que se corta es la línea de estado, con
            // su principio.
            for (l, _) in &dossier.code {
                let copia = l.starts_with("// ~/.local/bin/tsuba-agentes ");
                assert!(
                    copia || ocupa(l.strip_prefix("- ").unwrap_or(l)) == 1,
                    "{l}"
                );
                if l.ends_with('…') {
                    cortadas += 1;
                    assert!(
                        l.starts_with("- \"statusLine\": \"~/.local/bin/tsuba-agentes linea")
                            || l.starts_with("  \"bash -c 'printf"),
                        "{l}"
                    );
                }
            }
        }
        assert!(cortadas > 0);
    }

    #[test]
    fn the_box_says_who_keeps_the_copy_and_what_was_left_half_there() {
        let cajas: Vec<Dossier> = casos()
            .lines()
            .filter_map(|caso| match tsuba_plugin::decode(caso).unwrap() {
                FromPlugin::SettingsSection { dossier, .. } => Some(*dossier),
                _ => None,
            })
            .collect();
        let hay = |linea: &str, tono: Tone| {
            let caja = cajas
                .iter()
                .find(|d| d.code.iter().any(|(l, _)| l == linea));
            assert_eq!(
                caja.and_then(|d| d.code.iter().find(|(l, _)| l == linea))
                    .map(|(_, t)| t),
                Some(&tono),
                "{linea}"
            );
            caja.unwrap().clone()
        };
        let d = hay(
            "// ~/.local/bin/tsuba-agentes se queda: la llama un hook PermissionRequest",
            Tone::Dim,
        );
        // Con todo lo de antes no cabría: la línea de estado que se queda, en verde, se va.
        assert!(
            !d.code.iter().any(|(_, t)| *t == Tone::Green),
            "{:?}",
            d.code
        );
        // La nota del botón no dice que fuera de Tsuba ya nada cambia: la copia sigue.
        assert_eq!(
            d.hint,
            "se respalda antes; la copia sigue mientras la llamen"
        );
        let en = hay(
            "// ~/.local/bin/tsuba-agentes stays: a PermissionRequest hook calls it",
            Tone::Dim,
        );
        assert_eq!(en.hint, "backed up first; the copy stays while it's called");
        // Sin la copia que se queda, la de siempre.
        let todo = hay("- ~/.local/bin/tsuba-agentes", Tone::Dim);
        assert_eq!(
            todo.hint,
            "se respalda antes; fuera de Tsuba ya nada cambia"
        );
        hay(
            "// quedó a medias: ~/.claude/skills/tsuba-taisho",
            Tone::Amber,
        );
        hay("// partly left: ~/.claude/skills/tsuba-taisho", Tone::Amber);
    }
}
