//! Las preguntas de Claude Code que el aviso flotante puede contestar: una de `AskUserQuestion` o la aprobación de un
//! plan (`ExitPlanMode`).
//!
//! **El hook** (`tsuba-agentes pregunta`, un `PreToolUse` para esas dos herramientas) lee el JSON de Claude Code por
//! stdin. Fuera de Tsuba (sin `TSUBA_PANE`), de otro evento o de otra herramienta, pasa al instante, sin conectarse.
//! Tampoco se conecta con una pregunta que el aviso no puede contestar: más de una, de varias respuestas
//! (`multiSelect`), sin opciones o con más de cuatro, o una opción sin texto. Esa sale en la terminal, como siempre.
//! Con una que sí, se conecta a `agentes/pregunta.sock` de la carpeta de estado, como `pide` (permisos.rs), manda la
//! `Pregunta` (una línea JSON) y espera la `Respuesta` lo que dice `permisos::espera`. Sin socket, con la conexión
//! cerrada por el plugin o sin respuesta a tiempo, sale 0 sin imprimir nada: la pregunta queda en la terminal. Con
//! respuesta imprime la salida de `PreToolUse` (`salida`): la opción elegida va en `updatedInput.answers`, con su texto
//! tal cual; un plan se aprueba con su `tool_input` intacto, o vuelve a planear con un `deny` cuya razón lee Claude.
//!
//! **El plugin** escucha en el socket (`listen`, en su propio hilo) y guarda la pregunta de cada panel (`Preguntas`):
//! - Una pregunta nueva en el mismo panel reemplaza a la anterior, que pasa: su hook sale sin contestar.
//! - Un clic en una opción, en «Aprobar» o en «Seguir planeando» manda la respuesta y suelta la pregunta; «soltar» la
//!   suelta sin contestar, y la terminal la muestra. Soltada así, se queda suelta para que el aviso la recuerde, sin
//!   botones, hasta que se contesta en la terminal: Claude Code la muestra (`blocked`) y sigue (`working`), o termina.
//! - **El hook `contestada`** (`tsuba-agentes contestada`, un `PostToolUse` para esas dos herramientas) dice que la
//!   herramienta ya corrió: manda `{"contestada":"<pane>"}` por el mismo socket, y la pregunta soltada de ese panel
//!   se retira. Es la señal firme; la de `blocked` y `working` queda por si el hook no está instalado.
//! - Si el hook se va (Claude Code lo mató), su pregunta se retira. Si el plugin se va, todas las conexiones se
//!   cierran.
//! - El panel se cierra, su comando termina o la shell vuelve al primer plano: la pregunta se suelta.
//!
//! Nada de esto se registra.
//!
//! Cualquier proceso del mismo usuario puede conectarse a `pregunta.sock` y mandar una pregunta. Lo más que logra es
//! reemplazar la que espera en ese panel (la de verdad vuelve a la terminal): no aprueba nada.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tsuba_plugin::socket::read_line;
use tsuba_plugin::{PaneRef, RunState, ToPlugin};

use crate::idioma::t;
use crate::permisos::{CONNECT, Conn, connect};
use crate::transcripcion::cut;

/// El socket, en la carpeta de estado. Fijo, como el de los permisos.
pub const SOCK: &str = "agentes/pregunta.sock";

/// Las herramientas que atiende el hook.
const ASK: &str = "AskUserQuestion";
pub const PLAN: &str = "ExitPlanMode";
/// Lo más largo de la pregunta y de cada opción, en caracteres: lo que cabe en el aviso.
const TEXTO: usize = 200;
const OPCION: usize = 60;
/// Las opciones que caben en una fila del aviso.
const MAX_OPCIONES: usize = 4;
/// Lo que una opción lleva al final cuando Claude la recomienda, en minúsculas.
pub const RECOMENDADA: [&str; 3] = ["(recommended)", "(recomendado)", "(recomendada)"];
/// La línea más larga de una pregunta: sus textos ya van cortados y caben de sobra.
const MAX_PREGUNTA: usize = 8 * 1024;
/// La línea más larga de una respuesta.
const MAX_RESPUESTA: usize = 64;
/// Los botones del aviso: `pregunta:<i>:<id>`, `pregunta:aprobar:<id>`, `pregunta:seguir:<id>` y
/// `pregunta:soltar:<id>`.
const BUTTON: &str = "pregunta:";

/// Lo que el hook manda: solo lo que un aviso puede contestar. `id` lo pone el plugin; `tool` es `AskUserQuestion` o
/// `ExitPlanMode`; `texto`, la pregunta o el título del plan, y `opciones`, los textos de sus botones (ninguno en un
/// plan), cortados. `recomendada` es la opción que Claude marcó como recomendada.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pregunta {
    #[serde(default)]
    pub id: u64,
    pub pane: String,
    pub tool: String,
    pub texto: String,
    pub opciones: Vec<String>,
    pub recomendada: Option<usize>,
}

/// La respuesta. En el socket: `{"opcion":N}`, `"aprobar"` o `"seguir"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Respuesta {
    Opcion(usize),
    Aprobar,
    Seguir,
}

/// El hook: `Some(json de la salida)` para imprimir, o `None` para salir 0 sin imprimir (la pregunta es de la
/// terminal). `lang` es el idioma de la razón de «Seguir planeando».
pub fn preguntar(
    stdin: &[u8],
    env_pane: Option<&str>,
    sock: &Path,
    wait: Duration,
    lang: &str,
) -> Option<String> {
    let pane = env_pane.filter(|p| !p.is_empty())?;
    let input: Value = serde_json::from_slice(stdin).ok()?;
    let pregunta = pregunta(&input, pane)?;
    let mut stream = connect(sock, CONNECT)?;
    stream.set_write_timeout(Some(CONNECT)).ok()?;
    let mut line = serde_json::to_vec(&pregunta).ok()?;
    line.push(b'\n');
    stream.write_all(&line).ok()?;
    let deadline = Instant::now().checked_add(wait)?;
    let respuesta =
        serde_json::from_slice(&read_line(&mut stream, MAX_RESPUESTA, deadline)?).ok()?;
    salida(respuesta, &input, lang)
}

/// La salida de `PreToolUse` para la respuesta `r` al JSON del hook `input`. Una opción que no está, o la respuesta de
/// la otra herramienta: `None`.
pub fn salida(r: Respuesta, input: &Value, lang: &str) -> Option<String> {
    let tool = input.get("tool_name")?.as_str()?;
    let tool_input = input.get("tool_input")?;
    let decision = match (tool, r) {
        (ASK, Respuesta::Opcion(i)) => {
            let q = tool_input.pointer("/questions/0")?;
            let texto = q.get("question")?.as_str()?;
            let label = q.get("options")?.get(i)?.get("label")?.as_str()?;
            let mut updated = tool_input.clone();
            updated
                .as_object_mut()?
                .insert("answers".into(), json!({ texto: label }));
            json!({"permissionDecision": "allow", "updatedInput": updated})
        }
        (PLAN, Respuesta::Aprobar) => {
            json!({"permissionDecision": "allow", "updatedInput": tool_input})
        }
        (PLAN, Respuesta::Seguir) => json!({
            "permissionDecision": "deny",
            "permissionDecisionReason": t(lang, "seguir-planeando-razon"),
        }),
        _ => return None,
    };
    let mut out = json!({"hookEventName": "PreToolUse"});
    out.as_object_mut()?.extend(decision.as_object()?.clone());
    Some(json!({ "hookSpecificOutput": out }).to_string())
}

/// La pregunta del JSON de `PreToolUse`, para el panel `pane`, si el aviso la puede contestar.
fn pregunta(input: &Value, pane: &str) -> Option<Pregunta> {
    let event = input.get("hook_event_name").and_then(Value::as_str);
    if event.is_some_and(|e| e != "PreToolUse") {
        return None;
    }
    let tool = input.get("tool_name")?.as_str()?;
    let tool_input = input.get("tool_input")?;
    let (texto, opciones, recomendada) = match tool {
        ASK => {
            let [q] = &tool_input.get("questions")?.as_array()?[..] else {
                return None;
            };
            if q.get("multiSelect").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let texto = q
                .get("question")?
                .as_str()
                .filter(|s| !s.trim().is_empty())?;
            let labels = q
                .get("options")?
                .as_array()?
                .iter()
                .map(|o| o.get("label")?.as_str().filter(|s| !s.trim().is_empty()))
                .collect::<Option<Vec<_>>>()?;
            if labels.is_empty() || labels.len() > MAX_OPCIONES {
                return None;
            }
            let recomendada = labels.iter().position(|l| {
                let l = l.trim_end().to_lowercase();
                RECOMENDADA.iter().any(|r| l.ends_with(r))
            });
            let opciones = labels.iter().map(|l| cut((*l).to_owned(), OPCION));
            (texto.to_owned(), opciones.collect(), recomendada)
        }
        PLAN => {
            // El título del plan: su primer renglón `# …`.
            let plan = tool_input.get("plan").and_then(Value::as_str).unwrap_or("");
            let titulo = plan.lines().find_map(|l| {
                let titulo = l.trim_start().strip_prefix('#')?;
                Some(titulo.trim_start_matches('#').trim()).filter(|s| !s.is_empty())
            });
            (titulo.unwrap_or("").to_owned(), Vec::new(), None)
        }
        _ => return None,
    };
    Some(Pregunta {
        id: 0,
        pane: pane.to_owned(),
        tool: tool.to_owned(),
        texto: cut(texto, TEXTO),
        opciones,
        recomendada,
    })
}

/// Lo que manda el hook `contestada`: la pregunta de ese panel ya se contestó.
#[derive(Debug, Serialize, Deserialize)]
struct Contestada {
    contestada: PaneRef,
}

/// El hook `contestada`: con el JSON de `PostToolUse` de una de las herramientas de `pregunta`, le dice al plugin que
/// la de su panel ya se contestó. Fuera de Tsuba, de otro evento o de otra herramienta, nada. No espera respuesta: solo a
/// que el plugin la lea, a lo más `CONNECT`.
pub fn contestada(stdin: &[u8], env_pane: Option<&str>, sock: &Path) -> Option<()> {
    let pane = env_pane.filter(|p| !p.is_empty())?;
    let input: Value = serde_json::from_slice(stdin).ok()?;
    let event = input.get("hook_event_name").and_then(Value::as_str);
    if event.is_some_and(|e| e != "PostToolUse") {
        return None;
    }
    let tool = input.get("tool_name")?.as_str()?;
    if tool != ASK && tool != PLAN {
        return None;
    }
    let mut stream = connect(sock, CONNECT)?;
    stream.set_write_timeout(Some(CONNECT)).ok()?;
    let contestada = Contestada {
        contestada: pane.to_owned(),
    };
    let mut line = serde_json::to_vec(&contestada).ok()?;
    line.push(b'\n');
    stream.write_all(&line).ok()?;
    // Hasta que el plugin la lea y cierre: en la Mac, el que lee ya no puede ponerle plazo a una conexión que el otro
    // lado cerró, y se perdería.
    stream.set_read_timeout(Some(CONNECT)).ok()?;
    let _ = stream.read(&mut [0u8; 1]);
    Some(())
}

/// Si una pregunta del socket es de las que manda el hook.
fn valida(p: &Pregunta) -> bool {
    let corta = |s: &str, max| s.chars().count() <= max;
    let opciones = match p.tool.as_str() {
        ASK => (1..=MAX_OPCIONES).contains(&p.opciones.len()),
        PLAN => p.opciones.is_empty(),
        _ => false,
    };
    opciones
        && !p.pane.is_empty()
        && corta(&p.texto, TEXTO)
        && p.opciones.iter().all(|o| corta(o, OPCION))
        && p.recomendada.is_none_or(|i| i < p.opciones.len())
}

/// Lo que el hilo del socket le manda al bucle del plugin.
#[derive(Debug)]
pub enum Event {
    /// Una pregunta, con la conexión de su hook.
    Asked { pregunta: Pregunta, stream: Conn },
    /// El hook de esa pregunta se fue (o el plugin cerró su conexión).
    Gone(u64),
    /// El hook `contestada` dice que la pregunta de ese panel ya se contestó.
    Contestada(PaneRef),
}

/// Atiende el socket para siempre: cada conexión en su hilo, con su número.
pub fn listen(listener: UnixListener, send: impl Fn(Event) -> bool + Clone + Send + 'static) {
    let mut id = 0;
    for conn in listener.incoming() {
        let Ok(stream) = conn else {
            // Sin descriptores libres, por ejemplo: no da vueltas en vano.
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        id += 1;
        let (id, send) = (id, send.clone());
        thread::spawn(move || serve(stream, id, &send));
    }
}

/// Una conexión: lee su pregunta (una línea, en `CONNECT`), la manda al bucle del plugin con su conexión, y espera a
/// que el hook se vaya (o que el plugin la cierre) para decirlo.
fn serve(mut stream: UnixStream, id: u64, send: &impl Fn(Event) -> bool) {
    let Some(line) = read_line(&mut stream, MAX_PREGUNTA, Instant::now() + CONNECT) else {
        return;
    };
    if let Ok(Contestada { contestada }) = serde_json::from_slice(&line) {
        if !contestada.is_empty() {
            send(Event::Contestada(contestada));
        }
        return;
    }
    let Ok(mut pregunta) = serde_json::from_slice::<Pregunta>(&line) else {
        return;
    };
    if !valida(&pregunta) {
        return;
    }
    pregunta.id = id;
    let Ok(answer) = stream.try_clone() else {
        return;
    };
    if stream.set_read_timeout(None).is_err()
        || !send(Event::Asked {
            pregunta,
            stream: Conn(answer),
        })
    {
        return;
    }
    let mut buf = [0u8; 256];
    while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
    send(Event::Gone(id));
}

/// La pregunta que espera en cada panel, con la conexión de su hook. Al soltar una se cierra su conexión y la pregunta
/// pasa a la terminal; al soltarlas todas (el plugin se va), todas pasan.
#[derive(Debug, Default)]
pub struct Preguntas {
    each: BTreeMap<PaneRef, Esperando>,
}

#[derive(Debug)]
struct Esperando {
    pregunta: Pregunta,
    /// La conexión del hook, mientras no se suelta.
    stream: Option<Conn>,
    at: SystemTime,
    /// Su panel está en `blocked`: soltada, un `working` de después es que se contestó en la terminal.
    blocked: bool,
}

impl Preguntas {
    /// Una pregunta nueva. Reemplaza la anterior del panel, que pasa.
    pub fn asked(&mut self, p: Pregunta, stream: Conn, now: SystemTime) -> PaneRef {
        let pane = p.pane.clone();
        // La de antes se suelta aquí, y con ella su conexión.
        self.each.insert(
            pane.clone(),
            Esperando {
                pregunta: p,
                stream: Some(stream),
                at: now,
                blocked: false,
            },
        );
        pane
    }

    /// El hook de la pregunta `id` se fue. Devuelve el panel cuya pregunta se retiró; una soltada se queda.
    pub fn gone(&mut self, id: u64) -> Option<PaneRef> {
        let pane = self.pane_de(id)?;
        self.each.get(&pane)?.stream.as_ref()?;
        self.each.remove(&pane);
        Some(pane)
    }

    /// `pregunta:<i>:<id>`, `pregunta:aprobar:<id>`, `pregunta:seguir:<id>` o `pregunta:soltar:<id>`.
    /// Devuelve el panel cuya pregunta se contestó o se soltó. Un botón que no es de esa pregunta, o de una ya soltada,
    /// no hace nada.
    pub fn click(&mut self, button: &str) -> Option<PaneRef> {
        let (what, id) = button.strip_prefix(BUTTON)?.split_once(':')?;
        let pane = self.pane_de(id.parse().ok()?)?;
        let respuesta = match what {
            "soltar" => {
                // La conexión se cierra; la pregunta se queda, suelta.
                self.each.get_mut(&pane)?.stream.take()?;
                return Some(pane);
            }
            "aprobar" => Respuesta::Aprobar,
            "seguir" => Respuesta::Seguir,
            i => Respuesta::Opcion(i.parse().ok()?),
        };
        let p = &self.each.get(&pane)?.pregunta;
        let cabe = match (p.tool.as_str(), respuesta) {
            (ASK, Respuesta::Opcion(i)) => i < p.opciones.len(),
            (PLAN, Respuesta::Aprobar | Respuesta::Seguir) => true,
            _ => false,
        };
        if !cabe {
            return None;
        }
        // La respuesta, y la conexión se cierra. Si el hook ya no estaba, la pregunta es de la terminal.
        let stream = self.each.get_mut(&pane)?.stream.take()?;
        self.each.remove(&pane);
        let _ = reply(&stream.0, respuesta);
        Some(pane)
    }

    /// Si la pregunta de `pane` se soltó a la terminal y espera que se conteste ahí.
    pub fn suelta(&self, pane: &str) -> bool {
        self.each.get(pane).is_some_and(|e| e.stream.is_none())
    }

    /// Un mensaje de la app, con el estado de su panel ya puesto (`run`). Devuelve el panel cuya pregunta se soltó o se
    /// retiró.
    pub fn apply(
        &mut self,
        msg: &ToPlugin,
        run: impl Fn(&str) -> Option<RunState>,
    ) -> Option<PaneRef> {
        let pane = match msg {
            // El panel se cerró, su comando terminó o la shell volvió al primer plano: Claude Code ya no está.
            ToPlugin::PaneClosed { pane }
            | ToPlugin::CommandEnd { pane, .. }
            | ToPlugin::Foreground {
                pane,
                program: None,
            } => return self.each.remove(pane).map(|_| pane.clone()),
            ToPlugin::ProgramStatus { pane, .. } | ToPlugin::ProgramStatusClear { pane, .. } => {
                pane
            }
            _ => return None,
        };
        let e = self.each.get_mut(pane)?;
        let run = run(pane);
        // Mientras espera en el hook, Claude Code no la ha mostrado: solo se anota si su panel quedó en `blocked`.
        if e.stream.is_some() {
            e.blocked = run == Some(RunState::Blocked);
            return None;
        }
        let contestada = match run {
            Some(RunState::Blocked) => {
                e.blocked = true;
                false
            }
            Some(RunState::Working) => e.blocked,
            Some(RunState::Done | RunState::Idle | RunState::Error) | None => true,
        };
        if !contestada {
            return None;
        }
        self.each.remove(pane);
        Some(pane.clone())
    }

    /// El hook `contestada` dice que la pregunta de `pane` ya se contestó: la soltada se retira. Una que todavía espera
    /// en su hook no es la que se contestó. Devuelve su panel.
    pub fn contestada(&mut self, pane: &str) -> Option<PaneRef> {
        if !self.suelta(pane) {
            return None;
        }
        self.each.remove(pane);
        Some(pane.to_owned())
    }

    /// La pregunta que espera en `pane`, y desde cuándo.
    pub fn de(&self, pane: &str) -> Option<(&Pregunta, SystemTime)> {
        self.each.get(pane).map(|e| (&e.pregunta, e.at))
    }

    fn pane_de(&self, id: u64) -> Option<PaneRef> {
        let mut each = self.each.iter();
        each.find(|(_, e)| e.pregunta.id == id)
            .map(|(pane, _)| pane.clone())
    }
}

/// La respuesta, como una línea JSON.
fn reply(mut stream: &UnixStream, respuesta: Respuesta) -> io::Result<()> {
    stream.set_write_timeout(Some(CONNECT))?;
    let mut line = serde_json::to_vec(&respuesta).map_err(io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};
    use std::thread::JoinHandle;

    use tsuba_plugin::socket::bind;
    use tsuba_plugin::{BlockedKind, RunState};

    use super::*;

    /// Una carpeta propia y corta (la ruta de un socket no pasa de 104 bytes en la Mac) que se borra al soltarla.
    struct Tmp(PathBuf);

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str) -> Tmp {
        let d = PathBuf::from(format!("/tmp/tsq-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }

    const LONG: Duration = Duration::from_secs(10);

    /// Una pregunta de `AskUserQuestion` con la recomendada en medio.
    const PROPINAS: &str = r#"{"session_id":"s1","hook_event_name":"PreToolUse","cwd":"/Users/ana/kiosko-api",
        "tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"¿El corte lleva las propinas?",
        "header":"Corte","multiSelect":false,"options":[{"label":"Aparte","description":"En otra línea"},
        {"label":"Dentro (Recommended)","description":"Sumadas al total"},
        {"label":"No","description":"Sin propinas"}]}]}}"#;

    /// Un plan listo para aprobar.
    const PLAN_JSON: &str = r#"{"session_id":"s1","hook_event_name":"PreToolUse","tool_name":"ExitPlanMode",
        "tool_input":{"plan":"Antes del título\n## Corte de caja del kiosko\n\n1. Sumar las propinas"}}"#;

    fn json(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    /// Un plugin de prueba: su socket y lo que manda su hilo.
    struct Plugin {
        sock: PathBuf,
        rx: Receiver<Event>,
        _dir: Tmp,
    }

    fn plugin(name: &str) -> Plugin {
        let dir = dir(name);
        let sock = dir.0.join(SOCK);
        let listener = bind(&sock).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || listen(listener, move |e| tx.send(e).is_ok()));
        Plugin {
            sock,
            rx,
            _dir: dir,
        }
    }

    impl Plugin {
        /// La siguiente pregunta que llegó, ya en `preguntas`; los hooks que se fueron antes no cuentan.
        fn take(&self, preguntas: &mut Preguntas) -> Pregunta {
            loop {
                match self.rx.recv_timeout(LONG) {
                    Ok(Event::Asked { pregunta, stream }) => {
                        preguntas.asked(pregunta.clone(), stream, SystemTime::now());
                        return pregunta;
                    }
                    Ok(Event::Gone(_) | Event::Contestada(_)) => {}
                    Err(err) => panic!("{err:?}"),
                }
            }
        }

        fn hook(&self, pane: &str, stdin: String, wait: Duration) -> JoinHandle<Option<String>> {
            let (sock, pane) = (self.sock.clone(), pane.to_owned());
            thread::spawn(move || preguntar(stdin.as_bytes(), Some(&pane), &sock, wait, "es"))
        }
    }

    /// Un listener que no acepta solo, para ver si alguien se conectó.
    fn quieto(name: &str) -> (Tmp, PathBuf, UnixListener) {
        let tmp = dir(name);
        let sock = tmp.0.join(SOCK);
        let listener = bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        (tmp, sock, listener)
    }

    fn nadie_se_conecto(listener: &UnixListener) {
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn outside_tsuba_it_passes_without_connecting() {
        let (_tmp, sock, listener) = quieto("fuera");
        let t = Instant::now();
        assert_eq!(
            preguntar(PROPINAS.as_bytes(), None, &sock, LONG, "es"),
            None
        );
        assert_eq!(
            preguntar(PROPINAS.as_bytes(), Some(""), &sock, LONG, "es"),
            None
        );
        // Otro evento, otra herramienta o un stdin que no es JSON: tampoco.
        let otro_evento = PROPINAS.replace("PreToolUse", "PermissionRequest");
        let otra = PROPINAS.replace("AskUserQuestion", "Bash");
        for bad in [otro_evento.as_str(), otra.as_str(), "", "{roto", "[]"] {
            assert_eq!(
                preguntar(bad.as_bytes(), Some("p1"), &sock, LONG, "es"),
                None,
                "{bad}"
            );
        }
        assert!(
            t.elapsed() < Duration::from_millis(500),
            "{:?}",
            t.elapsed()
        );
        nadie_se_conecto(&listener);
    }

    #[test]
    fn only_one_question_with_short_options_is_sent() {
        let (_tmp, sock, listener) = quieto("corta");
        let mut input = json(PROPINAS);
        let q = input["tool_input"]["questions"][0].clone();
        let opcion = json!({"label": "Otra", "description": ""});
        let mut malas = Vec::new();
        // Dos preguntas.
        input["tool_input"]["questions"] = json!([q.clone(), q.clone()]);
        malas.push(input.clone());
        // De varias respuestas.
        let mut varias = q.clone();
        varias["multiSelect"] = json!(true);
        input["tool_input"]["questions"] = json!([varias]);
        malas.push(input.clone());
        // Una opción sin texto, o con uno que no es texto.
        for sin in [json!({"description": "sin label"}), json!({"label": 3})] {
            let mut una = q.clone();
            una["options"].as_array_mut().unwrap().push(sin);
            input["tool_input"]["questions"] = json!([una]);
            malas.push(input.clone());
        }
        // Sin opciones, o con cinco.
        for n in [0, 5] {
            let mut una = q.clone();
            una["options"] = json!(vec![opcion.clone(); n]);
            input["tool_input"]["questions"] = json!([una]);
            malas.push(input.clone());
        }
        for mala in &malas {
            let stdin = mala.to_string();
            assert_eq!(
                preguntar(stdin.as_bytes(), Some("p1"), &sock, LONG, "es"),
                None,
                "{stdin}"
            );
        }
        nadie_se_conecto(&listener);
        // La de siempre sí es para el aviso, con sus textos cortados.
        let mut larga = json(PROPINAS);
        larga["tool_input"]["questions"][0]["question"] = json!("¿".repeat(300));
        larga["tool_input"]["questions"][0]["options"][0]["label"] = json!("a".repeat(100));
        let p = pregunta(&larga, "p1").unwrap();
        assert_eq!(p.texto.chars().count(), TEXTO);
        assert!(p.texto.ends_with('…'));
        assert_eq!(p.opciones[0].chars().count(), OPCION);
        assert_eq!(p.opciones[1], "Dentro (Recommended)");
    }

    #[test]
    fn an_answer_goes_back_with_its_label() {
        let p = plugin("respuesta");
        let mut preguntas = Preguntas::default();
        let hook = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
        let pregunta = p.take(&mut preguntas);
        assert_eq!(
            (pregunta.pane.as_str(), pregunta.tool.as_str()),
            ("p1", ASK)
        );
        assert_eq!(pregunta.texto, "¿El corte lleva las propinas?");
        assert_eq!(pregunta.opciones, ["Aparte", "Dentro (Recommended)", "No"]);
        assert_eq!(pregunta.recomendada, Some(1));
        assert_eq!(preguntas.de("p1").unwrap().0, &pregunta);
        // Un botón que no es de esta pregunta no hace nada.
        let id = pregunta.id;
        for otro in [
            format!("pregunta:3:{id}"),
            format!("pregunta:aprobar:{id}"),
            format!("pregunta:seguir:{id}"),
            format!("pregunta:1:{}", id + 1),
            format!("permiso:si:{id}"),
        ] {
            assert_eq!(preguntas.click(&otro), None, "{otro}");
        }
        assert!(preguntas.de("p1").is_some());
        assert_eq!(
            preguntas.click(&format!("pregunta:1:{id}")),
            Some("p1".into())
        );
        assert!(preguntas.de("p1").is_none());
        let out = json(&hook.join().unwrap().expect("la salida"));
        let mut esperado = json(PROPINAS)["tool_input"].clone();
        esperado["answers"] = json!({"¿El corte lleva las propinas?": "Dentro (Recommended)"});
        assert_eq!(
            out,
            json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "allow",
                "updatedInput": esperado}})
        );
        assert!(matches!(p.rx.recv_timeout(LONG), Ok(Event::Gone(g)) if g == id));
        // Ya contestada, que se vaya su hook no cambia nada.
        assert_eq!(preguntas.gone(id), None);
        // La salida no inventa una opción que no está, ni contesta a la otra herramienta.
        let input = json(PROPINAS);
        assert_eq!(salida(Respuesta::Opcion(3), &input, "es"), None);
        assert_eq!(salida(Respuesta::Aprobar, &input, "es"), None);
        assert_eq!(salida(Respuesta::Opcion(0), &json(PLAN_JSON), "es"), None);
        // En el socket.
        assert_eq!(
            serde_json::to_string(&Respuesta::Opcion(2)).unwrap(),
            r#"{"opcion":2}"#
        );
        assert_eq!(
            serde_json::to_string(&Respuesta::Aprobar).unwrap(),
            r#""aprobar""#
        );
        assert_eq!(
            serde_json::to_string(&Respuesta::Seguir).unwrap(),
            r#""seguir""#
        );
    }

    #[test]
    fn a_plan_is_approved_or_planned_again() {
        let input = json(PLAN_JSON);
        let p = pregunta(&input, "p1").unwrap();
        assert_eq!(
            (
                p.tool.as_str(),
                p.texto.as_str(),
                p.opciones.len(),
                p.recomendada
            ),
            (PLAN, "Corte de caja del kiosko", 0, None)
        );
        // Sin título, el texto va vacío.
        let sin = json(
            r#"{"hook_event_name":"PreToolUse","tool_name":"ExitPlanMode","tool_input":{"plan":"1. Sumar"}}"#,
        );
        assert_eq!(pregunta(&sin, "p1").unwrap().texto, "");

        let plugin = plugin("plan");
        let mut preguntas = Preguntas::default();
        for (boton, lang) in [("aprobar", "es"), ("seguir", "es"), ("seguir", "en")] {
            let (sock, stdin) = (plugin.sock.clone(), PLAN_JSON.to_owned());
            let hook = thread::spawn(move || {
                preguntar(stdin.as_bytes(), Some("p1"), &sock, LONG * 2, lang)
            });
            let p = plugin.take(&mut preguntas);
            assert_eq!(p.texto, "Corte de caja del kiosko");
            // Un plan no tiene opciones.
            assert_eq!(preguntas.click(&format!("pregunta:0:{}", p.id)), None);
            assert_eq!(
                preguntas.click(&format!("pregunta:{boton}:{}", p.id)),
                Some("p1".into())
            );
            let out = json(&hook.join().unwrap().expect("la salida"));
            let esperado = if boton == "aprobar" {
                json!({"hookEventName": "PreToolUse", "permissionDecision": "allow",
                    "updatedInput": input["tool_input"]})
            } else {
                json!({"hookEventName": "PreToolUse", "permissionDecision": "deny",
                    "permissionDecisionReason": t(lang, "seguir-planeando-razon")})
            };
            assert_eq!(out, json!({ "hookSpecificOutput": esperado }), "{boton}");
        }
        assert_eq!(
            t("es", "seguir-planeando-razon"),
            "La persona quiere seguir planeando."
        );
        assert_eq!(
            t("en", "seguir-planeando-razon"),
            "The person wants to keep planning."
        );
    }

    #[test]
    fn a_hook_that_leaves_takes_its_question() {
        // Claude Code lo mató, o se le acabó el tiempo.
        let p = plugin("se-fue");
        let mut preguntas = Preguntas::default();
        let hook = p.hook("p1", PROPINAS.to_owned(), Duration::from_millis(200));
        let pregunta = p.take(&mut preguntas);
        assert_eq!(hook.join().unwrap(), None);
        let Ok(Event::Gone(id)) = p.rx.recv_timeout(LONG) else {
            panic!("el hook se fue");
        };
        assert_eq!(id, pregunta.id);
        assert_eq!(preguntas.gone(id), Some("p1".into()));
        assert!(preguntas.de("p1").is_none());
    }

    fn status(pane: &str, state: RunState) -> ToPlugin {
        ToPlugin::ProgramStatus {
            pane: pane.into(),
            id: "s1".into(),
            app: "claude-code".into(),
            state,
            kind: BlockedKind::Question,
            progress: None,
            title: String::new(),
            message: String::new(),
        }
    }

    fn run_is(state: Option<RunState>) -> impl Fn(&str) -> Option<RunState> {
        move |_| state
    }

    #[test]
    fn letting_go_closes_the_connection_and_keeps_a_reminder() {
        let p = plugin("soltar");
        let mut preguntas = Preguntas::default();
        let hook = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
        let pregunta = p.take(&mut preguntas);
        let id = pregunta.id;
        // Mientras espera en el hook, lo que diga Claude Code no la retira.
        let working = run_is(Some(RunState::Working));
        let blocked = run_is(Some(RunState::Blocked));
        for (msg, run) in [
            (status("p1", RunState::Blocked), &blocked),
            (status("p1", RunState::Working), &working),
        ] {
            assert_eq!(preguntas.apply(&msg, run), None);
        }
        assert!(!preguntas.suelta("p1"));
        let t = Instant::now();
        assert_eq!(
            preguntas.click(&format!("pregunta:soltar:{id}")),
            Some("p1".into())
        );
        assert_eq!(hook.join().unwrap(), None);
        assert!(t.elapsed() < LONG, "{:?}", t.elapsed());
        // Se queda como recordatorio: la misma pregunta, suelta, hasta que se contesta en la terminal.
        assert_eq!(preguntas.de("p1").map(|(p, _)| p.id), Some(id));
        assert!(preguntas.suelta("p1"));
        // Que su hook se vaya, una opción que ya venía o soltarla otra vez no hacen nada.
        assert!(matches!(p.rx.recv_timeout(LONG), Ok(Event::Gone(g)) if g == id));
        assert_eq!(preguntas.gone(id), None);
        assert_eq!(preguntas.click(&format!("pregunta:0:{id}")), None);
        assert_eq!(preguntas.click(&format!("pregunta:soltar:{id}")), None);
        assert!(preguntas.suelta("p1"));
        // Claude Code la muestra (`blocked`) y sigue (`working`): se contestó en la terminal. Un `working` de antes no
        // cuenta: todavía no la muestra.
        assert_eq!(
            preguntas.apply(&status("p1", RunState::Working), &working),
            None
        );
        assert_eq!(
            preguntas.apply(&status("p1", RunState::Blocked), &blocked),
            None
        );
        assert_eq!(
            preguntas.apply(&status("p1", RunState::Working), &working),
            Some("p1".into())
        );
        assert!(preguntas.de("p1").is_none());
        // Terminar el turno, o quitar el estado, también la retiran.
        for (msg, run) in [
            (status("p1", RunState::Done), Some(RunState::Done)),
            (
                ToPlugin::ProgramStatusClear {
                    pane: "p1".into(),
                    id: String::new(),
                },
                None,
            ),
        ] {
            let hook = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
            let pregunta = p.take(&mut preguntas);
            preguntas.click(&format!("pregunta:soltar:{}", pregunta.id));
            assert_eq!(hook.join().unwrap(), None);
            assert_eq!(
                preguntas.apply(&msg, run_is(run)),
                Some("p1".into()),
                "{msg:?}"
            );
            assert!(preguntas.de("p1").is_none(), "{msg:?}");
        }

        // Una nueva en el mismo panel suelta la anterior; la del otro panel sigue. Y el panel que se cierra suelta la
        // suya.
        let nadie = run_is(None);
        let vieja = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
        let primera = p.take(&mut preguntas);
        let otra = p.hook("p2", PLAN_JSON.to_owned(), LONG * 2);
        p.take(&mut preguntas);
        let nueva = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
        let segunda = p.take(&mut preguntas);
        assert_eq!(vieja.join().unwrap(), None);
        assert_eq!(preguntas.de("p1").unwrap().0.id, segunda.id);
        assert_ne!(primera.id, segunda.id);
        assert_eq!(
            preguntas.apply(&ToPlugin::PaneClosed { pane: "p1".into() }, &nadie),
            Some("p1".into())
        );
        assert_eq!(nueva.join().unwrap(), None);
        assert!(preguntas.de("p2").is_some());
        assert_eq!(
            preguntas.apply(
                &ToPlugin::Foreground {
                    pane: "p2".into(),
                    program: None,
                },
                &nadie
            ),
            Some("p2".into())
        );
        assert_eq!(otra.join().unwrap(), None);
    }

    #[test]
    fn the_answered_hook_retires_the_reminder() {
        let post = PROPINAS.replace("PreToolUse", "PostToolUse");
        // Fuera de Tsuba, de otro evento o de otra herramienta: no se conecta.
        let (_tmp, sock, listener) = quieto("contestada-no");
        let otra = post.replace("AskUserQuestion", "Bash");
        for (stdin, pane) in [
            (post.as_str(), None),
            (post.as_str(), Some("")),
            (PROPINAS, Some("p1")),
            (otra.as_str(), Some("p1")),
            ("{roto", Some("p1")),
        ] {
            assert_eq!(contestada(stdin.as_bytes(), pane, &sock), None, "{stdin}");
        }
        nadie_se_conecto(&listener);
        let p = plugin("contestada");
        let mut preguntas = Preguntas::default();
        // Una que todavía espera en su hook no es la que se contestó.
        let hook = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
        let pregunta = p.take(&mut preguntas);
        assert_eq!(contestada(post.as_bytes(), Some("p1"), &p.sock), Some(()));
        let llega = p.rx.recv_timeout(LONG);
        assert!(
            matches!(&llega, Ok(Event::Contestada(pane)) if pane == "p1"),
            "{llega:?}"
        );
        assert_eq!(preguntas.contestada("p1"), None);
        assert!(preguntas.de("p1").is_some());
        // Soltada, sí se retira; la de otro panel no.
        preguntas.click(&format!("pregunta:soltar:{}", pregunta.id));
        assert_eq!(hook.join().unwrap(), None);
        assert_eq!(preguntas.contestada("p2"), None);
        assert_eq!(preguntas.contestada("p1"), Some("p1".into()));
        assert!(preguntas.de("p1").is_none());
        // Un plan también.
        let plan = PLAN_JSON.replace("PreToolUse", "PostToolUse");
        assert_eq!(contestada(plan.as_bytes(), Some("p1"), &p.sock), Some(()));
    }

    #[test]
    fn a_dropped_plugin_lets_every_hook_go() {
        let p = plugin("adios");
        let mut preguntas = Preguntas::default();
        let uno = p.hook("p1", PROPINAS.to_owned(), LONG * 2);
        p.take(&mut preguntas);
        let dos = p.hook("p2", PLAN_JSON.to_owned(), LONG * 2);
        p.take(&mut preguntas);
        let t = Instant::now();
        drop(preguntas);
        assert_eq!(uno.join().unwrap(), None);
        assert_eq!(dos.join().unwrap(), None);
        assert!(t.elapsed() < LONG, "{:?}", t.elapsed());
    }
}
