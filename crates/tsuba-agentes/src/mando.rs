//! `tsuba-agentes taisho`: quién dirige los planes de un proyecto y cómo le pasa el mando a otro agente. Cada mando es un
//! archivo en la carpeta de estado, y a quién se eligió para tomarlo va en otro, que escribe el plugin. `--vigila` y
//! `--relevo` esperan en segundo plano: al terminar, Claude Code despierta a la sesión que los corrió y lee lo que
//! dijeron.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::avance::{MAX_FILE, MAX_PLANES, MAX_TEXTO, epoca};
use crate::avisar::{SOCK, tocar};
use crate::lineas::{self, Capture, file_name, read_upto, write_json};
use crate::transcripcion::one_line;

/// Los mandos, dentro de la carpeta de estado de Tsuba. Ahí va también el traspaso de cada uno, en `<id>.md`.
pub const DIR: &str = "taisho";

/// A quién se eligió en cada uno.
pub const ELECCION: &str = "taisho/eleccion";

/// Con este contexto usado, de 0 a 1, toca pasar el mando.
pub const POCO: f32 = 0.8;

/// Lo que espera una oferta a que alguien elija, y lo que espera una elección a que alguien tome el mando.
pub const ESPERA: Duration = Duration::from_secs(600);

/// De que la oferta vence a que se cierra sola: lo que tiene el plugin para elegir al agente libre con más contexto.
const GRACIA: Duration = Duration::from_secs(10);

/// Cada cuánto se releen los archivos con `--vigila` y con `--relevo`.
const VIGILA: Duration = Duration::from_secs(5);
const OFRECE: Duration = Duration::from_secs(1);

/// Lo que se dice a quien queda al mando si su línea de estado no pasa por Tsuba: si no, nadie se entera de que
/// `--vigila` no puede avisar del contexto.
const A_CIEGAS: &str =
    "No sé cuánto contexto usa esta sesión, así que --vigila no te avisará cuando quede poco.
La persona lo arregla si abre Claude Code con `claude` en un panel de Tsuba.";

/// Quién dirige y qué planes lleva. Las horas son segundos desde la época.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mando {
    pub title: String,
    /// La carpeta del proyecto.
    pub root: PathBuf,
    /// La sesión de Claude Code que manda.
    pub session: String,
    /// Las que mandaron antes.
    #[serde(default)]
    pub antes: Vec<String>,
    /// Los ids de sus avances.
    pub plans: Vec<String>,
    pub started: u64,
    pub updated: u64,
    /// Cuándo lo tomó la que manda, si no lo creó ella.
    #[serde(default)]
    pub tomado: Option<u64>,
    #[serde(default)]
    pub relevo: Option<Relevo>,
}

/// El mando, ofrecido a quien lo tome.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Relevo {
    pub traspaso: PathBuf,
    pub desde: u64,
    /// Nadie eligió a tiempo.
    #[serde(default)]
    pub vencido: bool,
}

/// A quién se le pasa el mando. `desde` es el del relevo que contesta: con otro, no cuenta.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Eleccion {
    pub desde: u64,
    pub a: A,
    pub at: u64,
}

impl Eleccion {
    /// Si en `ahora` se espera a que alguien tome el mando: se eligió a uno y todavía tiene tiempo.
    pub fn vigente(&self, ahora: u64) -> bool {
        self.a != A::Nadie && !paso_ya(self.at, ESPERA, ahora)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum A {
    /// Uno nuevo, en una pestaña que abre Tsuba.
    Nuevo,
    /// Una sesión que ya está abierta.
    Agente {
        session: String,
        name: Option<String>,
        dir: PathBuf,
    },
    Nadie,
}

/// El mando `id`. Uno que no se entiende es como si no estuviera.
pub fn leer(state_dir: &Path, id: &str) -> Option<Mando> {
    let mut m: Mando = leer_json(&state_dir.join(DIR), id)?;
    m.title = one_line(&m.title, MAX_TEXTO);
    m.plans.retain(|p| file_name(p).is_some());
    sin_repetir(&mut m.plans);
    m.plans.truncate(MAX_PLANES);
    Some(m)
}

/// Un id repetido cuenta una vez, en su primer lugar.
fn sin_repetir(plans: &mut Vec<String>) {
    let mut vistos = BTreeSet::new();
    plans.retain(|p| vistos.insert(p.clone()));
}

/// Todos, con su id y en ese orden; los rotos se saltan.
pub fn todos(state_dir: &Path) -> Vec<(String, Mando)> {
    let dentro = fs::read_dir(state_dir.join(DIR));
    let mut todos: Vec<_> = dentro
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let nombre = e.ok()?.file_name().into_string().ok()?;
            let id = nombre.strip_suffix(".json")?;
            Some((id.to_owned(), leer(state_dir, id)?))
        })
        .collect();
    todos.sort_by(|(a, _), (b, _)| a.cmp(b));
    todos
}

/// La última elección del mando `id`, aunque sea la de un relevo de antes.
pub fn eleccion(state_dir: &Path, id: &str) -> Option<Eleccion> {
    let mut e: Eleccion = leer_json(&state_dir.join(ELECCION), id)?;
    if let A::Agente { name, .. } = &mut e.a {
        *name = name.take().map(|n| one_line(&n, MAX_TEXTO));
    }
    Some(e)
}

/// Guarda la elección `e` del mando `id`, en lugar de la que hubiera: un clic después de «Nadie» también cuenta.
pub fn elegir(state_dir: &Path, id: &str, e: &Eleccion) -> io::Result<()> {
    let candado = candado(state_dir)?;
    escribir(&state_dir.join(ELECCION), id, e)?;
    drop(candado);
    tocar(&state_dir.join(SOCK));
    Ok(())
}

fn leer_json<T: for<'de> Deserialize<'de>>(dir: &Path, id: &str) -> Option<T> {
    let path = dir.join(format!("{}.json", file_name(id)?));
    // Solo si es un archivo: abrir una FIFO esperaría para siempre.
    let bytes = path.is_file().then(|| read_upto(&path, MAX_FILE))??;
    serde_json::from_slice(&bytes).ok()
}

fn escribir(dir: &Path, id: &str, v: &impl Serialize) -> io::Result<()> {
    let id = file_name(id).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "id"))?;
    write_json(dir, id, &serde_json::to_vec_pretty(v)?)
}

/// El de la carpeta de los mandos: quien cambia uno o su elección lee lo que dejó el anterior. Se suelta al cerrarse.
fn candado(state_dir: &Path) -> io::Result<File> {
    let dir = state_dir.join(DIR);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let candado = File::open(&dir)?;
    candado.lock()?;
    Ok(candado)
}

/// Lo que se pidió, del mando `mando`.
#[derive(Debug, PartialEq)]
pub struct Pedido {
    mando: String,
    pub forma: Forma,
}

#[derive(Debug, PartialEq)]
pub enum Forma {
    /// Lo crea o lo cambia con el contrato del stdin.
    Guarda,
    Vigila,
    Relevo(PathBuf),
    Toma {
        sin_relevo: bool,
    },
}

/// Lee `--mando <id> [--vigila | --relevo <archivo> | --tomar [--sin-relevo]]`. El error dice qué falta.
pub fn pedido(mut args: impl Iterator<Item = String>) -> Result<Pedido, String> {
    let (mut mando, mut forma, mut sin_relevo) = (None, Forma::Guarda, false);
    while let Some(clave) = args.next() {
        let mut valor = || args.next().ok_or(format!("a {clave} le falta su valor"));
        let pide = match clave.as_str() {
            "--mando" => {
                mando = Some(valor()?);
                continue;
            }
            "--sin-relevo" => {
                sin_relevo = true;
                continue;
            }
            "--vigila" => Forma::Vigila,
            "--relevo" => Forma::Relevo(valor()?.into()),
            "--tomar" => Forma::Toma { sin_relevo: false },
            _ => return Err(format!("no conozco {clave}")),
        };
        if forma != Forma::Guarda {
            return Err("--vigila, --relevo y --tomar van de a uno".into());
        }
        forma = pide;
    }
    if sin_relevo {
        if !matches!(forma, Forma::Toma { .. }) {
            return Err("--sin-relevo solo va con --tomar".into());
        }
        forma = Forma::Toma { sin_relevo };
    }
    // El id es un nombre de archivo: así no sale de su carpeta.
    let mando = mando
        .filter(|id| file_name(id).is_some())
        .ok_or("falta --mando, o su id no es solo de letras, números, «-» y «_»")?;
    Ok(Pedido { mando, forma })
}

/// Hace lo que dice `pedido` por la sesión `yo`, que corre en `root`. `stdin` es el contrato, si lo pide. Devuelve lo que
/// Claude tiene que leer; el error dice por qué no se pudo. Con `--vigila` y `--relevo` no vuelve hasta que haya algo que
/// decir.
pub fn correr(
    pedido: &Pedido,
    stdin: &[u8],
    state_dir: &Path,
    yo: &str,
    root: &Path,
) -> Result<Option<String>, String> {
    let id = &pedido.mando;
    let ahora = epoca(SystemTime::now());
    match &pedido.forma {
        Forma::Guarda => guardar(state_dir, id, yo, stdin, root, ahora),
        Forma::Vigila => esperar(VIGILA, |ahora| {
            let m = leer(state_dir, id).ok_or_else(|| no_hay(id))?;
            let e = eleccion(state_dir, id);
            let usado = usado(state_dir, yo);
            Ok(vigila(state_dir, id, &m, yo, usado, e.as_ref(), ahora))
        }),
        Forma::Relevo(traspaso) => {
            let mut oferta = ofrecer(state_dir, id, yo, traspaso, ahora)?;
            esperar(OFRECE, |ahora| oferta.paso(state_dir, id, yo, ahora))
        }
        Forma::Toma { sin_relevo } => tomar(state_dir, id, yo, *sin_relevo, ahora).map(Some),
    }
}

/// Repite `paso`, con la hora, hasta que diga algo.
fn esperar(
    cada: Duration,
    mut paso: impl FnMut(u64) -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    loop {
        if let Some(dice) = paso(epoca(SystemTime::now()))? {
            return Ok(Some(dice));
        }
        thread::sleep(cada);
    }
}

fn no_hay(id: &str) -> String {
    format!("no hay un mando «{id}»: créalo primero con su contrato por el stdin")
}

/// Lo que se le dice a una sesión que no manda.
pub fn ajeno(id: &str) -> String {
    format!("El mando «{id}» ya es de otra sesión. No sigas.")
}

fn no_pude(err: io::Error) -> String {
    format!("no pude guardar: {err}")
}

/// Lo que llega por el stdin.
#[derive(Deserialize)]
struct Contrato {
    title: String,
    plans: Vec<String>,
}

fn contrato(stdin: &[u8]) -> Result<Contrato, String> {
    let mut c: Contrato = serde_json::from_slice(stdin)
        .map_err(|_| "lo del stdin no es un contrato: un objeto con «title» y su lista «plans»")?;
    let largo = c.title.chars().count();
    c.title = one_line(&c.title, MAX_TEXTO);
    if c.title.is_empty() || largo > MAX_TEXTO {
        return Err(format!("«title» va de 1 a {MAX_TEXTO} letras"));
    }
    sin_repetir(&mut c.plans);
    if c.plans.len() > MAX_PLANES {
        return Err(format!("un mando lleva hasta {MAX_PLANES} planes"));
    }
    if let Some(p) = c.plans.iter().find(|p| file_name(p).is_none()) {
        return Err(format!(
            "«{p}» no es el id de un plan: solo letras, números, «-» y «_»"
        ));
    }
    Ok(c)
}

/// Crea el mando en `root`, o le cambia el título y los planes si ya es de `yo`. Al crearlo devuelve `A_CIEGAS`, si toca.
fn guardar(
    state_dir: &Path,
    id: &str,
    yo: &str,
    stdin: &[u8],
    root: &Path,
    ahora: u64,
) -> Result<Option<String>, String> {
    let Contrato { title, plans } = contrato(stdin)?;
    let candado = candado(state_dir).map_err(no_pude)?;
    let antes = leer(state_dir, id);
    let nuevo = antes.is_none();
    let m = match antes {
        Some(m) if m.session != yo => return Err(ajeno(id)),
        Some(m) => Mando {
            title,
            plans,
            updated: ahora,
            ..m
        },
        None => Mando {
            title,
            root: root.to_path_buf(),
            session: yo.to_owned(),
            antes: Vec::new(),
            plans,
            started: ahora,
            updated: ahora,
            tomado: None,
            relevo: None,
        },
    };
    escribir(&state_dir.join(DIR), id, &m).map_err(no_pude)?;
    drop(candado);
    tocar(&state_dir.join(SOCK));
    let a_ciegas = nuevo && captura(state_dir, yo).is_none();
    Ok(a_ciegas.then(|| A_CIEGAS.into()))
}

/// `yo` queda al mando, si se ofreció o si `sin_relevo` (quien mandaba ya no está).
fn tomar(
    state_dir: &Path,
    id: &str,
    yo: &str,
    sin_relevo: bool,
    ahora: u64,
) -> Result<String, String> {
    let candado = candado(state_dir).map_err(no_pude)?;
    let mut m = leer(state_dir, id).ok_or_else(|| no_hay(id))?;
    let relevo = m.relevo.take();
    if relevo.is_none() && !sin_relevo {
        return Err(format!(
            "El mando «{id}» no está ofrecido. Pregúntale a la persona: --tomar --sin-relevo va solo si ella lo pide \
             porque quien mandaba ya no está."
        ));
    }
    m.antes.push(std::mem::replace(&mut m.session, yo.into()));
    // Quien vuelve a mandar ya no es de las de antes.
    m.antes.retain(|s| s != yo);
    m.tomado = Some(ahora);
    m.updated = ahora;
    escribir(&state_dir.join(DIR), id, &m).map_err(no_pude)?;
    olvidar(state_dir, id);
    drop(candado);
    tocar(&state_dir.join(SOCK));
    let mut dice = match relevo {
        Some(r) => format!("Tienes el mando «{id}». Traspaso: {}", r.traspaso.display()),
        None => format!("Tienes el mando «{id}»."),
    };
    if captura(state_dir, yo).is_none() {
        dice = format!("{dice}\n{A_CIEGAS}");
    }
    Ok(dice)
}

/// Borra la elección, que ya no contesta nada. Si no se puede, su `desde` tampoco es el de ahora.
fn olvidar(state_dir: &Path, id: &str) {
    let _ = fs::remove_file(state_dir.join(ELECCION).join(format!("{id}.json")));
}

/// Lo que espera `--relevo`.
#[derive(Debug)]
struct Oferta {
    /// El de su relevo.
    desde: u64,
    /// Cuándo la dio por vencida. Se cuenta desde ahí y no desde `desde`: una Mac que durmió despierta con los dos
    /// plazos pasados, y el plugin también necesita su tiempo para elegir.
    vencio: Option<u64>,
}

/// Ofrece el mando, con el traspaso ya escrito en `traspaso`. Si alguien contestó la oferta que ya estaba y nadie lo
/// había leído, se queda esa.
fn ofrecer(
    state_dir: &Path,
    id: &str,
    yo: &str,
    traspaso: &Path,
    ahora: u64,
) -> Result<Oferta, String> {
    let traspaso = std::path::absolute(traspaso)
        .ok()
        .filter(|t| t.is_file())
        .ok_or_else(|| format!("no existe el traspaso {}", traspaso.display()))?;
    let candado = candado(state_dir).map_err(no_pude)?;
    let mut m = leer(state_dir, id).ok_or_else(|| no_hay(id))?;
    if m.session != yo {
        return Err(ajeno(id));
    }
    let e = eleccion(state_dir, id);
    if let Some((r, e)) = respuesta(&m, e.as_ref())
        && e.vigente(ahora)
    {
        return Ok(Oferta {
            desde: r.desde,
            vencio: None,
        });
    }
    m.relevo = Some(Relevo {
        traspaso,
        desde: ahora,
        vencido: false,
    });
    m.updated = ahora;
    escribir(&state_dir.join(DIR), id, &m).map_err(no_pude)?;
    olvidar(state_dir, id);
    drop(candado);
    tocar(&state_dir.join(SOCK));
    Ok(Oferta {
        desde: ahora,
        vencio: None,
    })
}

/// El relevo ofrecido y la elección que lo contesta. Una de otro relevo no cuenta.
pub fn respuesta<'a>(m: &'a Mando, e: Option<&'a Eleccion>) -> Option<(&'a Relevo, &'a Eleccion)> {
    let (r, e) = (m.relevo.as_ref()?, e?);
    (r.desde == e.desde).then_some((r, e))
}

/// Si en `ahora` ya pasó `plazo` desde `desde`.
fn paso_ya(desde: u64, plazo: Duration, ahora: u64) -> bool {
    ahora.saturating_sub(desde) >= plazo.as_secs()
}

/// Lo que sigue con una oferta.
enum Sigue {
    Espera,
    /// Nadie eligió a tiempo: que el plugin elija.
    Vence,
    /// Tampoco el plugin.
    Cierra,
    /// No hay nadie libre: se ofrece otra vez.
    Renueva,
    Acaba(String),
}

/// En qué va la oferta `o` del mando `m`, con su elección `e`.
fn ofrece(id: &str, m: &Mando, yo: &str, e: Option<&Eleccion>, o: &Oferta, ahora: u64) -> Sigue {
    if m.session != yo {
        return Sigue::Acaba(ajeno(id));
    }
    if m.relevo.as_ref().is_none_or(|r| r.desde != o.desde) {
        return Sigue::Acaba("Esta oferta ya no vale: se retiró o hay otra más nueva.".into());
    }
    if let Some((r, e)) = respuesta(m, e) {
        return dice(id, r, &e.a).map_or(Sigue::Renueva, Sigue::Acaba);
    }
    match o.vencio {
        None if paso_ya(o.desde, ESPERA, ahora) => Sigue::Vence,
        Some(vencio) if paso_ya(vencio, GRACIA, ahora) => Sigue::Cierra,
        _ => Sigue::Espera,
    }
}

impl Oferta {
    /// Relee el mando y su elección, y hace lo que sigue. Devuelve lo que hay que decir si ya terminó.
    fn paso(
        &mut self,
        state_dir: &Path,
        id: &str,
        yo: &str,
        ahora: u64,
    ) -> Result<Option<String>, String> {
        let m = leer(state_dir, id).ok_or_else(|| no_hay(id))?;
        let e = eleccion(state_dir, id);
        match ofrece(id, &m, yo, e.as_ref(), self, ahora) {
            Sigue::Espera => Ok(None),
            Sigue::Vence => {
                vencer(state_dir, id, self.desde, ahora).map_err(no_pude)?;
                self.vencio = Some(ahora);
                Ok(None)
            }
            Sigue::Cierra => {
                cerrar(state_dir, id, self.desde, ahora).map_err(no_pude)?;
                // La elección se relee en el paso que sigue: alguien pudo elegir justo antes de cerrarla.
                Ok(None)
            }
            Sigue::Renueva => {
                self.renovar(state_dir, id, ahora).map_err(no_pude)?;
                Ok(None)
            }
            Sigue::Acaba(dice) => Ok(Some(dice)),
        }
    }

    /// Ofrece el mando otra vez, con el mismo traspaso, si la oferta sigue siendo la del mando y nadie eligió después
    /// del «Nadie». Si no, el paso que sigue lo lee y lo dice.
    fn renovar(&mut self, state_dir: &Path, id: &str, ahora: u64) -> io::Result<()> {
        let candado = candado(state_dir)?;
        let Some(mut m) = leer(state_dir, id) else {
            return Ok(());
        };
        let Some(r) = m.relevo.as_mut().filter(|r| r.desde == self.desde) else {
            return Ok(());
        };
        if eleccion(state_dir, id).is_some_and(|e| e.desde == self.desde && e.a != A::Nadie) {
            return Ok(());
        }
        r.desde = ahora;
        r.vencido = false;
        m.updated = ahora;
        escribir(&state_dir.join(DIR), id, &m)?;
        olvidar(state_dir, id);
        drop(candado);
        tocar(&state_dir.join(SOCK));
        *self = Oferta {
            desde: ahora,
            vencio: None,
        };
        Ok(())
    }
}

/// Pone `vencido` en la oferta `desde`, si sigue siendo la del mando.
fn vencer(state_dir: &Path, id: &str, desde: u64, ahora: u64) -> io::Result<()> {
    let candado = candado(state_dir)?;
    let Some(mut m) = leer(state_dir, id) else {
        return Ok(());
    };
    let Some(r) = m.relevo.as_mut().filter(|r| r.desde == desde) else {
        return Ok(());
    };
    r.vencido = true;
    m.updated = ahora;
    escribir(&state_dir.join(DIR), id, &m)?;
    drop(candado);
    tocar(&state_dir.join(SOCK));
    Ok(())
}

/// Contesta con «Nadie» la oferta `desde`, si nadie la contestó.
fn cerrar(state_dir: &Path, id: &str, desde: u64, ahora: u64) -> io::Result<()> {
    let candado = candado(state_dir)?;
    if eleccion(state_dir, id).is_some_and(|e| e.desde == desde) {
        return Ok(());
    }
    let nadie = Eleccion {
        desde,
        a: A::Nadie,
        at: ahora,
    };
    escribir(&state_dir.join(ELECCION), id, &nadie)?;
    drop(candado);
    tocar(&state_dir.join(SOCK));
    Ok(())
}

/// Lo que dice `--relevo` cuando se eligió `a`; sin nadie, nada: despertaría a quien manda cada 10 minutos. El mensaje que
/// hay que mandar va solo en la última línea, sin punto: es para copiarlo tal cual, y termina en una ruta.
fn dice(id: &str, r: &Relevo, a: &A) -> Option<String> {
    let mensaje = format!(
        "Toma el mando {id} con el skill tsuba:taisho. Traspaso: {}",
        r.traspaso.display()
    );
    let dice = match a {
        A::Nuevo => "Eligió un agente nuevo. Tsuba le abrió la pestaña con el comando escrito: falta que la persona dé \
                     Enter. Díselo."
            .into(),
        A::Agente { name, dir, .. } => match name.as_deref().filter(|n| !n.is_empty()) {
            Some(name) => format!("Pásale el mando a «{name}» con SendMessage:\n{mensaje}"),
            None => format!(
                "Pásale el mando al agente de {}; búscalo con ListAgents y escríbele con SendMessage:\n{mensaje}",
                one_line(&dir.to_string_lossy(), MAX_TEXTO)
            ),
        },
        A::Nadie => return None,
    };
    Some(dice)
}

/// Lo que dice `--vigila` a `yo`, si ya hay algo que decir: con `usado` de su contexto, de 0 a 1, y la elección `e`.
fn vigila(
    state_dir: &Path,
    id: &str,
    m: &Mando,
    yo: &str,
    usado: Option<f32>,
    e: Option<&Eleccion>,
    ahora: u64,
) -> Option<String> {
    if m.session != yo {
        return Some(ajeno(id));
    }
    if let Some(usado) = usado.filter(|u| *u >= POCO && m.relevo.is_none()) {
        let queda = ((1.0 - usado) * 100.0).round().max(0.0);
        let traspaso = state_dir.join(DIR).join(format!("{id}.md"));
        return Some(format!(
            "Te queda {queda} % de contexto. Escribe el traspaso en {} y corre --relevo.",
            traspaso.display()
        ));
    }
    respuesta(m, e)
        .filter(|(_, e)| paso_ya(e.at, ESPERA, ahora))
        .map(|_| "Nadie tomó el mando. Corre --relevo otra vez.".into())
}

/// El contexto que ha usado la sesión `yo`, de 0 a 1, según su línea de estado.
fn usado(state_dir: &Path, yo: &str) -> Option<f32> {
    captura(state_dir, yo)?.ctx_used
}

/// Lo último que dijo la línea de estado de la sesión `yo`. Recién abierta, todavía sin contexto.
fn captura(state_dir: &Path, yo: &str) -> Option<Capture> {
    let path = state_dir
        .join(lineas::DIR)
        .join(format!("{}.json", file_name(yo)?));
    lineas::load(&read_upto(&path, MAX_FILE)?, SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "kiosko";
    /// Cuándo empieza cada prueba.
    const T0: u64 = 1_797_000_000;

    /// Una carpeta de estado propia y vacía: las pruebas corren en paralelo.
    struct Casa(PathBuf);

    impl Casa {
        fn new(name: &str) -> Casa {
            let dir =
                std::env::temp_dir().join(format!("tsuba-mando-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Casa(dir)
        }

        /// Con un mando de la sesión «ana».
        fn con_mando(name: &str) -> Casa {
            let casa = Casa::new(name);
            casa.guarda("ana", r#"{"title":"Kiosko","plans":["uno","dos"]}"#)
                .unwrap();
            casa
        }

        fn guarda(&self, yo: &str, stdin: &str) -> Result<Option<String>, String> {
            guardar(&self.0, ID, yo, stdin.as_bytes(), Path::new("/r/obra"), T0)
        }

        fn mando(&self) -> Mando {
            leer(&self.0, ID).unwrap()
        }

        fn ofrece(&self, ahora: u64) -> Oferta {
            let traspaso = self.0.join("traspaso.md");
            fs::write(&traspaso, "# Sigue la tarea 3").unwrap();
            ofrecer(&self.0, ID, "ana", &traspaso, ahora).unwrap()
        }

        fn elige(&self, desde: u64, a: A, at: u64) {
            elegir(&self.0, ID, &Eleccion { desde, a, at }).unwrap();
        }
    }

    impl Drop for Casa {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn agente(name: Option<&str>) -> A {
        A::Agente {
            session: "beto".into(),
            name: name.map(str::to_owned),
            dir: "/r/kiosko-api".into(),
        }
    }

    #[test]
    fn only_the_one_in_command_changes_it() {
        let casa = Casa::con_mando("solo-quien-manda");
        let antes = casa.mando();
        assert_eq!(
            antes,
            Mando {
                title: "Kiosko".into(),
                root: "/r/obra".into(),
                session: "ana".into(),
                antes: vec![],
                plans: vec!["uno".into(), "dos".into()],
                started: T0,
                updated: T0,
                tomado: None,
                relevo: None,
            }
        );
        let traspaso = casa.0.join("t.md");
        fs::write(&traspaso, "").unwrap();
        let otra = r#"{"title":"Mío","plans":[]}"#;
        for err in [
            casa.guarda("beto", otra).unwrap_err(),
            ofrecer(&casa.0, ID, "beto", &traspaso, T0).unwrap_err(),
        ] {
            assert_eq!(err, "El mando «kiosko» ya es de otra sesión. No sigas.");
        }
        assert_eq!(casa.mando(), antes);

        // Quien manda cambia el título y los planes; cuándo empezó, dónde y lo ofrecido se quedan.
        let oferta = casa.ofrece(T0 + 5);
        let cambio = r#"{"title":"Kiosko y barra","plans":["tres"]}"#;
        guardar(
            &casa.0,
            ID,
            "ana",
            cambio.as_bytes(),
            Path::new("/otra"),
            T0 + 9,
        )
        .unwrap();
        let m = casa.mando();
        assert_eq!(
            (m.title.as_str(), m.plans),
            ("Kiosko y barra", vec!["tres".into()])
        );
        assert_eq!((m.root, m.started, m.updated), (antes.root, T0, T0 + 9));
        assert_eq!(m.relevo.map(|r| r.desde), Some(oferta.desde));
    }

    #[test]
    fn a_contract_it_does_not_understand_changes_nothing() {
        let casa = Casa::con_mando("contrato");
        let antes = casa.mando();
        let largo = "a".repeat(MAX_TEXTO + 1);
        let muchos: Vec<_> = (0..=MAX_PLANES).map(|n| format!(r#""p{n}""#)).collect();
        let muchos = muchos.join(",");
        for (stdin, dice) in [
            ("no es json".into(), "contrato"),
            (r#"{"title":"sin planes"}"#.into(), "contrato"),
            (r#"{"title":"x","plans":[1]}"#.into(), "contrato"),
            (r#"{"title":" ","plans":[]}"#.into(), "title"),
            (format!(r#"{{"title":"{largo}","plans":[]}}"#), "200"),
            (format!(r#"{{"title":"x","plans":[{muchos}]}}"#), "16"),
            (r#"{"title":"x","plans":["../fuera"]}"#.into(), "../fuera"),
        ] {
            let stdin: String = stdin;
            let err = casa.guarda("ana", &stdin).unwrap_err();
            assert!(err.contains(dice), "{stdin}: {err}");
            assert_eq!(casa.mando(), antes, "{stdin}");
        }
    }

    #[test]
    fn a_repeated_plan_counts_once() {
        let casa = Casa::con_mando("repetido");
        // En su primer lugar, y sin gastar los que caben.
        let repetidos = vec![r#""uno""#; MAX_PLANES].join(",");
        let stdin = format!(r#"{{"title":"Kiosko","plans":["dos",{repetidos},"tres","dos"]}}"#);
        casa.guarda("ana", &stdin).unwrap();
        let path = casa.0.join(DIR).join("kiosko.json");
        let guardado: Mando = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(guardado.plans, ["dos", "uno", "tres"]);
        // También en un archivo que los trae repetidos.
        let mut m = guardado;
        m.plans = [vec!["uno".into(); MAX_PLANES], vec!["dos".into()]].concat();
        fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
        assert_eq!(casa.mando().plans, ["uno", "dos"]);
    }

    #[test]
    fn what_is_not_a_file_is_never_opened() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::sync::mpsc;

        // Abrir una FIFO espera a que alguien escriba en ella: el hilo que lee se quedaría ahí.
        let casa = Casa::con_mando("fifo");
        fs::create_dir_all(casa.0.join(ELECCION)).unwrap();
        for fifo in ["taisho/fifo.json", "taisho/eleccion/kiosko.json"] {
            let path = CString::new(casa.0.join(fifo).as_os_str().as_bytes()).unwrap();
            // SAFETY: `path` es una cadena de C que vive hasta que la llamada regresa.
            assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        }
        let dir = casa.0.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let ids: Vec<_> = todos(&dir).into_iter().map(|(id, _)| id).collect();
            let _ = tx.send((ids, eleccion(&dir, ID)));
        });
        let leido = rx.recv_timeout(Duration::from_secs(10));
        assert_eq!(leido, Ok((vec![ID.to_owned()], None)));
    }

    #[test]
    fn what_does_not_fit_is_cut_and_the_broken_are_skipped() {
        let casa = Casa::con_mando("rotos");
        let dir = casa.0.join(DIR);
        let mut m = casa.mando();
        m.title = "a\n".repeat(MAX_TEXTO);
        m.plans = (0..40).map(|n| format!("p{n}")).collect();
        m.plans[0] = "../fuera".into();
        fs::write(dir.join("largo.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        fs::write(dir.join("roto.json"), "{").unwrap();
        fs::write(
            dir.join("con espacio.json"),
            serde_json::to_vec(&m).unwrap(),
        )
        .unwrap();
        fs::write(dir.join("enorme.json"), vec![b' '; MAX_FILE as usize + 1]).unwrap();
        // El traspaso vive en la misma carpeta, y las elecciones en una de adentro.
        fs::write(dir.join("kiosko.md"), "# Traspaso").unwrap();
        casa.elige(T0, A::Nuevo, T0);

        let todos = todos(&casa.0);
        let ids: Vec<&str> = todos.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["kiosko", "largo"]);
        let largo = &todos[1].1;
        assert_eq!(largo.title.chars().count(), MAX_TEXTO);
        assert!(!largo.title.contains('\n'));
        assert_eq!(largo.plans.len(), MAX_PLANES);
        assert_eq!(largo.plans[0], "p1");

        fs::write(casa.0.join(ELECCION).join("kiosko.json"), "[]").unwrap();
        assert_eq!(eleccion(&casa.0, ID), None);
        assert_eq!(
            (leer(&casa.0, "../x"), eleccion(&casa.0, "../x")),
            (None, None)
        );
        let e = Eleccion {
            desde: T0,
            a: A::Nuevo,
            at: T0,
        };
        assert!(elegir(&casa.0, "../x", &e).is_err());
    }

    #[test]
    fn a_dead_taisho_can_be_replaced() {
        let casa = Casa::con_mando("muerto");
        let err = tomar(&casa.0, ID, "beto", false, T0 + 1).unwrap_err();
        assert_eq!(
            err,
            "El mando «kiosko» no está ofrecido. Pregúntale a la persona: --tomar --sin-relevo va solo si ella lo pide \
             porque quien mandaba ya no está."
        );
        assert_eq!(casa.mando().session, "ana");
        tomar(&casa.0, ID, "beto", true, T0 + 1).unwrap();
        let m = casa.mando();
        assert_eq!((m.session.as_str(), m.antes), ("beto", vec!["ana".into()]));
        assert_eq!((m.tomado, m.started), (Some(T0 + 1), T0));
    }

    #[test]
    fn the_command_can_come_back() {
        let casa = Casa::con_mando("vuelve");
        let oferta = casa.ofrece(T0);
        casa.elige(oferta.desde, agente(None), T0 + 3);
        let dice = tomar(&casa.0, ID, "beto", false, T0 + 9).unwrap();
        assert!(dice.contains("traspaso.md"), "{dice}");
        assert_eq!(casa.mando().relevo, None);
        // La elección se fue con el relevo.
        assert_eq!(eleccion(&casa.0, ID), None);
        // De vuelta a la primera, que ya no es de las de antes.
        tomar(&casa.0, ID, "ana", true, T0 + 20).unwrap();
        let m = casa.mando();
        assert_eq!((m.session.as_str(), m.antes), ("ana", vec!["beto".into()]));
        // Tomar lo que ya es suyo no la pone entre las de antes.
        tomar(&casa.0, ID, "ana", true, T0 + 30).unwrap();
        assert_eq!(casa.mando().antes, ["beto"]);
    }

    /// Lo que dice `--vigila` de `m` con lo que se ha usado.
    fn usando(m: &Mando, usado: Option<f32>) -> Option<String> {
        vigila(Path::new("/e"), ID, m, "ana", usado, None, T0)
    }

    #[test]
    fn the_watch_ends_at_twenty_percent_left() {
        let casa = Casa::con_mando("vigila");
        let m = casa.mando();
        assert_eq!(usando(&m, None), None);
        assert_eq!(usando(&m, Some(0.79)), None);
        assert_eq!(
            usando(&m, Some(0.80)).unwrap(),
            "Te queda 20 % de contexto. Escribe el traspaso en /e/taisho/kiosko.md y corre --relevo."
        );
        assert!(usando(&m, Some(1.3)).unwrap().starts_with("Te queda 0 %"));
        // Con el relevo ya ofrecido, no hay nada que pedirle.
        casa.ofrece(T0);
        assert_eq!(usando(&casa.mando(), Some(0.95)), None);

        // El contexto sale de la captura de su línea de estado.
        assert_eq!(usado(&casa.0, "ana"), None);
        let stdin = br#"{"session_id":"ana","context_window":{"used_percentage":80}}"#;
        let captura = lineas::parse(stdin).unwrap();
        lineas::save(&captura, &casa.0.join(lineas::DIR)).unwrap();
        assert_eq!(usado(&casa.0, "ana"), Some(POCO));
        assert_eq!(usado(&casa.0, "../ana"), None);
    }

    #[test]
    fn the_watch_ends_when_another_leads() {
        let casa = Casa::con_mando("otra");
        tomar(&casa.0, ID, "beto", true, T0).unwrap();
        assert_eq!(
            usando(&casa.mando(), Some(0.9)).unwrap(),
            "El mando «kiosko» ya es de otra sesión. No sigas."
        );
    }

    #[test]
    fn the_watch_says_when_nobody_took_it() {
        let casa = Casa::con_mando("nadie-tomo");
        let oferta = casa.ofrece(T0);
        casa.elige(oferta.desde, agente(Some("barra")), T0 + 30);
        let dice = |ahora| {
            let e = eleccion(&casa.0, ID);
            vigila(&casa.0, ID, &casa.mando(), "ana", None, e.as_ref(), ahora)
        };
        assert_eq!(dice(T0 + 30 + 599), None);
        assert_eq!(
            dice(T0 + 30 + 601).unwrap(),
            "Nadie tomó el mando. Corre --relevo otra vez."
        );
        // La de una oferta de antes no cuenta, ni con un relevo nuevo ni sin ninguno.
        casa.elige(oferta.desde - 1, A::Nuevo, T0);
        assert_eq!(dice(T0 + 5000), None);
        tomar(&casa.0, ID, "ana", false, T0 + 60).unwrap();
        casa.elige(oferta.desde, A::Nuevo, T0);
        assert_eq!(dice(T0 + 5000), None);
    }

    #[test]
    fn an_old_choice_does_not_answer_a_new_offer() {
        let casa = Casa::con_mando("vieja");
        let mut oferta = casa.ofrece(T0);
        casa.elige(oferta.desde - 1, A::Nuevo, T0);
        assert_eq!(oferta.paso(&casa.0, ID, "ana", T0 + 1).unwrap(), None);
        casa.elige(oferta.desde, A::Nuevo, T0 + 2);
        assert_eq!(
            oferta.paso(&casa.0, ID, "ana", T0 + 2).unwrap().unwrap(),
            "Eligió un agente nuevo. Tsuba le abrió la pestaña con el comando escrito: falta que la persona dé Enter. Díselo."
        );
    }

    #[test]
    fn the_offer_says_who_was_chosen() {
        let casa = Casa::con_mando("quien");
        let mut oferta = casa.ofrece(T0);
        let mensaje = format!(
            "Toma el mando kiosko con el skill tsuba:taisho. Traspaso: {}",
            casa.0.join("traspaso.md").display()
        );
        for (a, dice) in [
            (
                agente(Some("barra")),
                format!("Pásale el mando a «barra» con SendMessage:\n{mensaje}"),
            ),
            (
                agente(None),
                format!(
                    "Pásale el mando al agente de /r/kiosko-api; búscalo con ListAgents y escríbele con SendMessage:\n{mensaje}"
                ),
            ),
            (
                A::Agente {
                    session: "beto".into(),
                    name: None,
                    dir: format!("/r/a\nb{}", "c".repeat(MAX_TEXTO)).into(),
                },
                format!(
                    "Pásale el mando al agente de /r/a b{}…; búscalo con ListAgents y escríbele con SendMessage:\n{mensaje}",
                    "c".repeat(MAX_TEXTO - 7)
                ),
            ),
        ] {
            casa.elige(oferta.desde, a, T0 + 1);
            let dicho = oferta.paso(&casa.0, ID, "ana", T0 + 1).unwrap();
            assert_eq!(dicho, Some(dice));
        }
    }

    #[test]
    fn the_offer_expires_and_closes_alone() {
        let casa = Casa::con_mando("vence");
        let mut oferta = casa.ofrece(T0);
        let mut paso = |ahora| oferta.paso(&casa.0, ID, "ana", ahora).unwrap();
        let vencido = || casa.mando().relevo.unwrap().vencido;
        assert_eq!((paso(T0 + 599), vencido()), (None, false));
        assert_eq!((paso(T0 + 600), vencido()), (None, true));
        assert_eq!(paso(T0 + 609), None);
        assert_eq!(eleccion(&casa.0, ID), None);
        assert_eq!(paso(T0 + 610), None);
        assert_eq!(
            eleccion(&casa.0, ID),
            Some(Eleccion {
                desde: T0,
                a: A::Nadie,
                at: T0 + 610
            })
        );
    }

    #[test]
    fn with_nobody_free_it_offers_again_and_says_nothing() {
        let casa = Casa::con_mando("otra-vuelta");
        let mut oferta = casa.ofrece(T0);
        let traspaso = casa.mando().relevo.unwrap().traspaso;
        let mut paso = |ahora| oferta.paso(&casa.0, ID, "ana", ahora).unwrap();
        // La primera la cierra el plugin; la segunda, el propio comando.
        paso(T0 + 600);
        casa.elige(T0, A::Nadie, T0 + 601);
        let mut desde = T0 + 602;
        for _ in 0..2 {
            assert_eq!(paso(desde), None);
            let nueva = Relevo {
                traspaso: traspaso.clone(),
                desde,
                vencido: false,
            };
            assert_eq!(casa.mando().relevo, Some(nueva));
            assert_eq!(eleccion(&casa.0, ID), None);
            // Con sus 10 minutos y los 10 s del plugin, como la primera.
            assert_eq!(paso(desde + 599), None);
            assert!(!casa.mando().relevo.unwrap().vencido);
            assert_eq!(paso(desde + 600), None);
            assert!(casa.mando().relevo.unwrap().vencido);
            assert_eq!(paso(desde + 609), None);
            assert_eq!(eleccion(&casa.0, ID), None);
            assert_eq!(paso(desde + 610), None);
            assert_eq!(eleccion(&casa.0, ID).map(|e| e.a), Some(A::Nadie));
            desde += 611;
        }
        // Un clic después de «Nadie» cuenta: no se vuelve a ofrecer.
        let ultima = desde - 611;
        casa.elige(ultima, A::Nuevo, desde);
        assert!(paso(desde).unwrap().starts_with("Eligió un agente nuevo."));
        assert_eq!(casa.mando().relevo.unwrap().desde, ultima);
    }

    #[test]
    fn offering_again_respects_what_changed_meanwhile() {
        // Lo que pasa entre que se lee el «Nadie» y que se vuelve a ofrecer.
        let casa = Casa::con_mando("mientras");
        let mut oferta = casa.ofrece(T0);
        let mut renueva = |ahora| {
            let antes = casa.mando();
            oferta.renovar(&casa.0, ID, ahora).unwrap();
            assert_eq!(casa.mando(), antes);
            oferta.paso(&casa.0, ID, "ana", ahora).unwrap().unwrap()
        };
        // Alguien elige: cuenta.
        casa.elige(T0, A::Nuevo, T0 + 610);
        assert!(renueva(T0 + 611).starts_with("Eligió un agente nuevo."));
        assert_eq!(eleccion(&casa.0, ID).map(|e| e.a), Some(A::Nuevo));
        // Se ofrece otra, se retira o la toma otra sesión: la vieja termina sin tocar nada.
        casa.elige(T0, A::Nadie, T0 + 612);
        casa.ofrece(T0 + 620);
        assert!(renueva(T0 + 621).contains("ya no vale"));
        tomar(&casa.0, ID, "ana", false, T0 + 630).unwrap();
        assert!(renueva(T0 + 631).contains("ya no vale"));
        tomar(&casa.0, ID, "beto", true, T0 + 640).unwrap();
        assert!(renueva(T0 + 641).contains("ya es de otra sesión"));
    }

    #[test]
    fn a_sleeping_mac_still_gives_the_plugin_its_time() {
        // Despierta mucho después: entre que vence y que se cierra siguen pasando 10 s.
        let casa = Casa::con_mando("dormida");
        let mut oferta = casa.ofrece(T0);
        let mut paso = |ahora| oferta.paso(&casa.0, ID, "ana", ahora).unwrap();
        assert_eq!(paso(T0 + 9000), None);
        assert_eq!(paso(T0 + 9009), None);
        assert_eq!(eleccion(&casa.0, ID), None);
        assert_eq!(paso(T0 + 9010), None);
        assert_eq!(eleccion(&casa.0, ID).map(|e| e.a), Some(A::Nadie));
    }

    #[test]
    fn a_choice_made_in_time_is_not_lost() {
        let casa = Casa::con_mando("a-tiempo");
        let oferta = casa.ofrece(T0);
        let otra_vez = |ahora| casa.ofrece(ahora).desde;
        // Elegida cuando ya nadie esperaba: la contesta, sin una oferta nueva.
        casa.elige(oferta.desde, A::Nuevo, T0 + 700);
        assert_eq!(otra_vez(T0 + 700 + 599), T0);
        assert_eq!(eleccion(&casa.0, ID).unwrap().a, A::Nuevo);
        // De hace 10 minutos ya no: oferta nueva, sin vencer y sin elección.
        vencer(&casa.0, ID, T0, T0 + 1300).unwrap();
        assert_eq!(otra_vez(T0 + 700 + 600), T0 + 1300);
        assert!(!casa.mando().relevo.unwrap().vencido);
        assert_eq!(eleccion(&casa.0, ID), None);
        // «Nadie» tampoco contesta.
        casa.elige(T0 + 1300, A::Nadie, T0 + 1301);
        assert_eq!(otra_vez(T0 + 1302), T0 + 1302);
        // Ni una de otra oferta.
        casa.elige(T0, A::Nuevo, T0 + 1303);
        assert_eq!(otra_vez(T0 + 1304), T0 + 1304);
    }

    #[test]
    fn an_offer_ends_when_it_is_no_longer_the_one() {
        let casa = Casa::con_mando("otra-oferta");
        let mut vieja = casa.ofrece(T0);
        let mut nueva = casa.ofrece(T0 + 60);
        // La vieja termina sin tocar la nueva.
        let dice = vieja.paso(&casa.0, ID, "ana", T0 + 9000).unwrap();
        assert!(dice.unwrap().contains("ya no vale"));
        assert!(!casa.mando().relevo.unwrap().vencido);
        // Alguien lo tomó sin que nadie eligiera.
        tomar(&casa.0, ID, "beto", false, T0 + 70).unwrap();
        assert_eq!(
            nueva.paso(&casa.0, ID, "ana", T0 + 71).unwrap().unwrap(),
            "El mando «kiosko» ya es de otra sesión. No sigas."
        );
    }

    #[test]
    fn the_handoff_has_to_exist() {
        let casa = Casa::con_mando("traspaso");
        for path in [casa.0.join("nada.md"), casa.0.clone()] {
            let err = ofrecer(&casa.0, ID, "ana", &path, T0).unwrap_err();
            assert!(err.contains(&path.display().to_string()), "{err}");
        }
        assert_eq!(casa.mando().relevo, None);
    }
}
