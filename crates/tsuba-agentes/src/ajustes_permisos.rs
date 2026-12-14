//! La sección Agentes de la ventana de ajustes: si Tsuba contesta los permisos y las preguntas de Claude Code, dos
//! botones que hacen lo mismo que `tsuba-agentes instalar` y `desinstalar` (instalar.rs) en su `settings.json`, y uno
//! que copia el comando que la sección pida correr.
//!
//! El archivo se lee cada vez que la sección se muestra o se vuelve a su ventana, y otra vez en cada clic: el cambio se
//! hace sobre lo que dice en ese momento. Todo corre en el hilo de los ajustes (main.rs). Nada del archivo ni de las
//! reglas va a un registro.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::Value;
use tsuba_plugin::{Button, ButtonId, Dossier, FromPlugin, Tone};

use crate::ajustes::con_casa;
use crate::idioma;
use crate::instalar::{self, Plan};
use crate::permisos::{Concedidas, GUARD, raccoon_asks};
use crate::transcripcion::cut;

/// El id de la sección, y sus botones.
pub const ID: &str = "agentes";
pub const INSTALAR: &str = "instalar";
pub const QUITAR: &str = "quitar";
pub const COPIAR: &str = "copiar";

/// Lo que la ventana de ajustes enseña sin cortar aun en una pantalla chica, de 900 × 620 (`permissions_fit_at_620`,
/// en la app): las letras de un renglón de la caja de código, los renglones de un cambio, y las reglas «Siempre».
const LETRAS: usize = 49;
const RENGLONES: usize = 12;
/// De esos, los que puede ocupar la línea de estado, antes y después: con más, una sección con todos sus renglones y
/// una nota no cabe.
const PARA_LINEA: usize = 7;
const SIEMPRE: usize = 4;

/// El hook de Tsuba en el `settings.json` de Claude Code.
pub enum EstadoHook {
    /// El hook está, y la línea de estado pasa por Tsuba (o es una que Tsuba no sabe cambiar).
    Instalado,
    /// Lo que falta, y si el hook ya está.
    SinInstalar { plan: Plan, hook: bool },
    /// Tsuba no puede poner el hook sola: JSON inválido, `hooks` que no es un objeto, un enlace roto.
    Ajeno,
}

/// Lo que dice el `settings.json`, y lo que hay en el disco.
pub struct Hay {
    pub estado: EstadoHook,
    /// El `settings.json`, para mostrarlo.
    pub archivo: String,
    /// El tsuba-agentes que escribe «Instalar», y si se puede borrar sin que nadie desinstale.
    pub ruta: PathBuf,
    pub fragil: bool,
    /// El programa del hook, si ya no está.
    pub falta: Option<String>,
    /// El comando que pone al día el programa del hook, si es una copia más vieja que este tsuba-agentes.
    pub vieja: Option<String>,
    /// La línea de estado pasa por Tsuba.
    pub linea: bool,
    /// El hook de las preguntas de Tsuba está.
    pub preguntas: bool,
    pub raccoon: bool,
    /// Los segundos que Claude Code espera la respuesta.
    pub espera: u64,
    /// El hook está, pero Claude Code tiene todos apagados (`disableAllHooks`).
    pub apagados: bool,
}

/// De dónde lee y a dónde escribe la sección.
pub struct Permisos {
    /// El `settings.json` de Claude Code, sin resolver enlaces.
    pub settings: PathBuf,
    /// Este tsuba-agentes.
    pub me: PathBuf,
    pub home: Option<PathBuf>,
    /// La carpeta de las copias de `instalar::apply`.
    pub respaldos: PathBuf,
    /// Cuándo quedó lista la sección del último cambio.
    pub cambio: Option<Instant>,
    /// El aviso del último clic, y cuándo quedó lista su sección.
    pub aviso: Option<(&'static str, Instant)>,
}

/// Los avisos de un clic, como claves del catálogo.
const CAMBIO: &str = "hook-cambio";
const NO_PUDE: &str = "hook-no-pude";
const QUEDA_LINEA: &str = "queda-linea";

impl Permisos {
    /// La sección con lo que hay en `ahora`; con `clic`, después de hacer lo suyo. El de «Copiar» contesta solo con el
    /// comando. `None`: ese clic no cuenta, porque un botón toma el lugar del otro y el segundo de un doble clic
    /// desharía el cambio (K4).
    pub fn seccion(
        &mut self,
        clic: Option<&(ButtonId, Instant)>,
        ahora: Instant,
        concedidas: &Concedidas,
        lang: &str,
    ) -> Option<FromPlugin> {
        let home = self.home.as_deref();
        let (cambio, aviso) = match clic {
            Some((_, at))
                if self
                    .cambio
                    .is_some_and(|c| at.saturating_duration_since(c) < GUARD) =>
            {
                return None;
            }
            Some((boton, _)) if boton == COPIAR => match comando(&self.hay(), home) {
                Some(text) => return Some(FromPlugin::Copy { text }),
                // Ya no hace falta: la sección lo dice.
                None => (false, None),
            },
            Some((boton, _)) => self.hace(boton),
            // El clic que le da el foco a la ventana llega antes que el foco, que la vuelve a leer: su aviso se queda.
            None => {
                let aviso = self.aviso;
                let reciente = aviso.filter(|(_, at)| ahora.saturating_duration_since(*at) < GUARD);
                (false, reciente.map(|(a, _)| a))
            }
        };
        let d = dossier_permisos(&self.hay(), aviso, concedidas, home, lang);
        if cambio {
            self.cambio = Some(Instant::now());
        }
        if clic.is_some() {
            self.aviso = aviso.map(|a| (a, Instant::now()));
        }
        Some(seccion(d, lang))
    }

    /// Lo que hace `boton` en el archivo como está ahora: si cambió algo, y el aviso de por qué no o de lo que dejó.
    /// Sin cambio ni aviso solo cuando la sección que sigue ya lo dice: un archivo que no se puede leer, o un «Instalar»
    /// en uno `Ajeno` o ya instalado.
    fn hace(&self, boton: &str) -> (bool, Option<&'static str>) {
        let Ok((path, old)) = instalar::resolve(&self.settings) else {
            return (false, None);
        };
        let plan = if boton == INSTALAR {
            let (ruta, _) = ruta(&self.me, self.home.as_deref());
            match estado(old.as_deref(), &ruta) {
                EstadoHook::SinInstalar { plan, .. } => plan,
                _ => return (false, None),
            }
        } else {
            let plan = match &old {
                Some(text) => instalar::plan_uninstall(text, &self.me),
                None => return (false, Some(CAMBIO)),
            };
            match plan {
                Ok(plan) if instalar::present(&plan.before).1.is_none() => {
                    return (false, Some(CAMBIO));
                }
                Ok(plan) => plan,
                // Puede pasar con el hook a la vista (una clave repetida). El error trae un pedazo del archivo: no se
                // registra.
                Err(_) => return (false, Some(NO_PUDE)),
            }
        };
        match instalar::apply(&path, old.as_deref(), &plan.text, &self.respaldos) {
            // `desinstalar` no toca una línea de estado que alguien editó.
            Ok(_) if boton == QUITAR && instalar::present(&plan.after).0.is_some() => {
                (true, Some(QUEDA_LINEA))
            }
            Ok(_) => (true, None),
            Err(err) => {
                eprintln!("agentes: no pude cambiar {}: {err}", path.display());
                (false, Some(NO_PUDE))
            }
        }
    }

    fn hay(&self) -> Hay {
        let home = self.home.as_deref();
        let (ruta, fragil) = ruta(&self.me, home);
        let (estado, text) = match instalar::resolve(&self.settings) {
            Ok((_, text)) => (estado(text.as_deref(), &ruta), text.unwrap_or_default()),
            Err(_) => (EstadoHook::Ajeno, String::new()),
        };
        let dice: Value = serde_json::from_str(&text).unwrap_or_default();
        let (linea, hook, preguntas, _) = instalar::present(&dice);
        // Apaga también la línea de estado y el hook de Raccoon.
        let apagados = dice.get("disableAllHooks") == Some(&Value::Bool(true));
        // El programa del hook; uno que la shell busca en el PATH no se revisa.
        let copia = hook
            .as_ref()
            .map(|h| match (h.strip_prefix("~/"), home) {
                (Some(resto), Some(home)) => home.join(resto),
                _ => PathBuf::from(h),
            })
            .filter(|p| p.is_absolute());
        let no_esta =
            |p: &&PathBuf| fs::metadata(p).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
        Hay {
            estado,
            archivo: con_casa(&self.settings, home),
            falta: copia.as_ref().filter(no_esta).map(|p| con_casa(p, home)),
            vieja: copia
                .filter(|p| mas_vieja(p, &self.me))
                .map(|p| actualiza(&self.me, &p, home)),
            linea: linea.is_some(),
            preguntas: preguntas.is_some(),
            raccoon: raccoon_asks(&text) && !apagados,
            espera: instalar::waits(&dice),
            apagados: apagados && hook.is_some(),
            ruta,
            fragil,
        }
    }
}

/// Qué tsuba-agentes escribe «Instalar», y si es frágil (K8): `me`, o la copia fija de `~/.local/bin` si `me` se puede
/// borrar (`instalar::fragile`) y esa existe.
fn ruta(me: &Path, home: Option<&Path>) -> (PathBuf, bool) {
    if instalar::fragile(me).is_none() {
        return (me.to_path_buf(), false);
    }
    let ejecutable = |p: &PathBuf| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    match home.map(|h| h.join(".local/bin/tsuba-agentes")) {
        Some(fija) if ejecutable(&fija) => (fija, false),
        _ => (me.to_path_buf(), true),
    }
}

/// Lo que dice un `settings.json` (`None`: no existe), y lo que le falta si se instala con `ruta`.
fn estado(text: Option<&str>, ruta: &Path) -> EstadoHook {
    let Ok(plan) = instalar::plan_install(text, ruta) else {
        return EstadoHook::Ajeno;
    };
    let hook = |v: &Value| instalar::present(v).1.is_some();
    match (hook(&plan.before), hook(&plan.after)) {
        (_, false) => EstadoHook::Ajeno,
        (true, _) if plan.changes.is_empty() => EstadoHook::Instalado,
        (hook, _) => EstadoHook::SinInstalar { plan, hook },
    }
}

/// Si `copia` es otro programa que `me`, y de antes. Se compara el contenido porque reinstalar el mismo cambia la fecha.
fn mas_vieja(copia: &Path, me: &Path) -> bool {
    let fecha = |p| fs::metadata(p).and_then(|m| m.modified());
    matches!((fecha(copia), fecha(me)), (Ok(copia), Ok(me)) if copia < me)
        && matches!((fs::read(copia), fs::read(me)), (Ok(copia), Ok(me)) if copia != me)
}

/// El comando que pone `me` en lugar de `copia`. `install` deja un archivo nuevo: `cp` escribiría encima de un programa
/// que puede estar corriendo.
fn actualiza(me: &Path, copia: &Path, home: Option<&Path>) -> String {
    let [me, copia] = [me, copia].map(|p| en_la_shell(p, home));
    format!("install -m 755 {me} {copia}")
}

/// `path` para copiarla en la shell: con `~`, o entera entre comillas si las necesita (ahí `~` no vale).
fn en_la_shell(path: &Path, home: Option<&Path>) -> String {
    let entera = path.display().to_string();
    match instalar::word(&entera) {
        palabra if palabra == entera => con_casa(path, home),
        citada => citada,
    }
}

/// El comando que la sección pide correr, si pide uno: el que pone al día la copia vieja, o el que dice por qué Tsuba
/// no puede cambiar el archivo.
fn comando(hay: &Hay, home: Option<&Path>) -> Option<String> {
    match hay.estado {
        EstadoHook::Instalado => hay.vieja.clone(),
        EstadoHook::Ajeno if hay.falta.is_none() => {
            Some(format!("{} instalar", en_la_shell(&hay.ruta, home)))
        }
        _ => None,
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
    // Con el programa del hook perdido solo queda quitarlo, esté o no la línea.
    let falta = hay.falta.as_ref();
    let instalado = matches!(hay.estado, EstadoHook::Instalado);
    let contesta = falta.is_none()
        && !hay.apagados
        && (instalado || matches!(hay.estado, EstadoHook::SinInstalar { hook: true, .. }));
    let (vivo, tono) = match (aviso, &hay.estado) {
        (Some(aviso), _) => (aviso, Tone::Amber),
        _ if falta.is_some() => ("hook-falta", Tone::Amber),
        _ if hay.apagados => ("hooks-apagados", Tone::Amber),
        (_, EstadoHook::Ajeno) => ("ajeno", Tone::Amber),
        _ if contesta => ("contesta", Tone::Green),
        _ => ("se-contestan", Tone::Dim),
    };
    let boton = |id: &'static str| Button {
        text: t(id),
        icon: String::new(),
        button: id.into(),
        primary: id == INSTALAR,
        off: None,
        menu: Vec::new(),
    };
    let (mut buttons, hint, mut code) = match &hay.estado {
        _ if instalado || falta.is_some() => (vec![boton(QUITAR)], t("quitar-nota"), Vec::new()),
        EstadoHook::SinInstalar { plan, .. } => (
            vec![boton(INSTALAR)],
            t("instalar-nota"),
            cambio(hay, plan, home, lang),
        ),
        _ => (Vec::new(), String::new(), Vec::new()),
    };
    if let Some(comando) = comando(hay, home) {
        let para = if instalado {
            (t("copia-vieja"), Tone::Amber)
        } else {
            (t("ajeno-corre"), Tone::Dim)
        };
        code = vec![para, (comando, Tone::Ink)];
        buttons.push(boton(COPIAR));
    }

    let mut rows = Vec::new();
    let mut notes = Vec::new();
    if let Some(ruta) = falta {
        notes.push((rows.len(), t("hook-falta-nota"), Tone::Amber));
        rows.push((t("hook"), ruta.clone()));
    } else if !matches!(hay.estado, EstadoHook::Ajeno) {
        if !contesta {
            rows.push((t("permisos"), t("en-terminal")));
        }
        // Con los hooks apagados, también las preguntas.
        let preguntas = if hay.preguntas && !hay.apagados {
            "en-tsuba"
        } else {
            "en-terminal"
        };
        rows.push((t("preguntas"), t(preguntas)));
        if !hay.apagados {
            let linea = if hay.linea {
                "linea-tsuba"
            } else {
                "linea-claude"
            };
            rows.push((t("linea"), t(linea)));
        }
    }
    if hay.raccoon {
        // Que Claude Code espere a los dos hooks no está verificado (B.4): la nota no lo afirma.
        let (valor, nota) = if contesta {
            ("raccoon-pregunta", t("raccoon-nota"))
        } else {
            ("raccoon-dos", String::new())
        };
        notes.push((rows.len(), nota, Tone::Amber));
        rows.push(("Raccoon".into(), t(valor)));
    }
    if contesta {
        rows.push((t("fuera"), t("al-instante")));
    }
    let mut data = Vec::new();
    // A medio instalar no caben con el cambio.
    if instalado && contesta {
        let reglas = concedidas.lista();
        let n = reglas.len();
        // Un `pide` de antes no dice qué reglas concedió: sin ninguna no se sabe si hubo.
        let (cuantas, nota) = match n {
            0 if hay.vieja.is_some() => ("—".into(), "siempre-vieja"),
            1 => (n.to_string(), "siempre-una"),
            _ => (n.to_string(), "siempre-nota"),
        };
        data = vec![
            (
                t("espera"),
                match hay.espera {
                    s @ ..60 => format!("{s} s"),
                    s => format!("{} min", s / 60),
                },
                t("espera-nota"),
            ),
            (t("siempre"), cuantas, t(nota)),
        ];
        // Con la caja del comando no caben.
        if n > 0 && hay.vieja.is_none() {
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

/// La caja con lo que haría «Instalar»: lo que va en el archivo de antes tachado y lo nuevo en verde. Una línea de
/// estado que no cabe se corta: lo de abajo también tiene que verse.
fn cambio(hay: &Hay, plan: &Plan, home: Option<&Path>, lang: &str) -> Vec<(String, Tone)> {
    let t = |clave| idioma::t(lang, clave).to_owned();
    // Un texto del JSON, entre sus comillas y con la carpeta de la casa como `~`.
    let casa = home.map(|h| h.join("").display().to_string());
    let dice = |v: &Value, at: &str| {
        let texto = v.pointer(at)?.to_string();
        Some(match &casa {
            Some(casa) => texto.replace(casa, "~/"),
            None => texto,
        })
    };
    let crea = plan.before.is_null();
    let titulo = t(if crea {
        "cambio-crea"
    } else {
        "cambio-respalda"
    });
    let mut arriba = titulo.replace("{f}", &hay.archivo);
    if ocupa(&arriba) > 1 {
        arriba = titulo.replace("{f}", "settings.json");
    }
    let mut abajo = Vec::new();
    let asks = "/hooks/PermissionRequest";
    if instalar::present(&plan.before).1.is_none() {
        // El hook nuevo va al final de la lista.
        let van = plan.after.pointer(asks).and_then(Value::as_array);
        let ultimo = van.map_or(0, Vec::len).saturating_sub(1);
        let comando = dice(&plan.after, &format!("{asks}/{ultimo}/hooks/0/command"));
        let otros = if ultimo > 0 { " …," } else { "" };
        abajo.push((format!("\"PermissionRequest\": [{otros}"), Tone::Ink));
        let comando = format!("  {{ \"command\": {},", comando.unwrap_or_default());
        abajo.push((cut(comando, 2 * LETRAS), Tone::Green));
        let fin = format!("    \"timeout\": {} }} ]", instalar::TIMEOUT);
        abajo.push((fin, Tone::Green));
    }
    // El de las preguntas y el de las respuestas, cada uno en un solo renglón para que la línea de estado quepa. Si no
    // cabe, se corta el principio de la ruta, que ya se lee en el de permisos: lo que importa es `pregunta` o
    // `contestada`. Su entrada se busca por el subcomando: el de por dentro también va en esas listas.
    let (antes, despues) = (
        instalar::present(&plan.before),
        instalar::present(&plan.after),
    );
    for (evento, sub, nuevo) in [
        (
            "PreToolUse",
            "pregunta",
            antes.2.is_none() && despues.2.is_some(),
        ),
        (
            "PostToolUse",
            "contestada",
            antes.3.is_none() && despues.3.is_some(),
        ),
    ] {
        if !nuevo {
            continue;
        }
        let lista = format!("/hooks/{evento}");
        let van = plan.after.pointer(&lista).and_then(Value::as_array);
        let van = van.map_or(&[][..], Vec::as_slice);
        let suyo =
            |e: &Value| instalar::commands(e).any(|c| instalar::tsuba_word(c, sub).is_some());
        let en = van.iter().position(suyo).unwrap_or(0);
        let comando = dice(&plan.after, &format!("{lista}/{en}/hooks/0/command"));
        let comando = comando.unwrap_or_default();
        let otros = if en > 0 { " …," } else { "" };
        let luego = if en + 1 < van.len() {
            " }, … ]"
        } else {
            " } ]"
        };
        let antes = format!("\"{evento}\": [{otros} {{ … ");
        let cabe = LETRAS - antes.chars().count() - luego.chars().count();
        let n = comando.chars().count();
        let comando = if n > cabe {
            let fin: String = comando.chars().skip(n + 2 - cabe).collect();
            format!("\"…{fin}")
        } else {
            comando
        };
        abajo.push((format!("{antes}{comando}{luego}"), Tone::Green));
    }
    // Los de por dentro, los cuatro en un renglón: el comando con su guarda no cabe, y es el mismo en todos.
    let ya = instalar::dentro_present(&plan.before);
    let nuevos = instalar::dentro_present(&plan.after);
    let nuevos = nuevos.iter().filter(|e| !ya.contains(e)).count();
    if nuevos > 0 {
        let linea = format!("{nuevos} × {{ … \"…tsuba-agentes dentro…\", \"async\": true }}");
        abajo.push((linea, Tone::Green));
    }
    if hay.fragil {
        abajo.push((t("cambio-fragil"), Tone::Amber));
    }
    let linea = "/statusLine/command";
    let (antes, despues) = (dice(&plan.before, linea), dice(&plan.after, linea));
    // El título, y si cambia la línea de estado, su encabezado y un renglón para cada una. Si con todo lo de abajo no
    // queda lugar para «lo demás queda igual», se va: es lo que menos dice.
    let minimo = 1 + if antes != despues {
        2 + usize::from(antes.is_some())
    } else {
        0
    };
    let ocupan = abajo.iter().map(|(l, _)| ocupa(l)).sum::<usize>();
    if !crea && minimo + ocupan < RENGLONES {
        abajo.push((t("cambio-resto"), Tone::Dim));
    }
    let mut code = vec![(arriba, Tone::Dim)];
    if antes != despues {
        // Quedan al menos dos renglones para las dos.
        let abajo = abajo.iter().map(|(l, _)| ocupa(l)).sum::<usize>();
        let quedan = RENGLONES.saturating_sub(2 + abajo).min(PARA_LINEA);
        code.push(("\"statusLine\" → \"command\":".into(), Tone::Ink));
        let antes = antes.map(|a| cut(format!("  {a}"), quedan / 2 * LETRAS));
        let quedan = quedan.saturating_sub(antes.as_deref().map_or(0, ocupa));
        code.extend(antes.map(|a| (format!("- {a}"), Tone::Dim)));
        let despues = format!("  {}", despues.unwrap_or_default());
        code.push((cut(despues, quedan * LETRAS), Tone::Green));
    }
    code.extend(abajo);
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
    use std::os::unix::fs::symlink;
    use std::time::{Duration, SystemTime};

    use tsuba_plugin::encode;

    use super::*;
    use crate::instalar::{line_command, plan_install};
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

    /// Una casa de mentiras en una carpeta temporal: su `.claude/settings.json` y el tsuba-agentes de junto a la app,
    /// que es frágil (`target/`).
    struct Casa {
        dir: PathBuf,
        p: Permisos,
    }

    fn casa(name: &str, settings: Option<&str>) -> Casa {
        let dir = scratch(&format!("permisos-{name}"));
        let p = Permisos {
            settings: dir.join(".claude/settings.json"),
            me: dir.join("tsuba/target/release/tsuba-agentes"),
            home: Some(dir.clone()),
            respaldos: dir.join("estado/agentes/respaldos"),
            cambio: None,
            aviso: None,
        };
        let casa = Casa { dir, p };
        casa.programa("tsuba/target/release", "nuevo", 1);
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

        /// Un `tsuba-agentes` ejecutable en `carpeta`, con `dice` adentro y de hace `horas`.
        fn programa(&self, carpeta: &str, dice: &str, horas: u64) -> PathBuf {
            let path = self.dir.join(carpeta).join("tsuba-agentes");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, dice).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            let hace = SystemTime::now() - Duration::from_secs(3600 * horas);
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(hace).unwrap();
            path
        }

        fn texto(&self) -> String {
            fs::read_to_string(&self.p.settings).unwrap()
        }

        /// Instalado a mano con el programa de `ruta`.
        fn instalado_con(&self, ruta: &Path) {
            let text = fs::read_to_string(&self.p.settings).ok();
            let plan = plan_install(text.as_deref(), ruta).unwrap();
            fs::write(&self.p.settings, plan.text).unwrap();
        }

        fn muestra(&mut self) -> Dossier {
            self.leida(Instant::now())
        }

        /// Sin clic, leída en `ahora`.
        fn leida(&mut self, ahora: Instant) -> Dossier {
            let seccion = self.p.seccion(None, ahora, &Concedidas::default(), "es");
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
                .seccion(clic.as_ref(), Instant::now(), concedidas, "es")?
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

    const CONTESTA: (&str, &Tone) = ("許 · Tsuba contesta los permisos", &Tone::Green);
    const TERMINAL: (&str, &Tone) = ("許 · Se contestan en la terminal", &Tone::Dim);
    const CAMBIADO: (&str, &Tone) = (
        "許 · El hook ya no es el de Tsuba: no toqué nada",
        &Tone::Amber,
    );

    const SIN_CAMBIO: (&str, &Tone) =
        ("許 · No pude cambiar el archivo: sigue igual", &Tone::Amber);

    #[test]
    fn installed_reads_like_the_mock() {
        let mut casa = casa("boceto", Some(AJENO));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        let reglas = Concedidas::de(&[
            ("Read(~/Sites/**)", "kiosko-api"),
            ("Bash(npm test:*)", "tsuba"),
        ]);
        let d = casa.con(None, &reglas).unwrap();
        assert_eq!(d.label, "許 · Permisos de los agentes");
        assert_eq!(d.status, "Claude Code · ~/.claude/settings.json");
        assert_eq!(d.sub, "Contestar sin dejar lo que estás viendo.");
        assert_eq!(vivo(&d), CONTESTA);
        let cifra = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(
            d.data,
            [
                cifra("Espera", "10 min", "luego pregunta en la terminal"),
                cifra("«Siempre»", "2", "reglas desde que abriste Tsuba"),
            ]
        );
        assert!(d.abreast);
        assert_eq!(d.image.as_deref(), Some("casco"));
        assert_eq!(botones(&d), [QUITAR]);
        assert_eq!(d.buttons[0].text, "Quitar de Claude Code");
        assert!(!d.buttons[0].primary);
        assert_eq!(d.hint, "deja el settings.json como estaba");
        assert!(d.code.is_empty());
        assert_eq!(
            renglones(&d),
            [
                ("Preguntas", "en Tsuba"),
                ("Línea de estado", "la lee Tsuba"),
                ("Raccoon", "también pregunta"),
                ("Fuera de Tsuba", "pasa al instante"),
                ("«Siempre» desde que abriste Tsuba", ""),
                ("Bash(npm test:*)", "tsuba"),
                ("Read(~/Sites/**)", "kiosko-api"),
            ]
        );
        let nota = "Si los dos preguntan, contesta en cualquiera.".to_owned();
        assert_eq!(d.notes, [(2, nota, Tone::Amber)]);

        // Sin reglas no hay título, y con más de cuatro van las tres más nuevas. Una sin proyecto no parece un título.
        assert_eq!(casa.muestra().data[1].1, "0");
        assert_eq!(casa.muestra().rows.len(), 4);
        let muchas = Concedidas::de(&[("a", "x"), ("b", "x"), ("c", ""), ("d", "x"), ("e", "x")]);
        let d = casa.con(None, &muchas).unwrap();
        assert_eq!(
            renglones(&d)[5..],
            [("e", "x"), ("d", "x"), ("c", "—"), ("", "y 2 más")]
        );
        let cuatro = Concedidas::de(&[("a", "x"), ("b", "x"), ("c", "x"), ("d", "x")]);
        assert_eq!(casa.con(None, &cuatro).unwrap().rows.len(), 9);
        let una = casa.con(None, &Concedidas::de(&[("a", "x")])).unwrap();
        assert_eq!(
            una.data[1],
            cifra("«Siempre»", "1", "regla desde que abriste Tsuba")
        );
    }

    #[test]
    fn not_installed_shows_the_change() {
        let mut casa = casa("cambio", Some(AJENO));
        casa.programa(".local/bin", "nuevo", 1);
        let d = casa.muestra();
        assert_eq!(vivo(&d), TERMINAL);
        assert_eq!(botones(&d), [INSTALAR]);
        assert!(d.buttons[0].primary);
        assert_eq!(d.hint, "«Quitar» lo deshace");
        assert!(d.data.is_empty());
        assert_eq!(
            codigo(&d),
            [
                ("// ~/.claude/settings.json · se respalda antes", &Tone::Dim),
                (r#""statusLine" → "command":"#, &Tone::Ink),
                (r#"-   "bash ~/.claude/statusline-command.sh""#, &Tone::Dim),
                (
                    r#"  "~/.local/bin/tsuba-agentes linea -- 'bash ~/.claude/statusline-command.sh'""#,
                    &Tone::Green
                ),
                (r#""PermissionRequest": [ …,"#, &Tone::Ink),
                (
                    r#"  { "command": "~/.local/bin/tsuba-agentes pide","#,
                    &Tone::Green
                ),
                (r#"    "timeout": 600 } ]"#, &Tone::Green),
                (
                    r#""PreToolUse": [ { … "…ba-agentes pregunta" }, … ]"#,
                    &Tone::Green
                ),
                (
                    r#""PostToolUse": [ { … "…agentes contestada" }, … ]"#,
                    &Tone::Green
                ),
                (
                    r#"4 × { … "…tsuba-agentes dentro…", "async": true }"#,
                    &Tone::Green
                ),
                ("// lo demás queda igual, byte por byte", &Tone::Dim),
            ]
        );
        assert_eq!(
            renglones(&d),
            [
                ("Permisos", "en la terminal"),
                ("Preguntas", "en la terminal"),
                ("Línea de estado", "la de Claude Code"),
                ("Raccoon", "ya pregunta · serían dos"),
            ]
        );
        assert_eq!(d.notes, [(3, String::new(), Tone::Amber)]);
        // Mostrarlo no cambió nada.
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
        assert!(!casa.p.respaldos.exists());
    }

    #[test]
    fn a_path_that_can_vanish_is_told() {
        // K8: sin la copia fija, va la de junto a la app, con su aviso.
        let mut casa = casa("fragil", Some(AJENO));
        let avisa = |d: &Dossier| d.code.iter().any(|(_, t)| *t == Tone::Amber);
        let d = casa.muestra();
        assert!(avisa(&d), "{:?}", d.code);
        let comando = r#"  { "command": "~/tsuba/target/release/tsuba-agentes pide","#;
        assert!(
            codigo(&d).contains(&(comando, &Tone::Green)),
            "{:?}",
            d.code
        );
        // Una que no es ejecutable no cuenta.
        let fija = casa.programa(".local/bin", "nuevo", 1);
        fs::set_permissions(&fija, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(avisa(&casa.muestra()));
        fs::set_permissions(&fija, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!avisa(&casa.muestra()));
        // Y si la de la app no es frágil, va la de la app aunque haya una fija.
        casa.p.me = casa.programa("Aplicaciones", "nuevo", 1);
        let d = casa.muestra();
        assert!(!avisa(&d));
        assert!(
            d.code
                .iter()
                .any(|(l, _)| l.contains("~/Aplicaciones/tsuba-agentes pide"))
        );
    }

    #[test]
    fn half_installed_says_what_is_missing() {
        let mut casa = casa("a-medias", Some(AJENO));
        let fija = casa.programa(".local/bin", "nuevo", 1);
        let original = casa.texto();
        let entero: Value =
            serde_json::from_str(&plan_install(Some(&original), &fija).unwrap().text).unwrap();
        let mut solo: Value = serde_json::from_str(&original).unwrap();
        // Solo la línea: los permisos siguen en la terminal, y el cambio trae solo el hook.
        solo["statusLine"] = entero["statusLine"].clone();
        fs::write(&casa.p.settings, solo.to_string()).unwrap();
        let d = casa.muestra();
        assert_eq!((vivo(&d), &botones(&d)[..]), (TERMINAL, &[INSTALAR][..]));
        let dice = |d: &Dossier, que: &str| d.code.iter().any(|(l, _)| l.contains(que));
        assert!(dice(&d, " pide") && !dice(&d, "statusLine"), "{:?}", d.code);
        assert_eq!(renglones(&d)[2], ("Línea de estado", "la lee Tsuba"));
        // Solo el hook: Tsuba ya los contesta, y el cambio trae solo la línea.
        solo["statusLine"] =
            serde_json::from_str::<Value>(&original).unwrap()["statusLine"].clone();
        solo["hooks"] = entero["hooks"].clone();
        fs::write(&casa.p.settings, solo.to_string()).unwrap();
        let d = casa.muestra();
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[INSTALAR][..]));
        assert!(
            dice(&d, " linea -- ") && !dice(&d, "PermissionRequest"),
            "{:?}",
            d.code
        );
        assert_eq!(
            renglones(&d),
            [
                ("Preguntas", "en Tsuba"),
                ("Línea de estado", "la de Claude Code"),
                ("Raccoon", "también pregunta"),
                ("Fuera de Tsuba", "pasa al instante"),
            ]
        );
        // El botón pone lo que falta.
        let d = casa.clic(INSTALAR);
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[QUITAR][..]));
    }

    /// Lo que deja «Instalar» con `ruta`, sin el hook de las preguntas: como lo dejaba un Tsuba de antes.
    fn solo_pide(casa: &Casa, ruta: &Path) -> String {
        let mut todo: Value =
            serde_json::from_str(&plan_install(Some(&casa.texto()), ruta).unwrap().text).unwrap();
        let hooks = todo["hooks"].as_object_mut().unwrap();
        hooks.remove("PreToolUse").unwrap();
        todo.to_string()
    }

    #[test]
    fn a_settings_with_only_pide_is_not_installed() {
        let mut casa = casa("solo-pide", Some(AJENO));
        let fija = casa.programa(".local/bin", "nuevo", 1);
        let viejo = solo_pide(&casa, &fija);
        assert!(matches!(
            estado(Some(&viejo), &fija),
            EstadoHook::SinInstalar { hook: true, .. }
        ));
        fs::write(&casa.p.settings, &viejo).unwrap();
        // Los permisos ya los contesta; el cambio trae solo el hook de las preguntas.
        let d = casa.muestra();
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[INSTALAR][..]));
        let dice = |d: &Dossier, que: &str| d.code.iter().any(|(l, _)| l.contains(que));
        assert!(
            dice(&d, " pregunta") && dice(&d, "PreToolUse"),
            "{:?}",
            d.code
        );
        assert!(
            !dice(&d, "PermissionRequest") && !dice(&d, "statusLine"),
            "{:?}",
            d.code
        );
        // «Instalar» lo completa.
        let d = casa.clic(INSTALAR);
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[QUITAR][..]));
        assert_eq!(casa.texto().matches("tsuba-agentes pregunta").count(), 1);
        assert_eq!(casa.texto().matches("tsuba-agentes pide").count(), 1);
    }

    /// Lo que deja «Instalar» con `ruta`, sin los hooks de por dentro: como lo dejaba un Tsuba de antes.
    fn sin_dentro(casa: &Casa, ruta: &Path) -> String {
        let mut todo: Value =
            serde_json::from_str(&plan_install(Some(&casa.texto()), ruta).unwrap().text).unwrap();
        let hooks = todo["hooks"].as_object_mut().unwrap();
        for lista in hooks.values_mut() {
            let lista = lista.as_array_mut().unwrap();
            lista.retain(|e| !e.to_string().contains(" dentro;"));
        }
        hooks.retain(|_, lista| lista.as_array().is_some_and(|l| !l.is_empty()));
        todo.to_string()
    }

    /// Los renglones de la caja que hablan de los hooks de por dentro.
    fn de_dentro(d: &Dossier) -> Vec<(&str, &Tone)> {
        let c = codigo(d).into_iter();
        c.filter(|(l, _)| l.contains("dentro")).collect()
    }

    #[test]
    fn an_old_install_offers_the_inside_hooks() {
        let mut casa = casa("sin-dentro", Some(AJENO));
        let fija = casa.programa(".local/bin", "nuevo", 1);
        let viejo = sin_dentro(&casa, &fija);
        assert!(viejo.contains(" linea") && viejo.contains(" pide") && viejo.contains(" pregunta"));
        assert!(matches!(
            estado(Some(&viejo), &fija),
            EstadoHook::SinInstalar { hook: true, .. }
        ));
        fs::write(&casa.p.settings, &viejo).unwrap();
        // Los permisos ya los contesta; el cambio trae solo los de por dentro.
        let d = casa.muestra();
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[INSTALAR][..]));
        assert_eq!(de_dentro(&d).len(), 1, "{:?}", d.code);
        let dice = |que: &str| d.code.iter().any(|(l, _)| l.contains(que));
        for no in ["statusLine", "PermissionRequest", "pregunta", "contestada"] {
            assert!(!dice(no), "{no}: {:?}", d.code);
        }
        // «Instalar» los pone, uno por evento.
        let d = casa.clic(INSTALAR);
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[QUITAR][..]));
        assert_eq!(casa.texto().matches(" dentro;").count(), 4);
        assert_eq!(casa.texto().matches("tsuba-agentes pregunta").count(), 1);
        assert!(matches!(
            estado(Some(&casa.texto()), &fija),
            EstadoHook::Instalado
        ));
    }

    #[test]
    fn the_preview_says_the_inside_hooks() {
        let mut casa = casa("vista-dentro", Some(AJENO));
        casa.programa(".local/bin", "nuevo", 1);
        let d = casa.muestra();
        // Los cuatro en un solo renglón verde, que dice que van en segundo plano.
        let [(linea, tono)] = de_dentro(&d)[..] else {
            panic!("{:?}", d.code);
        };
        assert_eq!(tono, &Tone::Green);
        assert!(
            linea.contains("4 ×") && linea.contains("\"async\": true"),
            "{linea}"
        );
        assert!(ocupa(linea) == 1, "{linea}");
        // El de las preguntas y el de las respuestas siguen diciendo el suyo, aunque el de por dentro vaya después en
        // la misma lista.
        let de = |evento: &str| {
            let mut c = codigo(&d).into_iter();
            c.find(|(l, _)| l.starts_with(&format!("\"{evento}\"")))
                .unwrap()
                .0
        };
        assert!(de("PreToolUse").contains("pregunta"), "{:?}", d.code);
        assert!(de("PostToolUse").contains("contestada"), "{:?}", d.code);
        // Con solo uno de los cuatro, el renglón dice uno.
        let fija = casa.dir.join(".local/bin/tsuba-agentes");
        let mut casi: Value =
            serde_json::from_str(&plan_install(Some(&casa.texto()), &fija).unwrap().text).unwrap();
        casi["hooks"]
            .as_object_mut()
            .unwrap()
            .remove("SubagentStop");
        fs::write(&casa.p.settings, casi.to_string()).unwrap();
        let d = casa.muestra();
        let [(linea, _)] = de_dentro(&d)[..] else {
            panic!("{:?}", d.code);
        };
        assert!(linea.starts_with("1 ×"), "{linea}");
    }

    #[test]
    fn the_section_says_where_questions_go() {
        let mut casa = casa("preguntas", Some(AJENO));
        let fija = casa.programa(".local/bin", "nuevo", 1);
        let preguntas = |d: &Dossier| {
            let r = renglones(d);
            r.into_iter()
                .find(|(e, _)| *e == "Preguntas")
                .map(|(_, v)| v.to_owned())
        };
        assert_eq!(
            preguntas(&casa.muestra()).as_deref(),
            Some("en la terminal")
        );
        fs::write(&casa.p.settings, solo_pide(&casa, &fija)).unwrap();
        assert_eq!(
            preguntas(&casa.muestra()).as_deref(),
            Some("en la terminal")
        );
        casa.clic(INSTALAR);
        assert_eq!(preguntas(&casa.muestra()).as_deref(), Some("en Tsuba"));
        // En inglés.
        let en = |clave| idioma::t("en", clave);
        assert_eq!((en("preguntas"), en("en-tsuba")), ("Questions", "in Tsuba"));
    }

    #[test]
    fn odd_settings_never_break_the_section() {
        let ajeno = ("許 · Tsuba no puede cambiar este archivo", &Tone::Amber);
        // Lo que Tsuba no puede cambiar sola: lo dice, y da el comando que explica por qué. Un «Quitar» de antes de que
        // cambiara dice por qué no hizo nada.
        for (i, (raro, quitar)) in [
            ("{\n  \"model\": tru\n}\n", SIN_CAMBIO),
            ("", SIN_CAMBIO),
            ("[1]", SIN_CAMBIO),
            (r#"{"hooks":[]}"#, CAMBIADO),
            (r#"{"hooks":{"PermissionRequest":{}}}"#, CAMBIADO),
        ]
        .iter()
        .enumerate()
        {
            let mut casa = casa(&format!("raro-{i}"), Some(raro));
            casa.programa(".local/bin", "nuevo", 1);
            let d = casa.muestra();
            assert_eq!(vivo(&d), ajeno, "{raro}");
            assert_eq!((&botones(&d)[..], &*d.hint), (&[COPIAR][..], ""));
            assert_eq!(
                codigo(&d)[1],
                ("~/.local/bin/tsuba-agentes instalar", &Tone::Ink)
            );
            assert_eq!(vivo(&casa.clic(INSTALAR)), ajeno);
            assert_eq!(vivo(&casa.clic(QUITAR)), *quitar, "{raro}");
            assert_eq!(casa.texto(), *raro);
            assert!(!casa.p.respaldos.exists());
        }
        // Un enlace roto se queda como está.
        let mut roto = casa("raro-enlace", None);
        symlink(roto.dir.join("no-existe.json"), &roto.p.settings).unwrap();
        for d in [roto.muestra(), roto.clic(INSTALAR), roto.clic(QUITAR)] {
            assert!(matches!(vivo(&d).1, Tone::Amber));
        }
        assert!(fs::symlink_metadata(&roto.p.settings).unwrap().is_symlink());
        // Sin archivo, se dice que se crea.
        let mut nuevo = casa("raro-sin-archivo", None);
        let d = nuevo.muestra();
        assert_eq!(vivo(&d), TERMINAL);
        assert_eq!(
            codigo(&d)[0].0,
            "// ~/.claude/settings.json · no existe: se crea"
        );
        assert!(
            !d.code
                .iter()
                .any(|(l, _)| l.contains("byte por byte") || l.starts_with("- "))
        );
        assert_eq!(codigo(&d)[3], (r#""PermissionRequest": ["#, &Tone::Ink));
        assert_eq!(vivo(&nuevo.clic(INSTALAR)), CONTESTA);
        // Una línea de estado que Tsuba no sabe cambiar no estorba al hook, que luego se puede quitar.
        let mut linea = casa("raro-linea", Some(r#"{"statusLine":"x"}"#));
        assert_eq!(botones(&linea.muestra()), [INSTALAR]);
        let d = linea.clic(INSTALAR);
        assert_eq!((vivo(&d), &botones(&d)[..]), (CONTESTA, &[QUITAR][..]));
        assert_eq!(renglones(&d)[1], ("Línea de estado", "la de Claude Code"));
        linea.clic(QUITAR);
        assert_eq!(linea.texto(), r#"{"statusLine":"x"}"#);
        // El hook de Tsuba de otra ruta cuenta igual.
        let mut otra = casa("raro-otra-ruta", Some(AJENO));
        otra.instalado_con(&otra.programa("opt", "nuevo", 1));
        assert_eq!(vivo(&otra.muestra()), CONTESTA);
        otra.clic(QUITAR);
        assert_eq!(otra.texto(), otra.con_su_casa(AJENO));
    }

    #[test]
    fn a_hook_without_its_program_is_told() {
        let mut casa = casa("sin-programa", Some(AJENO));
        let fija = casa.programa(".local/bin", "nuevo", 1);
        casa.instalado_con(&fija);
        fs::remove_file(&fija).unwrap();
        let d = casa.muestra();
        let falta = ("許 · El hook apunta a un archivo que no está", &Tone::Amber);
        assert_eq!((vivo(&d), &botones(&d)[..]), (falta, &[QUITAR][..]));
        assert_eq!(renglones(&d)[0], ("Hook", "~/.local/bin/tsuba-agentes"));
        assert!(d.data.is_empty());
        assert_eq!((d.notes[0].0, &d.notes[0].2), (0, &Tone::Amber));
        assert_eq!(vivo(&casa.clic(QUITAR)), TERMINAL);
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
        // Escrita con `~`, se busca en la casa.
        fs::write(
            &casa.p.settings,
            r#"{"hooks":{"PermissionRequest":[{"hooks":[{"command":"~/.local/bin/tsuba-agentes pide"}]}]}}"#,
        )
        .unwrap();
        assert_eq!(vivo(&casa.muestra()), falta);
        casa.programa(".local/bin", "nuevo", 1);
        assert_eq!(vivo(&casa.muestra()), CONTESTA);
    }

    #[test]
    fn remove_refuses_a_hook_that_is_not_ours() {
        let mut casa = casa("ajeno", Some(AJENO));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        let a_mano = casa.texto().replace(" pide\"", " pide; date\"");
        fs::write(&casa.p.settings, &a_mano).unwrap();
        assert_eq!(vivo(&casa.clic(QUITAR)), CAMBIADO);
        assert_eq!(casa.texto(), a_mano);
        assert!(!casa.p.respaldos.exists());
        // El aviso se quita al volver a mostrarla, pasada la guarda, y el resto dice lo que hay.
        assert_eq!(vivo(&casa.leida(Instant::now() + GUARD)), TERMINAL);
        // Si el archivo ya no está, tampoco.
        fs::remove_file(&casa.p.settings).unwrap();
        assert_eq!(vivo(&casa.clic(QUITAR)), CAMBIADO);
        assert!(!casa.p.settings.exists());
    }

    #[test]
    fn a_remove_that_cannot_be_planned_is_told() {
        // Con `hooks` dos veces vale la segunda. Solo tiene el hook de Tsuba, así que se iría entera y valdría la
        // primera: no hay plan.
        let mut casa = casa("repetida", Some("{\n  \"model\": \"opus\"\n}\n"));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        let repetida = casa
            .texto()
            .replacen("{\n", "{\n  \"hooks\": {\"Stop\": []},\n", 1);
        fs::write(&casa.p.settings, &repetida).unwrap();
        assert_eq!(vivo(&casa.muestra()), CONTESTA);
        let d = casa.clic(QUITAR);
        assert_eq!((vivo(&d), &botones(&d)[..]), (SIN_CAMBIO, &[QUITAR][..]));
        assert_eq!(casa.texto(), repetida);
        assert!(!casa.p.respaldos.exists());
    }

    #[test]
    fn a_notice_outlives_the_focus_its_click_gave() {
        // El clic que le da el foco a la ventana llega antes que `Focused`, que vuelve a leer la sección.
        let mut casa = casa("aviso-foco", Some(AJENO));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        // Donde iría la copia hay un archivo: no se puede quitar.
        casa.p.respaldos = casa.p.me.clone();
        assert_eq!(vivo(&casa.clic(QUITAR)), SIN_CAMBIO);
        let (_, visto) = casa.p.aviso.expect("el aviso");
        // Leerla no alarga el aviso, ni empieza la guarda de los clics.
        for ahora in [visto, visto + GUARD - Duration::from_millis(1)] {
            assert_eq!(vivo(&casa.leida(ahora)), SIN_CAMBIO);
            assert_eq!(casa.p.aviso.map(|(_, at)| at), Some(visto));
            assert_eq!(casa.p.cambio, None);
        }
        assert_eq!(vivo(&casa.leida(visto + GUARD)), CONTESTA);
        // Un clic que sale bien se lo lleva.
        casa.clic(QUITAR);
        casa.p.respaldos = casa.dir.join("respaldos");
        assert_eq!(vivo(&casa.clic(QUITAR)), TERMINAL);
        assert_eq!(vivo(&casa.muestra()), TERMINAL);
    }

    #[test]
    fn a_change_that_cannot_be_written_is_told() {
        let mut casa = casa("sin-permiso", Some(AJENO));
        // Donde iría la copia hay un archivo: sin copia no se escribe.
        casa.p.respaldos = casa.p.me.clone();
        let d = casa.clic(INSTALAR);
        assert_eq!(vivo(&d), SIN_CAMBIO);
        assert_eq!(botones(&d), [INSTALAR]);
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
    }

    #[test]
    fn installing_twice_adds_one_hook() {
        let mut casa = casa("dos-veces", Some(AJENO));
        casa.programa(".local/bin", "nuevo", 1);
        for _ in 0..2 {
            assert_eq!(vivo(&casa.clic(INSTALAR)), CONTESTA);
            assert_eq!(casa.texto().matches("tsuba-agentes pide").count(), 1);
            assert_eq!(casa.texto().matches("tsuba-agentes pregunta").count(), 1);
            assert_eq!(casa.texto().matches("tsuba-agentes linea").count(), 1);
            assert_eq!(fs::read_dir(&casa.p.respaldos).unwrap().count(), 1);
        }
    }

    #[test]
    fn a_double_click_does_not_undo_the_install() {
        // Tras instalar, «Quitar» queda donde estaba «Instalar».
        let mut casa = casa("doble-clic", Some(AJENO));
        let nada = Concedidas::default();
        let t = Instant::now();
        assert!(casa.con(Some((INSTALAR, t)), &nada).is_some());
        let instalado = casa.texto();
        // El segundo, justo después o hecho mientras el primero todavía escribía.
        let visto = casa.p.cambio.expect("el cambio");
        for at in [t, visto, visto + GUARD - Duration::from_millis(1)] {
            assert_eq!(casa.con(Some((QUITAR, at)), &nada), None);
            assert_eq!(casa.texto(), instalado);
        }
        // Volver a leerla, como al regresar a la ventana, no le quita la guarda.
        assert_eq!(vivo(&casa.muestra()), CONTESTA);
        assert_eq!(casa.con(Some((QUITAR, visto)), &nada), None);
        assert!(casa.con(Some((QUITAR, visto + GUARD)), &nada).is_some());
        assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
        // Y al revés: «Instalar» queda donde estaba «Quitar».
        let visto = casa.p.cambio.unwrap();
        assert_eq!(casa.con(Some((INSTALAR, visto)), &nada), None);
    }

    /// El `settings.json` de la casa pasa a ser un enlace a otro archivo con lo mismo. Da el archivo.
    fn enlaza(casa: &Casa) -> PathBuf {
        let real = casa.dir.join("dotfiles.json");
        fs::rename(&casa.p.settings, &real).unwrap();
        symlink(&real, &casa.p.settings).unwrap();
        real
    }

    #[test]
    fn install_then_remove_leaves_the_file_as_it_was() {
        let mut casa = casa("ida", Some(AJENO));
        casa.programa(".local/bin", "nuevo", 1);
        for enlace in [false, true] {
            let real = enlace.then(|| enlaza(&casa));
            assert_eq!(vivo(&casa.clic(INSTALAR)), CONTESTA);
            assert_ne!(casa.texto(), casa.con_su_casa(AJENO));
            assert_eq!(vivo(&casa.clic(QUITAR)), TERMINAL);
            assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
            if let Some(real) = real {
                assert_eq!(fs::read_link(&casa.p.settings).unwrap(), real);
            }
        }
        // Cada cambio dejó su copia.
        assert_eq!(fs::read_dir(&casa.p.respaldos).unwrap().count(), 4);
    }

    #[test]
    fn remove_then_install_leaves_the_file_as_it_was() {
        // K8: el hook es el de la ruta fija y el plugin que corre, el de `target/`. Vuelve la fija.
        let mut casa = casa("vuelta", Some(AJENO));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        let instalado = casa.texto();
        for enlace in [false, true] {
            if enlace {
                enlaza(&casa);
            }
            casa.clic(QUITAR);
            assert_eq!(casa.texto(), casa.con_su_casa(AJENO));
            casa.clic(INSTALAR);
            assert_eq!(casa.texto(), instalado);
        }
        assert!(fs::symlink_metadata(&casa.p.settings).unwrap().is_symlink());
    }

    #[test]
    fn an_old_fixed_copy_is_told() {
        let mut casa = casa("copia", Some(AJENO));
        let fija = casa.programa(".local/bin", "viejo", 30);
        casa.instalado_con(&fija);
        let d = casa.muestra();
        // Contesta igual; la caja da el comando que la pone al día.
        assert_eq!(
            (vivo(&d), &botones(&d)[..]),
            (CONTESTA, &[QUITAR, COPIAR][..])
        );
        let comando =
            "install -m 755 ~/tsuba/target/release/tsuba-agentes ~/.local/bin/tsuba-agentes";
        assert_eq!(
            codigo(&d),
            [
                (
                    "// el hook usa una copia más vieja; actualízala:",
                    &Tone::Amber
                ),
                (comando, &Tone::Ink),
            ]
        );
        // Le deja lugar: las reglas no salen, pero la cifra sí.
        let reglas = Concedidas::de(&[("a", "x"), ("b", "x"), ("c", "x")]);
        let d = casa.con(None, &reglas).unwrap();
        assert_eq!(d.rows.len(), 4, "{:?}", d.rows);
        // Una copia de antes de las reglas no las manda: sin ninguna no se sabe cuántas van. Con alguna, sí.
        let cifra = |d: &Dossier| (d.data[1].1.clone(), d.data[1].2.clone());
        let dice = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let sin = casa.muestra();
        assert_eq!(cifra(&sin), dice("—", "la copia vieja no las cuenta"));
        assert_eq!(sin.rows.len(), 4);
        assert_eq!(cifra(&d), dice("3", "reglas desde que abriste Tsuba"));
        // Tsuba no la copió.
        assert_eq!(fs::read_to_string(&fija).unwrap(), "viejo");
        // Igual, o más nueva que la de la app: no dice nada.
        for (dice, horas) in [("nuevo", 30), ("otro", 0)] {
            casa.programa(".local/bin", dice, horas);
            assert!(casa.muestra().code.is_empty(), "{dice}");
        }
        // Con un espacio en la ruta, el comando sirve pegado en la shell: entre comillas no hay `~`.
        casa.programa(".local/bin", "viejo", 30);
        casa.p.me = casa.programa("mis cosas/target", "nuevo", 1);
        let d = casa.muestra();
        let entera = format!("'{}'", casa.p.me.display());
        assert_eq!(
            d.code[1].0,
            format!("install -m 755 {entera} ~/.local/bin/tsuba-agentes")
        );
    }

    #[test]
    fn the_command_can_be_copied() {
        let mut casa = casa("copiar", Some(AJENO));
        let nada = Concedidas::default();
        let copia = |casa: &mut Casa| {
            let clic = (COPIAR.to_owned(), Instant::now() + GUARD);
            let seccion = casa.p.seccion(Some(&clic), Instant::now(), &nada, "es");
            seccion.expect("el clic")
        };
        let de = |text: String| FromPlugin::Copy { text };
        // La copia vieja: lo mismo que se lee en la caja.
        casa.instalado_con(&casa.programa(".local/bin", "viejo", 30));
        let instalado = casa.texto();
        let d = casa.muestra();
        assert_eq!(d.buttons[1].text, "Copiar el comando");
        assert_eq!(copia(&mut casa), de(d.code[1].0.clone()));
        // Con un espacio en la ruta, va entera y entre comillas.
        casa.p.me = casa.programa("mis cosas/target", "nuevo", 1);
        assert_eq!(
            copia(&mut casa),
            de(format!(
                "install -m 755 '{}' ~/.local/bin/tsuba-agentes",
                casa.p.me.display()
            ))
        );
        // Si entretanto se puso al día, no hay qué copiar: la sección sale de nuevo, sin tocar el archivo.
        casa.programa(".local/bin", "nuevo", 1);
        let FromPlugin::SettingsSection { dossier, .. } = copia(&mut casa) else {
            panic!("no hay qué copiar");
        };
        assert_eq!(botones(&dossier), [QUITAR]);
        assert_eq!(casa.texto(), instalado);
        // Un archivo que Tsuba no puede cambiar.
        fs::write(&casa.p.settings, "[1]").unwrap();
        assert_eq!(
            copia(&mut casa),
            de("~/.local/bin/tsuba-agentes instalar".into())
        );
        assert_eq!(casa.texto(), "[1]");
        assert_eq!(casa.p.cambio, None);
    }

    #[test]
    fn the_wait_is_the_one_in_the_file() {
        let mut casa = casa("espera", Some(AJENO));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        let mut entero: Value = serde_json::from_str(&casa.texto()).unwrap();
        // El de Raccoon, que va antes, no cuenta.
        entero["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"] = 7.into();
        for (timeout, dice) in [
            ("30", "30 s"),
            ("59.5", "59 s"),
            ("60", "1 min"),
            ("300", "5 min"),
            ("600", "10 min"),
            // Tsuba no espera más.
            ("3600", "10 min"),
            ("1e300", "10 min"),
            // Como si no estuviera.
            ("\"30\"", "10 min"),
            ("-30", "10 min"),
            ("0", "10 min"),
            ("null", "10 min"),
        ] {
            entero["hooks"]["PermissionRequest"][1]["hooks"][0]["timeout"] =
                serde_json::from_str(timeout).unwrap();
            fs::write(&casa.p.settings, entero.to_string()).unwrap();
            assert_eq!(casa.muestra().data[0].1, dice, "{timeout}");
        }
        let hook = &mut entero["hooks"]["PermissionRequest"][1]["hooks"][0];
        hook.as_object_mut().unwrap().remove("timeout").unwrap();
        fs::write(&casa.p.settings, entero.to_string()).unwrap();
        assert_eq!(casa.muestra().data[0].1, "10 min");
    }

    #[test]
    fn hooks_turned_off_are_told() {
        let mut casa = casa("apagados", Some(AJENO));
        let fija = casa.programa(".local/bin", "nuevo", 1);
        let pon = |casa: &Casa, v: Value| {
            let mut todo: Value = serde_json::from_str(&casa.texto()).unwrap();
            todo["disableAllHooks"] = v;
            fs::write(&casa.p.settings, todo.to_string()).unwrap();
        };
        // Sin el hook de Tsuba, se contestan en la terminal de todos modos.
        pon(&casa, true.into());
        assert_eq!(vivo(&casa.muestra()), TERMINAL);
        casa.instalado_con(&fija);
        let d = casa.muestra();
        let apagados = ("許 · Claude Code tiene los hooks apagados", &Tone::Amber);
        assert_eq!((vivo(&d), &botones(&d)[..]), (apagados, &[QUITAR][..]));
        // La clave también apaga la línea de estado y los demás hooks: no se dice que sirvan.
        assert_eq!(
            renglones(&d),
            [
                ("Permisos", "en la terminal"),
                ("Preguntas", "en la terminal")
            ]
        );
        assert!(d.data.is_empty() && d.notes.is_empty());
        // Solo `true` los apaga.
        for v in [Value::from(false), Value::from("true"), Value::Null] {
            pon(&casa, v);
            assert_eq!(vivo(&casa.muestra()), CONTESTA);
        }
        // Gana que el programa no esté.
        pon(&casa, true.into());
        fs::remove_file(&fija).unwrap();
        assert_eq!(
            vivo(&casa.muestra()).0,
            "許 · El hook apunta a un archivo que no está"
        );
        // Y sobre los dos, lo que pasó con el clic.
        casa.p.respaldos = casa.p.me.clone();
        assert_eq!(vivo(&casa.clic(QUITAR)), SIN_CAMBIO);
    }

    #[test]
    fn a_status_line_they_changed_is_told() {
        let queda = (
            "許 · Quité el hook; la línea de estado la cambiaste tú",
            &Tone::Amber,
        );
        let mut casa = casa("linea-suya", Some(AJENO));
        casa.instalado_con(&casa.programa(".local/bin", "nuevo", 1));
        let mut todo: Value = serde_json::from_str(&casa.texto()).unwrap();
        let linea = format!("{} | cat", todo["statusLine"]["command"].as_str().unwrap());
        todo["statusLine"]["command"] = linea.clone().into();
        fs::write(&casa.p.settings, todo.to_string()).unwrap();
        let d = casa.clic(QUITAR);
        assert_eq!((vivo(&d), &botones(&d)[..]), (queda, &[INSTALAR][..]));
        let quedo: Value = serde_json::from_str(&casa.texto()).unwrap();
        assert_eq!(quedo["statusLine"]["command"], linea);
        assert!(!casa.texto().contains("tsuba-agentes pide"));
        // El archivo cambió, así que la guarda empezó; y el aviso se va al volver a mostrarla, pasada la guarda.
        let visto = casa.p.cambio.expect("el cambio");
        let nada = Concedidas::default();
        assert_eq!(casa.con(Some((INSTALAR, visto)), &nada), None);
        assert_eq!(vivo(&casa.leida(Instant::now() + GUARD)), TERMINAL);
    }

    /// Las secciones más altas, como las manda el plugin, en los dos idiomas.
    fn casos() -> String {
        let home = Path::new("/Users/ana");
        let fija = home.join(".local/bin/tsuba-agentes");
        let de_la_app = home.join("Sites/tsuba/target/release/tsuba-agentes");
        let hay = |estado| Hay {
            estado,
            archivo: "~/.claude/settings.json".into(),
            ruta: fija.clone(),
            fragil: false,
            falta: None,
            vieja: None,
            linea: true,
            preguntas: true,
            raccoon: true,
            espera: instalar::TIMEOUT,
            apagados: false,
        };
        let larga = format!("bash -c '{}'", "printf hola; ".repeat(40));
        let con_larga = AJENO.replace("bash HOME/.claude/statusline-command.sh", &larga);
        let fragil = || Hay {
            ruta: de_la_app.clone(),
            fragil: true,
            linea: false,
            ..hay(estado(Some(&con_larga), &de_la_app))
        };
        // Solo falta la línea.
        let mut solo_hook: Value = serde_json::from_str(&con_larga).unwrap();
        let entero = plan_install(Some(&con_larga), &fija).unwrap().after;
        solo_hook["hooks"] = entero["hooks"].clone();
        let vieja = actualiza(&de_la_app, &fija, Some(home));
        // Con una ruta larga que lleva espacios: sin `~` y entre comillas.
        let lejos =
            home.join("Documents/mis proyectos/terminal/tsuba/target/release/tsuba-agentes");
        let vieja_larga = actualiza(&lejos, &fija, Some(home));
        // Quitado el hook, se queda una línea que alguien editó.
        let mut editada: Value = serde_json::from_str(&con_larga).unwrap();
        let de_tsuba = line_command(fija.to_str().unwrap(), Some(&larga));
        editada["statusLine"]["command"] = format!("{de_tsuba} | cat").into();
        let cinco = Concedidas::de(&[("Bash(npm test:*)", "tsuba"); 5]);
        let casos = [
            (hay(EstadoHook::Instalado), None, &cinco),
            (hay(EstadoHook::Instalado), Some(NO_PUDE), &cinco),
            (
                Hay {
                    vieja: Some(vieja),
                    ..hay(EstadoHook::Instalado)
                },
                None,
                &cinco,
            ),
            (
                Hay {
                    vieja: Some(vieja_larga),
                    ..hay(EstadoHook::Instalado)
                },
                None,
                &cinco,
            ),
            (
                Hay {
                    espera: 30,
                    ..hay(EstadoHook::Instalado)
                },
                None,
                &cinco,
            ),
            (
                Hay {
                    apagados: true,
                    raccoon: false,
                    ..hay(EstadoHook::Instalado)
                },
                None,
                &cinco,
            ),
            (
                hay(estado(Some(&editada.to_string()), &fija)),
                Some(QUEDA_LINEA),
                &cinco,
            ),
            (fragil(), None, &cinco),
            (fragil(), Some(CAMBIO), &cinco),
            (
                Hay {
                    linea: false,
                    ..hay(estado(Some(&solo_hook.to_string()), &fija))
                },
                None,
                &cinco,
            ),
            (
                Hay {
                    falta: Some("~/.local/bin/tsuba-agentes".into()),
                    ..hay(EstadoHook::Instalado)
                },
                None,
                &cinco,
            ),
            (hay(EstadoHook::Ajeno), None, &cinco),
        ];
        let mut out = String::new();
        for (hay, aviso, reglas) in &casos {
            for lang in ["es", "en"] {
                let d = dossier_permisos(hay, *aviso, reglas, Some(home), lang);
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
    fn a_long_line_keeps_its_beginning() {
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
            // Lo que se corta es solo la línea de estado, la de antes o la nueva, y con su principio: los hooks no.
            let linea = dossier
                .code
                .iter()
                .position(|(l, _)| l.starts_with("\"statusLine\""));
            for (i, (l, _)) in dossier.code.iter().enumerate() {
                if !l.ends_with('…') {
                    continue;
                }
                cortadas += 1;
                let de_la_linea = linea.is_some_and(|at| i == at + 1 || i == at + 2);
                assert!(
                    de_la_linea
                        && (l.starts_with("-   \"bash -c 'printf")
                            || l.contains("/tsuba-agentes li")),
                    "{l}\n{:?}",
                    dossier.code
                );
            }
        }
        assert!(cortadas > 0);
    }
}
