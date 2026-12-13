//! `tsuba-agentes avance`: con lo que un agente dice en qué va su plan. Siempre escribe el archivo del plan en la
//! carpeta de estado (avance.rs lo lee) y luego toca el socket del plugin, para que lo relea al instante. Por el socket
//! no viaja nada: si nadie contesta, el archivo ya quedó.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value};

use crate::avance::{DIR, MAX_FILE};
use crate::estado::local;
use crate::lineas::{file_name, read_upto, write_json};
use crate::mando;

/// El socket que hace que el plugin relea, en la carpeta de estado de Tsuba.
pub const SOCK: &str = "agentes/avance.sock";

/// Lo más que se espera a que el plugin conteste.
const ESPERA: Duration = Duration::from_millis(200);

const ESTADOS: [&str; 6] = [
    "pending",
    "implementing",
    "reviewing",
    "fixing",
    "approved",
    "blocked",
];

/// Lo que se pidió: el id del plan, que es el nombre de su archivo, y la tarea que cambia. Sin ella, el contrato entero
/// viene por el stdin.
#[derive(Debug, PartialEq)]
pub struct Pedido {
    pub plan: String,
    pub cambio: Option<Cambio>,
}

#[derive(Debug, PartialEq)]
pub struct Cambio {
    n: u64,
    state: String,
    sha: Option<String>,
    note: Option<String>,
}

/// Lee `--plan <id> [--n <n> --state <estado> [--sha <sha>] [--note <texto>]]`. El error dice qué falta.
pub fn pedido(args: impl Iterator<Item = String>) -> Result<Pedido, String> {
    let (mut plan, mut n, mut state, mut sha, mut note) = (None, None, None, None, None);
    let mut args = args;
    while let Some(clave) = args.next() {
        let donde = match clave.as_str() {
            "--plan" => &mut plan,
            "--n" => &mut n,
            "--state" => &mut state,
            "--sha" => &mut sha,
            "--note" => &mut note,
            _ => return Err(format!("no conozco {clave}")),
        };
        *donde = Some(args.next().ok_or(format!("a {clave} le falta su valor"))?);
    }
    // El id es un nombre de archivo: así no sale de su carpeta.
    let plan = plan
        .filter(|id| file_name(id).is_some())
        .ok_or("falta --plan, o su id no es solo de letras, números, «-» y «_»")?;
    let cambio = match (n, state) {
        (None, None) if sha.is_none() && note.is_none() => None,
        (Some(n), Some(state)) => Some(Cambio {
            n: n.parse().map_err(|_| format!("--n {n} no es un número"))?,
            state: Some(state)
                .filter(|s| ESTADOS.contains(&s.as_str()))
                .ok_or(format!("--state es uno de {}", ESTADOS.join(", ")))?,
            sha,
            note,
        }),
        _ => return Err("para cambiar una tarea van --n y --state".into()),
    };
    Ok(Pedido { plan, cambio })
}

/// Guarda lo que dice `pedido` y avisa. `stdin` es el contrato, si no cambia una sola tarea; `sesion`, la de Claude
/// Code que corre el comando. El error dice por qué no se pudo: no se tocó nada.
pub fn avisar(
    pedido: &Pedido,
    stdin: &[u8],
    state_dir: &Path,
    sesion: Option<&str>,
    ahora: SystemTime,
) -> Result<(), String> {
    let sesion = sesion.filter(|s| !s.is_empty());
    if let Some(id) = sesion.and_then(|s| relevada(state_dir, &pedido.plan, s)) {
        return Err(mando::ajeno(&id));
    }
    let dir = state_dir.join(DIR);
    let guardar = |err: io::Error| format!("no pude guardar en {}: {err}", dir.display());
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(guardar)?;
    // Dos avisos a la vez (los subagentes de un plan) van uno tras otro: cada uno lee lo que dejó el anterior.
    let candado = File::open(&dir).map_err(guardar)?;
    candado.lock().map_err(guardar)?;
    let hora = iso(ahora);
    let guardado = read_upto(&dir.join(format!("{}.json", pedido.plan)), MAX_FILE);
    let guardado = guardado.and_then(|b| contrato(&b));
    let mut v = match &pedido.cambio {
        None => {
            let mut v = contrato(stdin)
                .ok_or("lo del stdin no es un contrato: un objeto con su lista «plans»")?;
            reponer(&mut v, guardado.as_ref(), &hora);
            v
        }
        Some(cambio) => {
            let mut v = guardado.ok_or(format!(
                "no hay un plan «{}» guardado: manda primero el contrato por el stdin",
                pedido.plan
            ))?;
            cambiar(&mut v, cambio, &hora)?;
            v
        }
    };
    v.insert("updated".into(), hora.into());
    if let Some(s) = sesion {
        v.insert("session".into(), s.into());
    }
    let bytes = serde_json::to_vec_pretty(&v).map_err(|e| guardar(e.into()))?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("el plan pasa de 1 MiB, y no se leería".into());
    }
    write_json(&dir, &pedido.plan, &bytes).map_err(guardar)?;
    drop(candado);
    tocar(&state_dir.join(SOCK));
    Ok(())
}

/// El mando que lleva `plan` y que `sesion` ya entregó. Quien lo tomó es quien avisa ahora.
fn relevada(state_dir: &Path, plan: &str, sesion: &str) -> Option<String> {
    mando::todos(state_dir)
        .into_iter()
        .find(|(_, m)| {
            m.plans.iter().any(|p| p == plan)
                && m.session != sesion
                && m.antes.iter().any(|s| s == sesion)
        })
        .map(|(id, _)| id)
}

fn contrato(bytes: &[u8]) -> Option<Map<String, Value>> {
    let Value::Object(v) = serde_json::from_slice(bytes).ok()? else {
        return None;
    };
    v.get("plans")?.is_array().then_some(v)
}

/// Pone la tarea de `cambio` en su estado, con sus horas. Lo demás se queda como estaba, también lo que Tsuba no
/// conoce.
fn cambiar(v: &mut Map<String, Value>, cambio: &Cambio, hora: &str) -> Result<(), String> {
    let planes = v.get_mut("plans").and_then(Value::as_array_mut);
    let Some([plan]) = planes.map(Vec::as_mut_slice) else {
        return Err("el archivo trae varios planes o ninguno: manda el contrato entero".into());
    };
    let tarea = plan
        .get_mut("tasks")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
        .find(|t| t.get("n").and_then(Value::as_u64) == Some(cambio.n))
        .ok_or(format!("el plan no tiene la tarea {}", cambio.n))?;
    let antes = tarea.clone();
    let mut pon = |clave: &str, valor: Option<&str>| match valor {
        Some(valor) => _ = tarea.insert(clave.into(), valor.into()),
        None => _ = tarea.remove(clave),
    };
    pon("state", Some(&cambio.state));
    pon("note", cambio.note.as_deref());
    if let Some(sha) = &cambio.sha {
        pon("sha", Some(sha));
    }
    horas(tarea, Some(&antes), hora);
    Ok(())
}

/// Al llegar el contrato entero, cada tarea conserva las horas y el SHA que no trae y que ya tenía en `guardado`: la del
/// mismo número, en el plan del mismo nombre.
fn reponer(v: &mut Map<String, Value>, guardado: Option<&Map<String, Value>>, hora: &str) {
    let planes = |v: &Map<String, Value>| v.get("plans").and_then(Value::as_array).cloned();
    let antes = guardado.and_then(planes).unwrap_or_default();
    let nuevos = v.get_mut("plans").and_then(Value::as_array_mut);
    for plan in nuevos.into_iter().flatten() {
        let viejo = antes.iter().find(|p| p.get("name") == plan.get("name"));
        let viejas = viejo
            .and_then(|p| p.get("tasks")?.as_array())
            .map_or(&[][..], Vec::as_slice);
        let tareas = plan.get_mut("tasks").and_then(Value::as_array_mut);
        for tarea in tareas
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            let vieja = viejas.iter().find(|t| t.get("n") == tarea.get("n"));
            let vieja = vieja.and_then(Value::as_object);
            if let Some(sha) = vieja.and_then(|t| t.get("sha")) {
                tarea.entry("sha").or_insert_with(|| sha.clone());
            }
            horas(tarea, vieja, hora);
        }
    }
}

/// Cuándo empezó `tarea` y cuándo terminó, según su estado: lo que dice ella, lo que decía `antes` o, si el cambio es
/// este, `hora`. Lo que no se sabe no se inventa: una que se aprueba sin haber empezado no tiene cuándo empezó.
fn horas(tarea: &mut Map<String, Value>, antes: Option<&Map<String, Value>>, hora: &str) {
    let estado = |t: &Map<String, Value>| t.get("state").cloned();
    let pendiente = estado(tarea).is_none_or(|s| s == "pending");
    let aprobada = estado(tarea).is_some_and(|s| s == "approved");
    // Una hora nula es como no tenerla.
    let dicha = |clave: &str| {
        std::iter::once(&*tarea)
            .chain(antes)
            .find_map(|t| t.get(clave)?.as_str())
            .map(str::to_owned)
    };
    let acaba = antes.is_some_and(|t| estado(t).is_none_or(|s| s != "approved"));
    let ahora = |es: bool| es.then(|| hora.to_owned());
    let empezo = dicha("started").or_else(|| ahora(!aprobada));
    let termino = dicha("finished").or_else(|| ahora(acaba));
    for (clave, valor) in [
        ("started", empezo.filter(|_| !pendiente)),
        ("finished", termino.filter(|_| aprobada)),
    ] {
        match valor {
            Some(valor) => _ = tarea.insert(clave.into(), valor.into()),
            None => _ = tarea.remove(clave),
        }
    }
}

/// Toca el socket del plugin. En otro hilo, para no esperar de más a uno que no contesta.
pub(crate) fn tocar(sock: &Path) {
    let sock = sock.to_path_buf();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        drop(UnixStream::connect(sock));
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(ESPERA);
}

/// La hora local con su zona, como `date -Iseconds`: «2026-12-12T09:40:00-07:00».
fn iso(at: SystemTime) -> String {
    let Some(t) = local(at) else {
        return String::new();
    };
    let zona = t.tm_gmtoff / 60;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{:02}:{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec,
        if zona < 0 { '-' } else { '+' },
        zona.abs() / 60,
        zona.abs() % 60,
    )
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::transcripcion::parse_time;

    #[test]
    fn the_hour_reads_back() {
        for secs in [0, 1_797_001_200, 1_784_000_000] {
            let at = UNIX_EPOCH + Duration::from_secs(secs);
            assert_eq!(parse_time(&iso(at)), Some(at), "{}", iso(at));
        }
    }
}
