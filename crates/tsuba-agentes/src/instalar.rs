//! `tsuba-agentes instalar` y `desinstalar`: el cambio en el `settings.json` de Claude Code (investigacion-mercado.md,
//! A.3 y B.1-B.7).
//!
//! **Instalar** envuelve `statusLine.command` con `<me> linea -- '<original>'`, la forma que lee lineas.rs, agrega al
//! final de `hooks.PermissionRequest` un hook `<me> pide` con `"timeout": 600` (Ruling R6), al final de
//! `hooks.PreToolUse` uno `<me> pregunta` para `AskUserQuestion` y `ExitPlanMode`, y al final de `hooks.PostToolUse`
//! uno `<me> contestada` para las mismas, con el mismo `timeout`. Al final de `PreToolUse`, `PostToolUse`,
//! `SubagentStart` y `SubagentStop` agrega el de por dentro, `<me> dentro` (lo que hace cada sesión), sin matcher, en
//! segundo plano (`"async": true`, `"timeout": 10`) y con una guarda: fuera de un panel de Tsuba no arranca el binario.
//! **Desinstalar** devuelve el original solo si la línea sigue siendo exactamente la de Tsuba, y quita solo los hooks
//! de Tsuba. Los dos reconocen a Tsuba en cualquier ruta: si el binario se movió, instalar lo dice en vez de agregar
//! otro, y desinstalar lo quita.
//!
//! **El archivo se edita como texto.** Cada cambio reemplaza, agrega o quita un tramo; lo demás queda byte por byte: el
//! orden de las claves, la sangría, los escapes (`é`, `\/`), los números (`1.50`) y el fin de línea final. Volver
//! a escribir un `Value` con `preserve_order` cambiaría esos escapes y números, y además le cambiaría el orden de las
//! claves a todo el workspace. Para no fiarse solo del texto, cada cambio se hace también sobre un `Value`, y el texto
//! nuevo tiene que leerse igual a ese `Value`; si no, no hay plan.
//!
//! `plan_*` y `show` son puros. `apply` respalda y escribe; preguntar lo hace main.rs.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::{claude, estado};

/// Lo que tiene que esperar Claude Code al hook antes de matarlo (Ruling R6): el hook espera a lo más el
/// `[avisos] esperar` de la app y `permisos::MARGEN`, 310 s.
pub const TIMEOUT: u64 = 600;

/// Las herramientas que contesta el hook de las preguntas, una pregunta o aprobar un plan, y de las que el de las
/// respuestas avisa que ya se contestaron.
const QUESTIONS: &str = "AskUserQuestion|ExitPlanMode";

/// Los eventos que lleva el hook de por dentro (`tsuba-agentes dentro`): lo que hace cada sesión y sus subagentes.
const DENTRO: [&str; 4] = ["PreToolUse", "PostToolUse", "SubagentStart", "SubagentStop"];

/// Lo que Claude Code espera al hook de por dentro. Corre en segundo plano (`"async": true`): no detiene a nadie.
pub const DENTRO_TIMEOUT: u64 = 10;

/// Las copias que guarda `apply`, en la carpeta de estado.
pub const BACKUPS: &str = "agentes/respaldos";

/// Lo que haría `instalar` o `desinstalar`.
pub struct Plan {
    /// El archivo como está; `Null` si no existe.
    pub before: Value,
    /// Como quedaría: `text`, leído.
    pub after: Value,
    /// Lo que no se tocó y por qué, o lo que conviene saber.
    pub notes: Vec<String>,
    /// El texto nuevo del archivo; el mismo de antes si no hay cambios.
    pub text: String,
    /// Cada cambio, en el orden en que se hace.
    pub changes: Vec<Change>,
}

/// Un cambio: la clave (`statusLine.command`, `hooks.PermissionRequest[2]`) y su valor antes y después, en una línea.
/// Sin antes, se agrega; sin después, se quita.
pub struct Change {
    pub key: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// El `settings.json` de `path` para leerlo y escribirlo: dónde está de verdad y su texto, o `None` si no existe. Si es
/// un enlace (un repo de dotfiles), se escribe el archivo al que apunta y el enlace se queda.
pub fn resolve(path: &Path) -> Result<(PathBuf, Option<String>), String> {
    // M8.2: un enlace que no lleva a nada; escribir ahí cambiaría el enlace por un archivo.
    if let Some(target) = dangling(path) {
        return Err(format!(
            "{} es un enlace a {}, que no existe. No cambié nada: crea ese archivo o corrige el enlace.",
            path.display(),
            target.display()
        ));
    }
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    match fs::read_to_string(&path) {
        Ok(text) => Ok((path, Some(text))),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok((path, None)),
        Err(err) => Err(format!("No puedo leer {}: {err}", path.display())),
    }
}

/// Si `path` es un enlace que no lleva a ningún archivo: a dónde apunta.
fn dangling(path: &Path) -> Option<PathBuf> {
    let link = fs::symlink_metadata(path).ok()?.file_type().is_symlink();
    let broken = link && fs::metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    broken.then(|| fs::read_link(path).ok()).flatten()
}

/// Las rutas de tsuba-agentes en la línea de estado, en el hook de permisos, en el de las preguntas y en el de las
/// respuestas de `settings`, si ya pasan por él.
pub fn present(
    settings: &Value,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let line = settings.pointer("/statusLine/command");
    let line = line
        .and_then(Value::as_str)
        .and_then(|c| tsuba_word(c, "linea"));
    let hook = |event: &str, sub: &str| {
        let list = settings.pointer(&format!("/hooks/{event}"));
        let list = list.and_then(Value::as_array).into_iter().flatten();
        list.flat_map(commands).find_map(|c| tsuba_word(c, sub))
    };
    (
        line,
        hook("PermissionRequest", "pide"),
        hook("PreToolUse", "pregunta"),
        hook("PostToolUse", "contestada"),
    )
}

/// Si `settings` (el de la sesión) ya trae el hook `sub` de Tsuba de antes, en su evento, y su binario todavía corre
/// (`vive` con la ruta como está escrita en el hook): entonces el del plugin no hace nada. Si el binario ya no corre, el
/// viejo fallaría y el del plugin contesta. `sub`: "pide", "pregunta", "contestada" o "dentro". Reconoce lo de antes
/// como `plan_uninstall`, en cualquier ruta; el de por dentro cuenta en cualquiera de los eventos de `DENTRO`
/// (instalar siempre puso los cuatro). Pura: el disco lo mira `vive`.
pub fn de_antes(settings: &Value, sub: &str, vive: &dyn Fn(&str) -> bool) -> bool {
    let en = |event: &str| {
        let list = settings.pointer(&format!("/hooks/{event}"));
        let mut list = list.and_then(Value::as_array).into_iter().flatten();
        list.any(|entry| commands(entry).any(|c| ours(c, sub).is_some_and(|p| vive(&p))))
    };
    match sub {
        "pide" => en("PermissionRequest"),
        "pregunta" => en("PreToolUse"),
        "contestada" => en("PostToolUse"),
        "dentro" => DENTRO.into_iter().any(en),
        _ => false,
    }
}

/// Si el `tsuba-agentes` de un hook de antes, escrito `ruta`, todavía corre, buscado como lo haría la shell: `~/…` en
/// `home`, sin `/` en las carpetas de `path`, y lo demás tal cual. Corre si es un archivo que esta persona puede correr
/// (`access(X_OK)`). Lee el disco.
pub fn vive(ruta: &str, home: Option<&OsStr>, path: Option<&OsStr>) -> bool {
    if let Some(resto) = ruta.strip_prefix("~/") {
        let home = home.filter(|h| !h.is_empty());
        return home.is_some_and(|h| claude::ejecutable(&Path::new(h).join(resto)));
    }
    if ruta.contains('/') {
        return claude::ejecutable(Path::new(ruta));
    }
    path.into_iter()
        .flat_map(std::env::split_paths)
        .any(|dir| claude::ejecutable(&dir.join(ruta)))
}

/// Los segundos que Claude Code espera al hook de permisos de Tsuba: su `timeout`, o `TIMEOUT` si no trae uno que sirva
/// o pasa de lo que espera Tsuba.
pub fn waits(settings: &Value) -> u64 {
    let asks = settings.pointer("/hooks/PermissionRequest");
    let asks = asks.and_then(Value::as_array).into_iter().flatten();
    asks.filter_map(|entry| entry.get("hooks")?.as_array())
        .flatten()
        .find(|hook| {
            let command = hook.get("command").and_then(Value::as_str);
            command.and_then(|c| tsuba_word(c, "pide")).is_some()
        })
        .and_then(|hook| hook.get("timeout")?.as_f64())
        .filter(|s| *s >= 1.0)
        .map_or(TIMEOUT, |s| (s as u64).min(TIMEOUT))
}

/// El plan de `instalar`. `settings` es el texto del archivo, o `None` si no existe (se crea uno con solo lo de Tsuba);
/// `me`, la ruta absoluta de este binario.
pub fn plan_install(settings: Option<&str>, me: &Path) -> Result<Plan, String> {
    let me = me
        .to_str()
        .ok_or_else(|| format!("la ruta de tsuba-agentes no es UTF-8: {}", me.display()))?;
    let mut doc = Doc::new(settings.unwrap_or("{}\n"))?;
    let before = if settings.is_some() {
        doc.value.clone()
    } else {
        doc.notes
            .push("El archivo no existe: se crea con solo lo de Tsuba.".into());
        Value::Null
    };
    let mut already = Vec::new();

    match doc.value.get("statusLine").cloned() {
        None => doc.append(
            &[],
            Some("statusLine"),
            &J::Obj(vec![
                ("type", J::Str("command".into())),
                ("command", J::Str(line_command(me, None))),
            ]),
        )?,
        Some(Value::Object(line)) => match line.get("command") {
            Some(Value::String(cmd)) => match tsuba_word(cmd, "linea") {
                None => doc.set(
                    &[Seg::K("statusLine"), Seg::K("command")],
                    &line_command(me, Some(cmd)),
                )?,
                Some(path) if path == me => {
                    already.push("La línea de estado ya pasa por Tsuba.".to_owned())
                }
                Some(path) => doc.notes.push(moved("La línea de estado", &path)),
            },
            _ => doc
                .notes
                .push("`statusLine` no tiene un `command` de texto: no la toco.".into()),
        },
        Some(_) => doc
            .notes
            .push("`statusLine` no es un objeto: no la toco.".into()),
    }

    let hook = |sub: &str| {
        J::Arr(vec![J::Obj(vec![
            ("type", J::Str("command".into())),
            ("command", J::Str(format!("{} {sub}", word(me)))),
            ("timeout", J::Num(TIMEOUT)),
        ])])
    };
    let dentro = || {
        J::Obj(vec![(
            "hooks",
            J::Arr(vec![J::Obj(vec![
                ("type", J::Str("command".into())),
                ("command", J::Str(dentro_command(me))),
                ("async", J::Bool(true)),
                ("timeout", J::Num(DENTRO_TIMEOUT)),
            ])]),
        )])
    };
    // El de permisos, el de las preguntas, el de las respuestas y los de por dentro: cada uno al final de su lista, si
    // no está ya.
    let hooks = [
        (
            "PermissionRequest",
            "pide",
            "hook de permisos",
            J::Obj(vec![("hooks", hook("pide"))]),
        ),
        (
            "PreToolUse",
            "pregunta",
            "hook de las preguntas",
            J::Obj(vec![
                ("matcher", J::Str(QUESTIONS.into())),
                ("hooks", hook("pregunta")),
            ]),
        ),
        (
            "PostToolUse",
            "contestada",
            "hook de las respuestas",
            J::Obj(vec![
                ("matcher", J::Str(QUESTIONS.into())),
                ("hooks", hook("contestada")),
            ]),
        ),
    ]
    .into_iter()
    .chain(DENTRO.map(|event| {
        (
            event,
            "dentro",
            "hook de lo que hacen los agentes",
            dentro(),
        )
    }));
    for (event, sub, what, entry) in hooks {
        match doc.value.get("hooks").cloned() {
            None => doc.append(
                &[],
                Some("hooks"),
                &J::Obj(vec![(event, J::Arr(vec![entry]))]),
            )?,
            Some(Value::Object(hooks)) => match hooks.get(event) {
                None => doc.append(&[Seg::K("hooks")], Some(event), &J::Arr(vec![entry]))?,
                Some(Value::Array(asks)) => {
                    match asks.iter().flat_map(commands).find_map(|c| ours(c, sub)) {
                        None => {
                            doc.append(&[Seg::K("hooks"), Seg::K(event)], None, &entry)?;
                            // Ruling R7: con los dos hooks, la misma pregunta puede salir en Raccoon y en Tsuba; uno
                            // que se salta Tsuba no cuenta.
                            if event == "PermissionRequest"
                                && asks
                                    .iter()
                                    .flat_map(commands)
                                    .any(|c| c.contains("agent-ask") && !salta_tsuba(c))
                            {
                                doc.notes.push(
                                    "Raccoon (`mask agent-ask`) también contesta permisos: con los dos, la misma \
                                     pregunta puede salir en Raccoon y en Tsuba."
                                        .into(),
                                );
                            }
                        }
                        Some(path) if path == me => {
                            already.push(format!("El {what} de Tsuba ya está."))
                        }
                        Some(path) => doc.note(moved(&format!("El {what}"), &path)),
                    }
                }
                Some(_) => doc.note(format!(
                    "`hooks.{event}` no es una lista: no agrego el {what}."
                )),
            },
            Some(_) => doc.note(format!("`hooks` no es un objeto: no agrego el {what}.")),
        }
    }

    // La línea, los tres hooks de antes y los de por dentro.
    if already.len() == 4 + DENTRO.len() {
        doc.notes.insert(0, "Ya está instalado.".into());
    } else {
        already.into_iter().for_each(|n| doc.note(n));
    }
    doc.finish(before)
}

/// El plan de `desinstalar`. Reconoce a Tsuba en cualquier ruta, así que `_me` no hace falta; queda por simetría con
/// `plan_install`.
pub fn plan_uninstall(settings: &str, _me: &Path) -> Result<Plan, String> {
    let mut doc = Doc::new(settings)?;
    let before = doc.value.clone();

    match doc.value.get("statusLine").cloned() {
        None => {}
        Some(Value::Object(line)) => match line.get("command").and_then(Value::as_str).and_then(parse_line) {
            Some((_, Some(original))) => doc.set(&[Seg::K("statusLine"), Seg::K("command")], &original)?,
            // Sin original, Tsuba creó la línea entera: se va si sigue como la dejó.
            Some((_, None)) if line.len() == 2 && line.get("type") == Some(&Value::from("command")) => {
                doc.remove(&[], Seg::K("statusLine"))?;
            }
            Some((_, None)) => doc.notes.push(
                "La línea de estado es la de Tsuba, pero tiene claves que Tsuba no puso: no la quito. Bórrala a mano \
                 si ya no la quieres."
                    .into(),
            ),
            None => doc.notes.push(NOT_OURS.into()),
        },
        Some(_) => doc.notes.push(NOT_OURS.into()),
    }

    let subs = [
        ("PermissionRequest", "pide"),
        ("PreToolUse", "pregunta"),
        ("PostToolUse", "contestada"),
    ];
    for (event, sub) in subs.into_iter().chain(DENTRO.map(|e| (e, "dentro"))) {
        let asks = doc
            .value
            .pointer(&format!("/hooks/{event}"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // Lo que se quita: `(i, None)`, la entrada `i` entera; `(i, Some(j))`, solo su hook `j`.
        let mut gone = Vec::new();
        for (i, entry) in asks.iter().enumerate() {
            let Some(hooks) = entry.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            let ours: Vec<usize> = (0..hooks.len())
                .filter(|&j| {
                    hooks[j]
                        .get("command")
                        .and_then(Value::as_str)
                        .and_then(|c| ours(c, sub))
                        .is_some()
                })
                .collect();
            if !ours.is_empty() && ours.len() == hooks.len() {
                gone.push((i, None));
            } else {
                gone.extend(ours.into_iter().map(|j| (i, Some(j))));
            }
        }
        let whole = gone.iter().filter(|(_, j)| j.is_none()).count();
        if !gone.is_empty() && whole == asks.len() {
            // La lista era solo de Tsuba: se va, y `hooks` también si no tiene nada más.
            if doc.value["hooks"].as_object().map_or(0, Map::len) == 1 {
                doc.remove(&[], Seg::K("hooks"))?;
            } else {
                doc.remove(&[Seg::K("hooks")], Seg::K(event))?;
            }
        } else {
            // De atrás para adelante: quitar uno no mueve los de antes.
            for (i, j) in gone.into_iter().rev() {
                let list = [Seg::K("hooks"), Seg::K(event)];
                match j {
                    None => doc.remove(&list, Seg::I(i))?,
                    Some(j) => {
                        doc.remove(&[list[0], list[1], Seg::I(i), Seg::K("hooks")], Seg::I(j))?
                    }
                }
            }
        }
    }
    doc.finish(before)
}

const NOT_OURS: &str = "La línea de estado no es la que dejó Tsuba (cambió después de instalar, o nunca se instaló): \
                        no la toco.";

fn moved(what: &str, path: &str) -> String {
    format!(
        "{what} ya usa otro tsuba-agentes ({path}): no agrego otro. Para cambiarlo, corre `tsuba-agentes desinstalar` y \
         luego `tsuba-agentes instalar`."
    )
}

/// Si `me` puede desaparecer sin que nadie desinstale: dentro de una carpeta `target/` (un `cargo clean` lo borra) o
/// de un worktree de git que no es el checkout principal (se borra con el worktree). Entonces cada sesión de Claude
/// Code perdería su línea de estado y su hook de permisos fallaría. Lo dice el plan antes de «s/N»; no impide instalar.
/// Lee los `.git` de las carpetas de arriba, hasta el primero.
pub fn fragile(me: &Path) -> Option<String> {
    let dir = me.parent()?;
    let target = dir
        .ancestors()
        .any(|d| d.file_name().is_some_and(|n| n == "target"));
    // El `.git` más cercano: en el checkout principal es una carpeta; en un worktree, un archivo que apunta a
    // `<repo>/.git/worktrees/<nombre>`.
    let worktree = dir.ancestors().find_map(|d| {
        let git = d.join(".git");
        let meta = fs::symlink_metadata(&git).ok()?;
        let linked = meta.is_file()
            && fs::read_to_string(&git)
                .is_ok_and(|t| t.trim_start().starts_with("gitdir:") && t.contains("/worktrees/"));
        Some(linked.then(|| d.to_path_buf()))
    });
    let why = match (target, worktree.flatten()) {
        (false, None) => return None,
        (true, None) => "está dentro de una carpeta target/: un `cargo clean` lo borra".to_owned(),
        (false, Some(w)) => format!(
            "está dentro del worktree {}: se borra al quitar el worktree",
            w.display()
        ),
        (true, Some(w)) => format!(
            "está dentro de una carpeta target/ del worktree {}: lo borra un `cargo clean` o quitar el worktree",
            w.display()
        ),
    };
    Some(format!(
        "Ojo: {} {why}. Sin él, cada sesión de Claude Code se queda sin línea de estado y su hook de permisos falla. \
         Mejor cópialo a una ruta estable (como ~/.local/bin) y corre `instalar` desde ahí.",
        me.display()
    ))
}

/// El cambio, renglón por renglón, para leerlo antes de contestar «s»: solo las claves que cambian.
pub fn show(plan: &Plan) -> String {
    let mut out = String::new();
    if !plan.changes.is_empty() {
        out.push_str("Cambia esto; lo demás queda igual:\n");
        for c in &plan.changes {
            out.push_str(&format!("\n  {}\n", c.key));
            match (&c.before, &c.after) {
                (Some(b), Some(a)) => {
                    out.push_str(&format!("    antes:   {b}\n    después: {a}\n"))
                }
                // En una lista: va después de las que ya están, que no cambian.
                (None, Some(a)) if c.key.ends_with(']') => {
                    out.push_str(&format!("    se agrega al final: {a}\n"))
                }
                (None, Some(a)) => out.push_str(&format!("    se agrega: {a}\n")),
                (Some(b), None) => out.push_str(&format!("    se quita:  {b}\n")),
                (None, None) => {}
            }
        }
        if !plan.notes.is_empty() {
            out.push('\n');
        }
    }
    for note in &plan.notes {
        out.push_str(&format!("  · {note}\n"));
    }
    if plan.changes.is_empty() {
        out.push_str("No hay nada que cambiar.\n");
    }
    out
}

/// Respalda `old` en `backups` (`settings-<fecha>-<hora>.json`, modo 0600) y escribe `text` en `path` con un temporal en
/// la misma carpeta y `rename`, con los permisos que tenía el archivo (0600 si no existía). Si el archivo ya no dice
/// `old` (Claude Code también lo escribe), no toca nada. Devuelve la ruta del respaldo, si había qué respaldar.
pub fn apply(
    path: &Path,
    old: Option<&str>,
    text: &str,
    backups: &Path,
) -> io::Result<Option<PathBuf>> {
    let now = match fs::read_to_string(path) {
        Ok(now) => Some(now),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if now.as_deref() != old {
        return Err(io::Error::other(
            "el archivo cambió mientras preguntaba; corre el comando otra vez",
        ));
    }
    let backup = old.map(|old| backup(old, backups)).transpose()?;
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mode = fs::metadata(path).map_or(0o600, |m| m.permissions().mode() & 0o7777);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.tsuba-{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map(|()| backup)
}

fn backup(old: &str, dir: &Path) -> io::Result<PathBuf> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let stamp = estado::local(SystemTime::now()).map_or_else(
        || "sin-hora".to_owned(),
        |tm| {
            format!(
                "{}-{:02}-{:02}-{:02}{:02}{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            )
        },
    );
    let mut n = 0;
    loop {
        let name = match n {
            0 => format!("settings-{stamp}.json"),
            n => format!("settings-{stamp}-{n}.json"),
        };
        let path = dir.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(old.as_bytes())?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Lo que el instalador escribe en `statusLine.command`: `<me> linea -- '<original>'`, el original como un solo
/// argumento entre comillas simples (cada `'` escrito `'\''`), o `<me> linea` si no había (Ruling R5).
pub fn line_command(me: &str, original: Option<&str>) -> String {
    match original {
        None => format!("{} linea", word(me)),
        Some(original) => format!("{} linea -- {}", word(me), quote(original)),
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// `s` como una palabra del shell: tal cual si no tiene nada que el shell interprete; si no, entre comillas simples.
pub fn word(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./+:@%,-".contains(&b))
    {
        s.to_owned()
    } else {
        quote(s)
    }
}

/// La primera palabra de `s` (sin comillas, entre comillas simples o con `\`) y lo que sigue. `None` si `s` usa algo que
/// el instalador nunca escribe (comillas dobles, `$`, tubos…).
fn first_word(s: &str) -> Option<(String, &str)> {
    let mut word = String::new();
    let mut any = false;
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            ' ' | '\t' => return any.then(|| (word, &s[i..])),
            '\'' => loop {
                any = true;
                match chars.next()?.1 {
                    '\'' => break,
                    c => word.push(c),
                }
            },
            '\\' => {
                any = true;
                word.push(chars.next()?.1);
            }
            '"' | '$' | '`' | ';' | '|' | '&' | '<' | '>' | '(' | ')' | '\n' => return None,
            c => {
                any = true;
                word.push(c);
            }
        }
    }
    any.then_some((word, ""))
}

fn is_tsuba(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .is_some_and(|name| name == "tsuba-agentes")
}

/// La ruta de tsuba-agentes si `cmd` es `<tsuba-agentes> <sub> …`, escrito como sea.
pub(crate) fn tsuba_word(cmd: &str, sub: &str) -> Option<String> {
    let (path, rest) = first_word(cmd)?;
    let rest = rest.trim_start();
    (is_tsuba(&path) && (rest == sub || rest.starts_with(&format!("{sub} ")))).then_some(path)
}

/// La ruta de tsuba-agentes si `cmd` es su hook `sub`; el de por dentro, solo como lo escribe `dentro_command`.
fn ours(cmd: &str, sub: &str) -> Option<String> {
    match sub {
        "dentro" => parse_dentro(cmd),
        _ => tsuba_word(cmd, sub),
    }
}

/// La ruta y el original si `cmd` es exactamente lo que escribe `line_command`.
pub(crate) fn parse_line(cmd: &str) -> Option<(String, Option<String>)> {
    let (path, rest) = first_word(cmd)?;
    if !is_tsuba(&path) {
        return None;
    }
    let original = match rest {
        " linea" => None,
        _ => match first_word(rest.strip_prefix(" linea -- ")?)? {
            (original, "") => Some(original),
            _ => return None,
        },
    };
    (line_command(&path, original.as_deref()) == cmd).then_some((path, original))
}

/// Lo que el instalador escribe en el hook de por dentro: `<me> dentro` solo en un panel de Tsuba. Fuera, `cat` se traga
/// el JSON del evento y sale con 0, sin arrancar el binario.
pub fn dentro_command(me: &str) -> String {
    format!(
        r#"if [ -n "${{TSUBA_PANE-}}" ]; then exec {} dentro; else cat >/dev/null; fi"#,
        word(me)
    )
}

/// La ruta si `cmd` es exactamente lo que escribe `dentro_command`.
fn parse_dentro(cmd: &str) -> Option<String> {
    let rest = cmd.strip_prefix(r#"if [ -n "${TSUBA_PANE-}" ]; then exec "#)?;
    let (path, _) = first_word(rest)?;
    (is_tsuba(&path) && dentro_command(&path) == cmd).then_some(path)
}

/// Los eventos de `DENTRO` que ya tienen el hook de Tsuba, desde cualquier ruta.
pub fn dentro_present(settings: &Value) -> Vec<&'static str> {
    let tiene = |event: &str| {
        let list = settings.pointer(&format!("/hooks/{event}"));
        let mut list = list.and_then(Value::as_array).into_iter().flatten();
        list.any(|entry| commands(entry).any(|c| parse_dentro(c).is_some()))
    };
    DENTRO.into_iter().filter(|e| tiene(e)).collect()
}

/// Si `command` empieza con la guarda `if [ -n "${TSUBA_PANE-}" ]` (o `"$TSUBA_PANE"`): hace una cosa dentro de un panel
/// de Tsuba y otra fuera. El `mask agent-ask` envuelto así no hace nada dentro; el de `dentro_command`, solo dentro.
pub(crate) fn salta_tsuba(command: &str) -> bool {
    let c = command.trim_start();
    c.starts_with(r#"if [ -n "${TSUBA_PANE-}" ]"#) || c.starts_with(r#"if [ -n "$TSUBA_PANE" ]"#)
}

/// Los `command` de una entrada de `hooks.<evento>`.
pub(crate) fn commands(entry: &Value) -> impl Iterator<Item = &str> {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|hook| hook.get("command")?.as_str())
}

/// Un valor que se agrega, con sus claves en el orden en que se escriben.
enum J {
    Str(String),
    Num(u64),
    Bool(bool),
    Obj(Vec<(&'static str, J)>),
    Arr(Vec<J>),
}

impl J {
    fn value(&self) -> Value {
        match self {
            J::Str(s) => Value::from(s.as_str()),
            J::Num(n) => Value::from(*n),
            J::Bool(b) => Value::from(*b),
            J::Obj(members) => Value::Object(
                members
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.value()))
                    .collect(),
            ),
            J::Arr(items) => Value::Array(items.iter().map(J::value).collect()),
        }
    }

    /// El texto, al estilo del archivo; `indent` es la sangría del renglón donde empieza.
    fn render(&self, style: &Style, indent: &str) -> String {
        let inner = format!("{indent}{}", style.unit);
        let (open, close, items): (char, char, Vec<String>) = match self {
            J::Str(s) => return quoted(s),
            J::Num(n) => return n.to_string(),
            J::Bool(b) => return b.to_string(),
            J::Obj(members) => (
                '{',
                '}',
                members
                    .iter()
                    .map(|(k, v)| {
                        format!("{}{}{}", quoted(k), style.colon(), v.render(style, &inner))
                    })
                    .collect(),
            ),
            J::Arr(items) => (
                '[',
                ']',
                items.iter().map(|v| v.render(style, &inner)).collect(),
            ),
        };
        if items.is_empty() {
            format!("{open}{close}")
        } else if style.compact {
            format!("{open}{}{close}", items.join(","))
        } else {
            let nl = style.nl;
            format!(
                "{open}{nl}{inner}{}{nl}{indent}{close}",
                items.join(&format!(",{nl}{inner}"))
            )
        }
    }
}

fn quoted(s: &str) -> String {
    Value::from(s).to_string()
}

/// Cómo escribe el archivo: un renglón por clave con `unit` de sangría, o todo en uno.
struct Style {
    nl: &'static str,
    unit: String,
    compact: bool,
}

impl Style {
    fn colon(&self) -> &'static str {
        if self.compact { ":" } else { ": " }
    }
}

/// Un paso en el camino a un valor: una clave o un índice.
#[derive(Clone, Copy)]
enum Seg<'a> {
    K(&'a str),
    I(usize),
}

fn label(at: &[Seg]) -> String {
    let mut out = String::new();
    for seg in at {
        match seg {
            Seg::K(k) if out.is_empty() => out.push_str(k),
            Seg::K(k) => out.push_str(&format!(".{k}")),
            Seg::I(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

/// El archivo mientras se edita: el texto, el mismo cambio sobre un `Value` y lo que se va anotando.
struct Doc {
    text: String,
    value: Value,
    style: Style,
    changes: Vec<Change>,
    notes: Vec<String>,
}

impl Doc {
    fn new(text: &str) -> Result<Doc, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| {
            // serde_json da columna 0 cuando el error salta al leer el salto de línea: es el final del renglón anterior.
            let (line, column) = match (e.line(), e.column()) {
                (line, 0) if line > 1 => (
                    line - 1,
                    text.lines().nth(line - 2).map_or(0, |l| l.chars().count()),
                ),
                at => at,
            };
            let shown = text
                .lines()
                .nth(line.saturating_sub(1))
                .unwrap_or("")
                .trim();
            format!("el JSON no es válido en la línea {line}, columna {column} («{shown}»)")
        })?;
        if !value.is_object() {
            return Err("no es un objeto JSON".into());
        }
        let root = scan(text).ok_or("no pude leer el JSON")?;
        let spans = root.spans();
        let compact = !spans.is_empty() && !text[root.start..root.end].contains('\n');
        let unit = spans
            .first()
            .map(|&(start, _)| indent_at(text, start))
            .filter(|unit| !unit.is_empty())
            .unwrap_or("  ")
            .to_owned();
        Ok(Doc {
            text: text.to_owned(),
            value,
            style: Style {
                nl: if text.contains("\r\n") { "\r\n" } else { "\n" },
                unit,
                compact,
            },
            changes: Vec::new(),
            notes: Vec::new(),
        })
    }

    /// Anota `note` si no está ya: los cuatro hooks de por dentro dicen lo mismo.
    fn note(&mut self, note: String) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    fn root(&self) -> Result<Node, String> {
        scan(&self.text).ok_or_else(|| "no pude leer el JSON después de un cambio".to_owned())
    }

    fn splice(&mut self, range: std::ops::Range<usize>, with: &str) {
        self.text.replace_range(range, with);
    }

    /// Cambia el texto en `at` por `new`.
    fn set(&mut self, at: &[Seg], new: &str) -> Result<(), String> {
        let root = self.root()?;
        let node = root.find(at).ok_or_else(|| lost(at))?;
        let before = one_line(&self.text[node.start..node.end]);
        let after = quoted(new);
        self.splice(node.start..node.end, &after);
        *value_at(&mut self.value, at).ok_or_else(|| lost(at))? = Value::from(new);
        self.changes.push(Change {
            key: label(at),
            before: Some(before),
            after: Some(after),
        });
        Ok(())
    }

    /// Agrega `j` al final del objeto (con `key`) o de la lista (sin `key`) en `at`.
    fn append(&mut self, at: &[Seg], key: Option<&str>, j: &J) -> Result<(), String> {
        let root = self.root()?;
        let node = root.find(at).ok_or_else(|| lost(at))?;
        let spans = node.spans();
        let piece = |indent: &str, style: &Style| match key {
            Some(key) => format!(
                "{}{}{}",
                quoted(key),
                style.colon(),
                j.render(style, indent)
            ),
            None => j.render(style, indent),
        };
        let (range, with) = match spans.last() {
            None if self.style.compact => (node.start + 1..node.end - 1, piece("", &self.style)),
            None => {
                let outer = indent_at(&self.text, node.start);
                let inner = format!("{outer}{}", self.style.unit);
                let nl = self.style.nl;
                (
                    node.start + 1..node.end - 1,
                    format!("{nl}{inner}{}{nl}{outer}", piece(&inner, &self.style)),
                )
            }
            Some(&(last_start, last_end)) => {
                if self.text[node.start..node.end].contains('\n') {
                    let inner = indent_at(&self.text, last_start).to_owned();
                    let style = Style {
                        compact: false,
                        unit: self.style.unit.clone(),
                        nl: self.style.nl,
                    };
                    (
                        last_end..last_end,
                        format!(",{}{inner}{}", style.nl, piece(&inner, &style)),
                    )
                } else {
                    let style = Style {
                        compact: true,
                        unit: String::new(),
                        nl: self.style.nl,
                    };
                    (last_end..last_end, format!(",{}", piece("", &style)))
                }
            }
        };
        let after = one_line(&with);
        let after = after.trim_start_matches(", ").to_owned();
        self.splice(range, &with);
        let target = value_at(&mut self.value, at).ok_or_else(|| lost(at))?;
        let full = match (key, target) {
            (Some(key), Value::Object(map)) => {
                map.insert(key.to_owned(), j.value());
                [at, &[Seg::K(key)]].concat()
            }
            (None, Value::Array(items)) => {
                items.push(j.value());
                [at, &[Seg::I(items.len() - 1)]].concat()
            }
            _ => return Err(lost(at)),
        };
        let after = match key {
            // Sin la clave: ya está en el nombre del cambio.
            Some(key) => after
                .strip_prefix(&format!("{}: ", quoted(key)))
                .unwrap_or(&after)
                .to_owned(),
            None => after,
        };
        self.changes.push(Change {
            key: label(&full),
            before: None,
            after: Some(after),
        });
        Ok(())
    }

    /// Quita `which` (una clave o un índice) del objeto o la lista en `at`, con la coma y el espacio que lo separan.
    fn remove(&mut self, at: &[Seg], which: Seg) -> Result<(), String> {
        let full = [at, &[which]].concat();
        let root = self.root()?;
        let node = root.find(at).ok_or_else(|| lost(at))?;
        let i = match which {
            Seg::K(key) => node.index_of(key),
            Seg::I(i) => Some(i),
        }
        .ok_or_else(|| lost(&full))?;
        let spans = node.spans();
        let child = root.find(&full).ok_or_else(|| lost(&full))?;
        let before = one_line(&self.text[child.start..child.end]);
        let range = match (spans.len(), i) {
            (1, _) => node.start + 1..node.end - 1,
            (n, i) if i + 1 == n => spans[i - 1].1..spans[i].1,
            (_, i) => spans[i].0..spans[i + 1].0,
        };
        self.splice(range, "");
        match (value_at(&mut self.value, at), which) {
            (Some(Value::Object(map)), Seg::K(key)) => {
                map.remove(key);
            }
            (Some(Value::Array(items)), Seg::I(i)) if i < items.len() => {
                items.remove(i);
            }
            _ => return Err(lost(&full)),
        }
        self.changes.push(Change {
            key: label(&full),
            before: Some(before),
            after: None,
        });
        Ok(())
    }

    /// El plan, si el texto nuevo se lee igual al `Value` con los mismos cambios.
    fn finish(self, before: Value) -> Result<Plan, String> {
        let after: Value = serde_json::from_str(&self.text)
            .ok()
            .filter(|after| *after == self.value)
            .ok_or("no pude hacer el cambio sin tocar lo demás del archivo")?;
        Ok(Plan {
            before,
            after,
            notes: self.notes,
            text: self.text,
            changes: self.changes,
        })
    }
}

fn lost(at: &[Seg]) -> String {
    format!("no encontré `{}` en el JSON", label(at))
}

fn value_at<'v>(mut value: &'v mut Value, at: &[Seg]) -> Option<&'v mut Value> {
    for seg in at {
        value = match seg {
            Seg::K(k) => value.get_mut(*k)?,
            Seg::I(i) => value.get_mut(*i)?,
        };
    }
    Some(value)
}

/// La sangría del renglón donde está `pos`.
fn indent_at(text: &str, pos: usize) -> &str {
    let line = text[..pos].rfind('\n').map_or(0, |nl| nl + 1);
    let rest = &text[line..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

/// Un tramo de JSON en un renglón, para leerlo en `show`: sin saltos ni sangría fuera de los textos.
fn one_line(json: &str) -> String {
    let mut out = String::new();
    let mut in_str = false;
    let mut escaped = false;
    for c in json.chars() {
        if in_str {
            out.push(c);
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            ' ' | '\t' | '\n' | '\r' => {}
            ',' | ':' => {
                out.push(c);
                out.push(' ');
            }
            '"' => {
                in_str = true;
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// Dónde está cada valor en el texto: su tramo y, si es objeto o lista, sus hijos.
struct Node {
    start: usize,
    end: usize,
    kids: Kids,
}

enum Kids {
    Leaf,
    Obj(Vec<Member>),
    Arr(Vec<Node>),
}

struct Member {
    key: String,
    start: usize,
    value: Node,
}

impl Node {
    /// El tramo de cada hijo; el de un miembro empieza en su clave.
    fn spans(&self) -> Vec<(usize, usize)> {
        match &self.kids {
            Kids::Leaf => Vec::new(),
            Kids::Obj(members) => members.iter().map(|m| (m.start, m.value.end)).collect(),
            Kids::Arr(items) => items.iter().map(|n| (n.start, n.end)).collect(),
        }
    }

    /// La posición de `key`; si se repite, la última, que es la que vale (como en serde_json).
    fn index_of(&self, key: &str) -> Option<usize> {
        match &self.kids {
            Kids::Obj(members) => members.iter().rposition(|m| m.key == key),
            _ => None,
        }
    }

    fn find(&self, at: &[Seg]) -> Option<&Node> {
        let mut node = self;
        for seg in at {
            node = match (seg, &node.kids) {
                (Seg::K(key), Kids::Obj(members)) => &members[node.index_of(key)?].value,
                (Seg::I(i), Kids::Arr(items)) => items.get(*i)?,
                _ => return None,
            };
        }
        Some(node)
    }
}

/// Los tramos de un JSON que serde_json ya leyó sin error.
fn scan(text: &str) -> Option<Node> {
    Scanner {
        b: text.as_bytes(),
        i: 0,
    }
    .value()
}

struct Scanner<'a> {
    b: &'a [u8],
    i: usize,
}

impl Scanner<'_> {
    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.b.get(self.i) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        let found = self.b.get(self.i) == Some(&c);
        if found {
            self.i += 1;
        }
        found
    }

    fn value(&mut self) -> Option<Node> {
        self.ws();
        let start = self.i;
        let kids = match *self.b.get(start)? {
            b'{' => {
                self.i += 1;
                let mut members = Vec::new();
                if !self.eat(b'}') {
                    loop {
                        self.ws();
                        let key_start = self.i;
                        self.string()?;
                        let key = serde_json::from_slice(&self.b[key_start..self.i]).ok()?;
                        if !self.eat(b':') {
                            return None;
                        }
                        let value = self.value()?;
                        members.push(Member {
                            key,
                            start: key_start,
                            value,
                        });
                        if !self.eat(b',') {
                            break;
                        }
                    }
                    if !self.eat(b'}') {
                        return None;
                    }
                }
                Kids::Obj(members)
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                if !self.eat(b']') {
                    loop {
                        items.push(self.value()?);
                        if !self.eat(b',') {
                            break;
                        }
                    }
                    if !self.eat(b']') {
                        return None;
                    }
                }
                Kids::Arr(items)
            }
            b'"' => {
                self.string()?;
                Kids::Leaf
            }
            _ => {
                while let Some(c) = self.b.get(self.i) {
                    if matches!(c, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                        break;
                    }
                    self.i += 1;
                }
                if self.i == start {
                    return None;
                }
                Kids::Leaf
            }
        };
        Some(Node {
            start,
            end: self.i,
            kids,
        })
    }

    fn string(&mut self) -> Option<()> {
        if self.b.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        loop {
            match *self.b.get(self.i)? {
                b'\\' => self.i += 2,
                b'"' => {
                    self.i += 1;
                    return Some(());
                }
                _ => self.i += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "/Users/ana/bin/tsuba-agentes";

    /// Un settings.json como los que escribe Claude Code (dos espacios), con línea de estado propia, hooks de Raccoon y
    /// claves fuera de orden alfabético. No es el de nadie.
    const SAMPLE: &str = r#"{
  "env": {
    "DISABLE_TELEMETRY": "1"
  },
  "permissions": {
    "allow": [
      "Bash(git status:*)",
      "Read(~/notas/**)"
    ],
    "defaultMode": "default"
  },
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "bash ~/.claude/statusline-command.sh",
    "padding": 0
  },
  "hooks": {
    "PermissionRequest": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "~/.claude/hooks/estado-agente.sh",
            "timeout": 5
          }
        ]
      },
      {
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/Raccoon.app/Contents/MacOS/mask agent-ask",
            "timeout": 600
          }
        ]
      }
    ],
    "PreToolUse": [
      {
        "matcher": "AskUserQuestion|ExitPlanMode",
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/Raccoon.app/Contents/MacOS/mask agent-ask",
            "timeout": 600
          }
        ]
      }
    ]
  },
  "nota": "café \/ ñ",
  "alwaysThinkingEnabled": true,
  "cleanupPeriodDays": 1.50
}
"#;

    fn me() -> &'static Path {
        Path::new(ME)
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    fn install(text: &str) -> Plan {
        plan_install(Some(text), me()).unwrap()
    }

    fn uninstall(text: &str) -> Plan {
        plan_uninstall(text, me()).unwrap()
    }

    #[test]
    fn a_binary_that_can_vanish_is_warned() {
        let root = crate::transcripcion::tests::scratch("fragil");
        let bin = |dir: &Path| dir.join("tsuba-agentes");
        // En `target/` de un proyecto.
        let built = root.join("proyecto/target/release");
        let said = fragile(&bin(&built)).expect("target/");
        assert!(
            said.contains("cargo clean") && said.contains("~/.local/bin"),
            "{said}"
        );
        assert!(said.contains(&bin(&built).display().to_string()), "{said}");
        // En un worktree: su `.git` es un archivo que apunta a `.git/worktrees/`.
        let tree = root.join("arbol");
        fs::create_dir_all(tree.join("bin")).unwrap();
        fs::write(tree.join(".git"), "gitdir: /r/.git/worktrees/arbol\n").unwrap();
        let said = fragile(&bin(&tree.join("bin"))).expect("worktree");
        assert!(
            said.contains("worktree") && !said.contains("cargo clean"),
            "{said}"
        );
        assert!(
            fragile(&bin(&tree.join("target/debug")))
                .unwrap()
                .contains("cargo clean")
        );
        // El checkout principal (`.git` es una carpeta) y una ruta estable, no.
        let main = root.join("principal");
        fs::create_dir_all(main.join(".git")).unwrap();
        fs::create_dir_all(main.join("bin")).unwrap();
        assert_eq!(fragile(&bin(&main.join("bin"))), None);
        assert_eq!(fragile(&bin(&root.join(".local/bin"))), None);
        // Un submódulo tampoco es un worktree.
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert_eq!(fragile(&bin(&sub)), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dangling_is_a_link_to_nothing() {
        let dir = crate::transcripcion::tests::scratch("enlace");
        let real = dir.join("real.json");
        let link = dir.join("settings.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(dangling(&link), Some(real.clone()));
        fs::write(&real, "{}").unwrap();
        assert_eq!(dangling(&link), None);
        assert_eq!(dangling(&real), None);
        assert_eq!(dangling(&dir.join("no-existe.json")), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_wraps_and_uninstall_restores() {
        let plan = install(SAMPLE);
        let after = json(&plan.text);
        assert_eq!(plan.after, after);
        assert_eq!(plan.before, json(SAMPLE));
        assert_eq!(
            after["statusLine"]["command"],
            "/Users/ana/bin/tsuba-agentes linea -- 'bash ~/.claude/statusline-command.sh'"
        );
        // El hook de Tsuba va al final, con su timeout; los de Raccoon quedan iguales y en su lugar.
        let asks = after["hooks"]["PermissionRequest"].as_array().unwrap();
        assert_eq!(asks.len(), 3);
        assert_eq!(
            asks[..2],
            json(SAMPLE)["hooks"]["PermissionRequest"]
                .as_array()
                .unwrap()[..]
        );
        assert_eq!(
            asks[2],
            json(
                r#"{"hooks":[{"type":"command","command":"/Users/ana/bin/tsuba-agentes pide","timeout":600}]}"#
            )
        );
        // El de las preguntas, al final de `PreToolUse` (luego va el de por dentro); el que ya estaba queda igual.
        let pre = after["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 3);
        assert_eq!(pre[0], json(SAMPLE)["hooks"]["PreToolUse"][0]);
        assert_eq!(
            pre[1],
            json(
                r#"{"matcher":"AskUserQuestion|ExitPlanMode","hooks":[{"type":"command","command":"/Users/ana/bin/tsuba-agentes pregunta","timeout":600}]}"#
            )
        );
        // Lo demás queda igual byte por byte: mismo orden de claves, mismos escapes y el mismo `1.50`.
        let keep = |t: &str| {
            [
                "\"env\"",
                "\"permissions\"",
                "\"model\"",
                "\"statusLine\"",
                "\"hooks\"",
                "\"nota\"",
                "\"alwaysThinkingEnabled\"",
                "\"cleanupPeriodDays\"",
            ]
            .map(|k| t.find(k).unwrap())
        };
        let order = keep(&plan.text);
        assert!(order.is_sorted(), "{}", plan.text);
        assert!(plan.text.contains(r#""nota": "café \/ ñ","#));
        assert!(plan.text.contains(r#""cleanupPeriodDays": 1.50"#));
        assert!(plan.text.ends_with("}\n"));
        // El hook nuevo con la misma sangría que sus vecinos.
        assert!(
            plan.text.contains(
                "      },\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \
                 \"command\": \"/Users/ana/bin/tsuba-agentes pide\",\n            \"timeout\": 600\n          }\n        \
                 ]\n      }\n    ],\n    \"PreToolUse\""
            ),
            "{}",
            plan.text
        );

        // Desinstalar devuelve exactamente el original.
        let back = uninstall(&plan.text);
        assert_eq!(back.text, SAMPLE);
        assert_eq!(back.after, json(SAMPLE));

        // Igual con un archivo sin línea de estado ni hooks, y con uno vacío.
        for original in [
            "{\n  \"model\": \"opus\"\n}\n",
            "{}\n",
            "{\"model\":\"opus\"}",
            "{\n  \"hooks\": {\n    \"Stop\": []\n  }\n}",
            "{\n\t\"hooks\": {\n\t\t\"PermissionRequest\": [\n\t\t\t{\"hooks\": []}\n\t\t]\n\t}\n}\n",
        ] {
            let plan = install(original);
            let after = json(&plan.text);
            assert_eq!(plan.after, after, "{original}");
            assert_eq!(
                after["statusLine"]["command"],
                "/Users/ana/bin/tsuba-agentes linea"
            );
            assert_eq!(after["statusLine"]["type"], "command");
            let asks = after["hooks"]["PermissionRequest"].as_array().unwrap();
            assert_eq!(asks.last().unwrap()["hooks"][0]["timeout"], 600);
            // El de las preguntas, y después el de por dentro.
            let pre = after["hooks"]["PreToolUse"].as_array().unwrap();
            assert_eq!(pre[pre.len() - 2]["matcher"], QUESTIONS);
            assert_eq!(dentro_present(&after), DENTRO);
            assert_eq!(uninstall(&plan.text).text, original, "{}", plan.text);
        }

        // Un original con comillas simples, `$` y dobles: un solo argumento que `linea` deshace igual.
        let tricky =
            r#"{"statusLine":{"type":"command","command":"printf '%s' \"$x\" | jq -r '.a'"}}"#;
        let plan = install(tricky);
        assert_eq!(
            json(&plan.text)["statusLine"]["command"],
            r#"/Users/ana/bin/tsuba-agentes linea -- 'printf '\''%s'\'' "$x" | jq -r '\''.a'\'''"#
        );
        assert_eq!(uninstall(&plan.text).text, tricky);

        // Una ruta con espacios va entre comillas.
        let plan =
            plan_install(Some("{}"), Path::new("/Users/ana/Mis cosas/tsuba-agentes")).unwrap();
        let after = json(&plan.text);
        assert_eq!(
            after["statusLine"]["command"],
            "'/Users/ana/Mis cosas/tsuba-agentes' linea"
        );
        assert_eq!(
            after["hooks"]["PermissionRequest"][0]["hooks"][0]["command"],
            "'/Users/ana/Mis cosas/tsuba-agentes' pide"
        );
        assert_eq!(
            after["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "'/Users/ana/Mis cosas/tsuba-agentes' pregunta"
        );
        assert_eq!(uninstall(&plan.text).text, "{}");
    }

    #[test]
    fn the_wrapper_form_matches_linea() {
        assert_eq!(line_command(ME, None), "/Users/ana/bin/tsuba-agentes linea");
        assert_eq!(
            line_command(ME, Some("bash ~/.claude/statusline-command.sh")),
            "/Users/ana/bin/tsuba-agentes linea -- 'bash ~/.claude/statusline-command.sh'"
        );
        assert_eq!(
            line_command(ME, Some("it's")),
            r#"/Users/ana/bin/tsuba-agentes linea -- 'it'\''s'"#
        );
        assert_eq!(
            line_command("/a b/tsuba-agentes", Some("")),
            "'/a b/tsuba-agentes' linea -- ''"
        );
        // Lo que escribe el instalador lo corre `sh` como un solo argumento igual al original.
        for original in ["it's", "a 'b' \"c\" $HOME `x` \\n", "", "''", "ñ ✓"] {
            let cmd = line_command("/x y/tsuba-agentes", Some(original));
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("set -- {cmd}; printf '%s' \"$4\""))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), original, "{cmd}");
        }
    }

    #[test]
    fn install_twice_changes_nothing() {
        let old = pre_tool_use(Some(&[BASH]));
        for original in [SAMPLE, "{}", &old] {
            let once = install(original);
            let twice = install(&once.text);
            assert_eq!(twice.after, twice.before);
            assert_eq!(twice.text, once.text);
            assert!(twice.changes.is_empty());
            assert!(show(&twice).contains("Ya está"), "{}", show(&twice));
        }
        // Instalado desde otra ruta (el binario se movió): no se agrega un segundo hook ni se envuelve dos veces; se dice.
        let moved = plan_install(
            Some(&install(SAMPLE).text),
            Path::new("/opt/tsuba/tsuba-agentes"),
        )
        .unwrap();
        assert!(moved.changes.is_empty());
        assert_eq!(moved.after, moved.before);
        let said = moved.notes.join("\n");
        assert!(said.contains("/Users/ana/bin/tsuba-agentes"), "{said}");
        assert!(said.contains("desinstalar"), "{said}");
        // Y desinstalar con el binario nuevo quita lo del viejo.
        let back =
            plan_uninstall(&install(SAMPLE).text, Path::new("/opt/tsuba/tsuba-agentes")).unwrap();
        assert_eq!(back.text, SAMPLE);
        // Desinstalar dos veces tampoco cambia nada.
        let again = uninstall(SAMPLE);
        assert!(again.changes.is_empty());
        assert_eq!(again.text, SAMPLE);
    }

    /// Como lo dejaba un Tsuba de antes de las preguntas: la línea y el hook de permisos. En `@PRE@` va el
    /// `PreToolUse`, si hay (`pre_tool_use`).
    const OLD: &str = r#"{
  "statusLine": {
    "type": "command",
    "command": "/Users/ana/bin/tsuba-agentes linea"
  },
  "hooks": {
    "PermissionRequest": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "/Users/ana/bin/tsuba-agentes pide",
            "timeout": 600
          }
        ]
      }
    ]@PRE@
  },
  "nota": "café \/ ñ"
}
"#;

    /// Un hook `PreToolUse` que no es de Tsuba.
    const BASH: &str = concat!(
        "\n      {\n        \"matcher\": \"Bash\",\n        \"hooks\": [\n          {\n",
        "            \"type\": \"command\",\n            \"command\": \"~/.claude/hooks/revisa.sh\"\n",
        "          }\n        ]\n      }",
    );

    /// El hook de las preguntas, como lo escribe `instalar`.
    const OURS: &str = concat!(
        "\n      {\n        \"matcher\": \"AskUserQuestion|ExitPlanMode\",\n        \"hooks\": [\n          {\n",
        "            \"type\": \"command\",\n",
        "            \"command\": \"/Users/ana/bin/tsuba-agentes pregunta\",\n",
        "            \"timeout\": 600\n          }\n        ]\n      }",
    );

    /// `OLD` con `hooks.PreToolUse` hecho de `entries`, o sin él.
    fn pre_tool_use(entries: Option<&[&str]>) -> String {
        let pre = entries.map_or(String::new(), |e| {
            format!(",\n    \"PreToolUse\": [{}\n    ]", e.join(","))
        });
        OLD.replace("@PRE@", &pre)
    }

    #[test]
    fn install_adds_the_answered_hook() {
        // Lo que dejaba un Tsuba de antes de las respuestas: la línea, el de permisos y el de las preguntas. «Instalar»
        // agrega el de las respuestas, al final de `PostToolUse`, y los cuatro de por dentro; desinstalar lo quita.
        let antes = pre_tool_use(Some(&[OURS]));
        let plan = install(&antes);
        assert_eq!(plan.changes.len(), 1 + DENTRO.len(), "{}", show(&plan));
        assert_eq!(plan.changes[0].key, "hooks.PostToolUse");
        assert_eq!(
            plan.after["hooks"]["PostToolUse"][0],
            json(
                r#"{"matcher":"AskUserQuestion|ExitPlanMode","hooks":[{"type":"command","command":"/Users/ana/bin/tsuba-agentes contestada","timeout":600}]}"#
            )
        );
        assert_eq!(present(&plan.before).3, None);
        assert_eq!(present(&plan.after).3.as_deref(), Some(ME));
        assert!(
            show(&plan).contains("tsuba-agentes contestada"),
            "{}",
            show(&plan)
        );
        assert!(install(&plan.text).changes.is_empty());
        let back = uninstall(&plan.text);
        assert_eq!(present(&back.after).3, None);
        assert!(!back.text.contains("contestada"), "{}", back.text);
    }

    #[test]
    fn install_adds_the_question_hook() {
        // Con otra entrada en `PreToolUse`, la de Tsuba va al final; sin la lista, se crea. Un solo cambio, y lo demás
        // queda byte por byte.
        for (before, after, key) in [
            (
                Some(&[BASH][..]),
                Some(&[BASH, OURS][..]),
                "hooks.PreToolUse[1]",
            ),
            (None, Some(&[OURS][..]), "hooks.PreToolUse"),
        ] {
            let plan = install(&pre_tool_use(before));
            // El de las respuestas y los de por dentro también faltan; sin ellos, el texto es el de `after`, tal cual.
            let sin_el = install(&pre_tool_use(after));
            assert_eq!(plan.text, sin_el.text, "{}", plan.text);
            assert_eq!(plan.after, json(&plan.text));
            assert_eq!(plan.changes.len(), 2 + DENTRO.len(), "{}", show(&plan));
            assert_eq!(plan.changes[0].key, key);
            assert_eq!(plan.changes[1].key, "hooks.PostToolUse");
            assert_eq!(sin_el.changes.len(), 1 + DENTRO.len(), "{}", show(&sin_el));
            let pre = plan.after["hooks"]["PreToolUse"].as_array().unwrap();
            assert_eq!(
                &pre[pre.len() - 2],
                &json(
                    r#"{"matcher":"AskUserQuestion|ExitPlanMode","hooks":[{"type":"command","command":"/Users/ana/bin/tsuba-agentes pregunta","timeout":600}]}"#
                )
            );
            assert_eq!(
                present(&plan.after),
                (
                    Some(ME.to_owned()),
                    Some(ME.to_owned()),
                    Some(ME.to_owned()),
                    Some(ME.to_owned())
                )
            );
            assert_eq!(present(&plan.before).2, None);
            // Y se dice en el cambio.
            assert!(
                show(&plan).contains("tsuba-agentes pregunta"),
                "{}",
                show(&plan)
            );
        }
    }

    #[test]
    fn uninstall_removes_only_ours() {
        // La otra se queda; la de Tsuba se va.
        let installed = install(&pre_tool_use(Some(&[BASH])));
        let back = uninstall(&installed.text);
        assert_eq!(
            json(&back.text)["hooks"]["PreToolUse"],
            json(&pre_tool_use(Some(&[BASH])))["hooks"]["PreToolUse"]
        );
        assert!(!back.text.contains("pregunta"), "{}", back.text);
        // Sola, la lista se va, y `hooks` también si se queda vacío.
        let alone = pre_tool_use(Some(&[OURS]));
        assert!(uninstall(&alone).after.get("hooks").is_none());
        let stop = alone.replace("\"hooks\": {\n", "\"hooks\": {\n    \"Stop\": [],\n");
        assert_eq!(uninstall(&stop).after["hooks"], json(r#"{"Stop":[]}"#));
        let back = uninstall(&install(SAMPLE).text);
        assert_eq!(back.text, SAMPLE);
        // De otra ruta también es de Tsuba.
        let moved = pre_tool_use(Some(&[BASH, &OURS.replace("/Users/ana/bin", "/opt/tsuba")]));
        let back = uninstall(&moved);
        assert_eq!(
            json(&back.text)["hooks"]["PreToolUse"],
            json(&pre_tool_use(Some(&[BASH])))["hooks"]["PreToolUse"]
        );
    }

    #[test]
    fn uninstall_respects_a_changed_line() {
        let installed = install(SAMPLE).text;
        // Javier le agregó algo al envoltorio, o puso otra línea.
        let changed = installed.replace(
            "linea -- 'bash ~/.claude/statusline-command.sh'",
            "linea -- 'bash ~/.claude/statusline-command.sh' | head -1",
        );
        let mine = installed.replace(
            "/Users/ana/bin/tsuba-agentes linea -- 'bash ~/.claude/statusline-command.sh'",
            "bash ~/.claude/mi-linea.sh",
        );
        for text in [&changed, &mine] {
            let plan = uninstall(text);
            // La línea queda como Javier la dejó; el hook sí se quita; y lo dice.
            let after = json(&plan.text);
            assert_eq!(after["statusLine"], json(text)["statusLine"]);
            assert_eq!(after["hooks"], json(SAMPLE)["hooks"]);
            assert!(
                plan.notes.iter().any(|n| n.contains("línea de estado")),
                "{:?}",
                plan.notes
            );
            assert!(show(&plan).contains("línea de estado"), "{}", show(&plan));
        }
        // Javier puso su propia clave en la línea de Tsuba sin original: el envoltorio se queda y lo dice.
        let bare = install("{}").text.replace(
            "\"type\": \"command\",",
            "\"type\": \"command\",\n    \"padding\": 2,",
        );
        let plan = uninstall(&bare);
        assert_eq!(json(&plan.text)["statusLine"], json(&bare)["statusLine"]);
        assert!(json(&plan.text).get("hooks").is_none());
        assert!(!plan.notes.is_empty());
        // Un hook propio de Javier junto al de Tsuba en la misma entrada: solo se va el de Tsuba.
        let shared = install("{}").text.replace(
            "\"timeout\": 600\n",
            "\"timeout\": 600\n          },\n          {\n            \"type\": \"command\",\n            \"command\": \"mio\"\n",
        );
        let after = json(&uninstall(&shared).text);
        assert_eq!(
            after["hooks"]["PermissionRequest"],
            json(r#"[{"hooks":[{"type":"command","command":"mio"}]}]"#)
        );
    }

    #[test]
    fn bad_or_missing_files() {
        // Sin archivo: uno mínimo, solo con lo de Tsuba, con fin de línea.
        let plan = plan_install(None, me()).unwrap();
        assert_eq!(plan.before, Value::Null);
        let tsuba = |sub: &str| serde_json::json!({"type": "command", "command": format!("{ME} {sub}"), "timeout": 600});
        let pregunta = |sub: &str| serde_json::json!({"matcher": QUESTIONS, "hooks": [tsuba(sub)]});
        let dentro = serde_json::json!({"hooks": [
            {"type": "command", "command": dentro_command(ME), "async": true, "timeout": 10}
        ]});
        assert_eq!(
            json(&plan.text),
            serde_json::json!({
                "statusLine": {"type": "command", "command": format!("{ME} linea")},
                "hooks": {
                    "PermissionRequest": [{"hooks": [tsuba("pide")]}],
                    "PreToolUse": [pregunta("pregunta"), dentro],
                    "PostToolUse": [pregunta("contestada"), dentro],
                    "SubagentStart": [dentro],
                    "SubagentStop": [dentro],
                },
            })
        );
        assert!(plan.text.ends_with("}\n"));
        assert!(
            plan.text
                .starts_with("{\n  \"statusLine\": {\n    \"type\": \"command\",\n"),
            "{}",
            plan.text
        );
        // JSON inválido: un error con línea y columna, sin plan.
        let bad = "{\n  \"model\": \"opus\",\n  \"x\": tru\n}\n";
        for err in [
            plan_install(Some(bad), me()).err(),
            plan_uninstall(bad, me()).err(),
        ] {
            let err = err.unwrap();
            assert!(err.contains("línea 3") && err.contains("columna"), "{err}");
        }
        // Lo que no es un objeto tampoco se toca.
        assert!(plan_install(Some("[1]"), me()).is_err());
        // Una forma que Tsuba no espera (statusLine sin comando, hooks que no es objeto): esa parte no se toca, y se
        // dice, una vez por hook; los cuatro de por dentro, una vez entre todos.
        let odd = r#"{"statusLine":{"type":"command"},"hooks":[]}"#;
        let plan = plan_install(Some(odd), me()).unwrap();
        assert_eq!(plan.text, odd);
        assert_eq!(plan.notes.len(), 5, "{:?}", plan.notes);
        // Un `PreToolUse` que no es una lista: el de permisos sí se pone.
        let plan = plan_install(Some(r#"{"hooks":{"PreToolUse":{}}}"#), me()).unwrap();
        assert_eq!(present(&plan.after).1.as_deref(), Some(ME));
        assert_eq!(plan.after["hooks"]["PreToolUse"], json("{}"));
        assert!(
            plan.notes
                .iter()
                .any(|n| n.contains("hook de las preguntas")),
            "{:?}",
            plan.notes
        );
        // Una ruta que no es UTF-8 no se puede escribir en JSON.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let weird = Path::new(std::ffi::OsStr::from_bytes(b"/x/\xff/tsuba-agentes"));
            assert!(plan_install(Some("{}"), weird).is_err());
        }
    }

    #[test]
    fn a_wrapped_raccoon_hook_is_not_warned() {
        let con = |cmd: &str| {
            serde_json::json!({"hooks": {"PermissionRequest": [{"hooks": [{"type": "command", "command": cmd}]}]}})
                .to_string()
        };
        let tambien = |plan: &Plan| {
            plan.notes
                .iter()
                .any(|n| n.contains("también contesta permisos"))
        };
        let envuelto = r#"if [ -n "${TSUBA_PANE-}" ]; then cat >/dev/null; else '/Users/ana/.local/bin/mask' agent-ask; fi"#;
        assert!(!tambien(&install(&con(envuelto))));
        assert!(tambien(&install(&con(
            "'/Users/ana/.local/bin/mask' agent-ask"
        ))));
        assert!(salta_tsuba(
            r#"  if [ -n "$TSUBA_PANE" ]; then :; else mask agent-ask; fi"#
        ));
        assert!(!salta_tsuba(
            r#"mask agent-ask; if [ -n "${TSUBA_PANE-}" ]; then :; fi"#
        ));
    }

    /// La entrada de `hooks.<ev>` que lleva el hook de por dentro.
    fn de_dentro(after: &Value, ev: &str) -> Value {
        let lista = after["hooks"][ev].as_array().unwrap();
        let es = |e: &&Value| commands(e).any(|c| parse_dentro(c).is_some());
        lista.iter().find(es).cloned().unwrap_or_default()
    }

    #[test]
    fn install_adds_the_inside_hooks_async_and_guarded() {
        let plan = install("{}");
        for ev in DENTRO {
            let lista = plan.after["hooks"][ev].as_array().unwrap();
            let entrada = lista.last().unwrap();
            // Sin matcher: todas las herramientas y todos los subagentes.
            assert_eq!(
                entrada,
                &serde_json::json!({"hooks": [{
                    "type": "command",
                    "command": dentro_command(ME),
                    "async": true,
                    "timeout": 10,
                }]}),
                "{ev}"
            );
        }
        assert_eq!(
            plan.after["hooks"]["PreToolUse"].as_array().unwrap().len(),
            2
        );
        assert_eq!(
            plan.after["hooks"]["PostToolUse"].as_array().unwrap().len(),
            2
        );
        assert_eq!(dentro_present(&plan.before), Vec::<&str>::new());
        assert_eq!(dentro_present(&plan.after), DENTRO);
        // Con otros hooks en la lista, va al final, después del de las preguntas; lo demás queda igual.
        let plan = install(SAMPLE);
        let pre = plan.after["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 3);
        assert_eq!(pre[0], json(SAMPLE)["hooks"]["PreToolUse"][0]);
        assert_eq!(pre[2], de_dentro(&plan.after, "PreToolUse"));
        assert!(plan.text.contains(r#""async": true,"#), "{}", plan.text);
        // Se dice en el cambio.
        let dice = show(&plan);
        for key in [
            "hooks.PreToolUse[2]",
            "hooks.PostToolUse",
            "hooks.SubagentStart",
            "hooks.SubagentStop",
        ] {
            assert!(dice.contains(key), "{key}:\n{dice}");
        }
        assert!(dice.contains("tsuba-agentes dentro"), "{dice}");
    }

    #[test]
    fn the_guard_does_nothing_outside_tsuba() {
        use std::process::{Command, Stdio};
        let c = dentro_command("/no-existe/tsuba-agentes");
        let corre = |pane: Option<&str>| {
            let mut sh = Command::new("/bin/sh");
            sh.arg("-c")
                .arg(&c)
                .env_remove("TSUBA_PANE")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Some(pane) = pane {
                sh.env("TSUBA_PANE", pane);
            }
            let mut child = sh.spawn().unwrap();
            let escrito = child
                .stdin
                .take()
                .unwrap()
                .write_all(br#"{"hook_event_name":"PreToolUse"}"#);
            // Con la variable, la shell puede salir antes de leer (tubo roto): no importa. Sin ella, `cat` lo lee.
            if pane.is_none_or(str::is_empty) {
                escrito.unwrap();
            }
            child.wait_with_output().unwrap()
        };
        // Fuera de Tsuba (sin la variable, o vacía): se traga el JSON y sale bien, sin decir nada.
        for fuera in [corre(None), corre(Some(""))] {
            assert!(fuera.status.success(), "{fuera:?}");
            assert!(
                fuera.stdout.is_empty() && fuera.stderr.is_empty(),
                "{fuera:?}"
            );
        }
        // Dentro, toma el `exec`: con un programa que no existe, la shell sale con 127 (126 en el bash 3.2 de la Mac) y
        // dice cuál.
        let dentro = corre(Some("4127-3"));
        assert!(
            matches!(dentro.status.code(), Some(126 | 127)),
            "{dentro:?}"
        );
        let dijo = String::from_utf8_lossy(&dentro.stderr);
        assert!(dijo.contains("/no-existe/tsuba-agentes"), "{dijo}");
    }

    #[test]
    fn uninstall_removes_the_inside_hooks() {
        // Sin nada más, `hooks` se va y el archivo queda como estaba.
        for original in ["{}", "{\n  \"model\": \"opus\"\n}\n", SAMPLE] {
            let back = uninstall(&install(original).text);
            assert_eq!(back.text, original);
            assert!(!back.text.contains("dentro"), "{}", back.text);
        }
        // Uno ajeno en `SubagentStop` se queda, y su lista también.
        let ajeno =
            r#"{"hooks":{"SubagentStop":[{"hooks":[{"type":"command","command":"mio"}]}]}}"#;
        let plan = install(ajeno);
        let stop = plan.after["hooks"]["SubagentStop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[1], de_dentro(&plan.after, "SubagentStop"));
        let back = uninstall(&plan.text);
        assert_eq!(back.text, ajeno);
        assert_eq!(dentro_present(&back.after), Vec::<&str>::new());
        // De otra ruta también es de Tsuba.
        let movido = install("{}").text.replace(
            &format!("exec {ME} dentro"),
            "exec /opt/tsuba/tsuba-agentes dentro",
        );
        assert_eq!(dentro_present(&json(&movido)), DENTRO);
        assert_eq!(uninstall(&movido).text, "{}");
    }

    #[test]
    fn a_moved_binary_is_noted_for_inside_hooks() {
        // Los de por dentro apuntan a otro tsuba-agentes; lo demás, a este.
        let movido = install(SAMPLE).text.replace(
            &format!("exec {ME} dentro"),
            "exec /opt/tsuba/tsuba-agentes dentro",
        );
        let plan = install(&movido);
        assert!(plan.changes.is_empty(), "{}", show(&plan));
        assert_eq!(plan.text, movido);
        let de_dentro: Vec<_> = plan
            .notes
            .iter()
            .filter(|n| n.contains("lo que hacen los agentes"))
            .collect();
        // Una nota, no una por evento.
        assert_eq!(de_dentro.len(), 1, "{:?}", plan.notes);
        assert!(
            de_dentro[0].contains("/opt/tsuba/tsuba-agentes"),
            "{}",
            de_dentro[0]
        );
        assert!(de_dentro[0].contains("desinstalar"), "{}", de_dentro[0]);
        assert!(
            !show(&plan).contains("Ya está instalado"),
            "{}",
            show(&plan)
        );
    }

    #[test]
    fn an_old_install_is_not_installed() {
        // Lo que dejaba un Tsuba de antes de los hooks de por dentro: la línea y los tres hooks. Ya no dice «Ya está
        // instalado»: agrega los cuatro que faltan, y dice lo que ya estaba.
        let mut viejo = install(SAMPLE).after;
        for ev in DENTRO {
            let lista = viejo["hooks"][ev].as_array_mut().unwrap();
            lista.retain(|e| !commands(e).any(|c| parse_dentro(c).is_some()));
            if lista.is_empty() {
                viejo["hooks"].as_object_mut().unwrap().remove(ev);
            }
        }
        let plan = install(&serde_json::to_string_pretty(&viejo).unwrap());
        assert_eq!(plan.changes.len(), DENTRO.len(), "{}", show(&plan));
        assert_eq!(dentro_present(&plan.after), DENTRO);
        let dice = show(&plan);
        assert!(!dice.contains("Ya está instalado"), "{dice}");
        assert!(
            dice.contains("El hook de las preguntas de Tsuba ya está."),
            "{dice}"
        );
        // Y ya completo, sí.
        assert!(show(&install(&plan.text)).contains("Ya está instalado"));
    }

    #[test]
    fn parse_dentro_reads_what_it_writes() {
        for me in [
            ME,
            "/Users/ana/Mis cosas/tsuba-agentes",
            "/Users/ana/it's/tsuba-agentes",
            "/Users/ana/$HOME \"x\"/tsuba-agentes",
        ] {
            let cmd = dentro_command(me);
            assert_eq!(parse_dentro(&cmd).as_deref(), Some(me), "{cmd}");
        }
        assert_eq!(
            dentro_command(ME),
            r#"if [ -n "${TSUBA_PANE-}" ]; then exec /Users/ana/bin/tsuba-agentes dentro; else cat >/dev/null; fi"#
        );
        // Lo que no es exactamente lo que escribe, no.
        for otro in [
            format!("{ME} dentro"),
            format!("{ME} pregunta"),
            dentro_command(ME).replace(" dentro;", " dentro --mas;"),
            dentro_command(ME).replace("cat >/dev/null", "rm -rf ~"),
            format!(" {}", dentro_command(ME)),
            dentro_command("/Users/ana/bin/otro"),
            String::new(),
        ] {
            assert_eq!(parse_dentro(&otro), None, "{otro}");
        }
        // Y los demás hooks de Tsuba no la confunden con los suyos.
        assert_eq!(tsuba_word(&dentro_command(ME), "dentro"), None);
    }

    #[test]
    fn our_guard_is_not_raccoon_s() {
        // La guarda de los hooks de por dentro empieza igual que la del `mask agent-ask` envuelto: `salta_tsuba` la
        // reconoce. Pero no es Raccoon: un settings.json con todo lo de Tsuba, y sin Raccoon, no pregunta dos veces.
        assert!(salta_tsuba(&dentro_command(ME)));
        let instalado = install("{}");
        assert_eq!(dentro_present(&instalado.after), DENTRO);
        assert!(!crate::permisos::raccoon_asks(&instalado.text));
        assert!(
            !instalado
                .notes
                .iter()
                .any(|n| n.contains("también contesta permisos"))
        );
        // Aun puesta donde Raccoon escribe el suyo.
        let en_permisos = serde_json::json!({"hooks": {"PermissionRequest": [{"hooks": [
            {"type": "command", "command": dentro_command(ME)}
        ]}]}});
        assert!(!crate::permisos::raccoon_asks(&en_permisos.to_string()));
        // Con Raccoon de verdad, sí.
        assert!(crate::permisos::raccoon_asks(SAMPLE));
    }

    #[test]
    fn the_diff_shows_only_the_change() {
        let plan = install(SAMPLE);
        let text = show(&plan);
        assert!(text.contains("statusLine.command"), "{text}");
        assert!(
            text.contains("antes:   \"bash ~/.claude/statusline-command.sh\""),
            "{text}"
        );
        assert!(
            text.contains(
                "después: \"/Users/ana/bin/tsuba-agentes linea -- 'bash ~/.claude/statusline-command.sh'\""
            ),
            "{text}"
        );
        assert!(text.contains("hooks.PermissionRequest[2]"), "{text}");
        assert!(text.contains("/Users/ana/bin/tsuba-agentes pide"), "{text}");
        assert!(text.contains("hooks.PreToolUse[1]"), "{text}");
        assert!(
            text.contains("/Users/ana/bin/tsuba-agentes pregunta"),
            "{text}"
        );
        for untouched in [
            "permissions",
            "model",
            "DISABLE_TELEMETRY",
            "/Applications",
            "estado-agente",
            "padding",
            "nota",
            "alwaysThinking",
            "cleanupPeriod",
        ] {
            assert!(!text.contains(untouched), "{untouched} en:\n{text}");
        }
        // Raccoon también contesta permisos: se avisa.
        assert!(text.contains("Raccoon"), "{text}");
        // Desinstalar: también solo lo que cambia.
        let back = show(&uninstall(&plan.text));
        assert!(
            back.contains("statusLine.command")
                && back.contains("hooks.PermissionRequest[2]")
                && back.contains("hooks.PreToolUse[1]"),
            "{back}"
        );
        assert!(
            !back.contains("/Applications") && !back.contains("permissions"),
            "{back}"
        );
    }

    #[test]
    fn de_antes_knows_each_old_hook() {
        let subs = ["pide", "pregunta", "contestada", "dentro"];
        let corre = |_: &str| true;
        let todo = install("{}").after;
        for sub in subs {
            assert!(de_antes(&todo, sub, &corre), "{sub}");
            assert!(!de_antes(&json("{}"), sub, &corre), "{sub}");
            assert!(!de_antes(&Value::Null, sub, &corre), "{sub}");
        }
        // Lo de antes, con otros hooks de la persona alrededor.
        let mezcla = install(SAMPLE).after;
        for sub in subs {
            assert!(de_antes(&mezcla, sub, &corre), "{sub}");
            assert!(!de_antes(&json(SAMPLE), sub, &corre), "{sub}");
        }
        // Solo el de permisos: los demás del plugin sí trabajan.
        let mut solo = todo.clone();
        let hooks = solo["hooks"].as_object_mut().unwrap();
        hooks.retain(|ev, _| ev == "PermissionRequest");
        assert!(de_antes(&solo, "pide", &corre));
        for sub in ["pregunta", "contestada", "dentro"] {
            assert!(!de_antes(&solo, sub, &corre), "{sub}");
        }
        // Cada uno en su evento: el de permisos en otro lado no cuenta.
        let fuera = json(&format!(
            r#"{{"hooks":{{"PreToolUse":[{{"hooks":[{{"type":"command","command":"{ME} pide"}}]}}]}}}}"#
        ));
        assert!(!de_antes(&fuera, "pide", &corre));
        // El de por dentro, en cualquiera de sus eventos.
        let mut uno = todo.clone();
        let hooks = uno["hooks"].as_object_mut().unwrap();
        hooks.retain(|ev, _| ev == "SubagentStop");
        assert!(de_antes(&uno, "dentro", &corre));
        // Con el binario de antes que ya no corre, no cuenta: el viejo fallaría. Se pregunta por su ruta.
        let preguntadas = std::cell::RefCell::new(Vec::new());
        let muerto = |ruta: &str| {
            preguntadas.borrow_mut().push(ruta.to_owned());
            false
        };
        for sub in subs {
            assert!(!de_antes(&todo, sub, &muerto), "{sub}");
        }
        assert!(preguntadas.borrow().iter().all(|r| r == ME));
        assert!(!preguntadas.borrow().is_empty());
        // Si uno de dos corre, cuenta.
        let mut dos = todo.clone();
        let otro = "/Users/ana/otra/tsuba-agentes";
        dos["hooks"]["PermissionRequest"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"hooks": [{"type": "command", "command": format!("{otro} pide")}]}));
        assert!(de_antes(&dos, "pide", &|r: &str| r == otro));
        // Un sub que no es de antes, nunca.
        assert!(!de_antes(&todo, "inicio", &corre));
    }

    /// Los hooks del plugin (`paneles/tsuba/hooks/hooks.json`) son los de `instalar`: el mismo matcher, los mismos
    /// `timeout` y los de por dentro en los mismos eventos.
    #[test]
    fn the_plugin_hooks_are_the_installer_s() {
        let archivo = json(include_str!("../../../paneles/tsuba/hooks/hooks.json"));
        let hooks = archivo["hooks"].as_object().unwrap();
        let mut dentro = Vec::new();
        let mut vistos = Vec::new();
        for (evento, entradas) in hooks {
            for entrada in entradas.as_array().unwrap() {
                let matcher = entrada.get("matcher").and_then(Value::as_str);
                for hook in entrada["hooks"].as_array().unwrap() {
                    let comando = hook["command"].as_str().unwrap();
                    let sub = comando
                        .strip_prefix(
                            r#"if [ -n "${TSUBA_AGENTES-}" ]; then exec "$TSUBA_AGENTES" "#,
                        )
                        .and_then(|r| r.split_once(' '))
                        .map(|(sub, _)| sub)
                        .unwrap_or_else(|| panic!("{evento}: {comando}"));
                    let timeout = hook["timeout"].as_u64();
                    let asincrono = hook.get("async").and_then(Value::as_bool);
                    match sub {
                        "pide" | "pregunta" | "contestada" => {
                            let (ev, m) = match sub {
                                "pide" => ("PermissionRequest", None),
                                "pregunta" => ("PreToolUse", Some(QUESTIONS)),
                                _ => ("PostToolUse", Some(QUESTIONS)),
                            };
                            assert_eq!((evento.as_str(), matcher), (ev, m), "{sub}");
                            assert_eq!(timeout, Some(TIMEOUT), "{sub}");
                            assert_eq!(asincrono, None, "{sub}");
                        }
                        "dentro" => {
                            assert_eq!(matcher, None, "{evento}");
                            assert_eq!(timeout, Some(DENTRO_TIMEOUT), "{evento}");
                            assert_eq!(asincrono, Some(true), "{evento}");
                            dentro.push(evento.as_str());
                        }
                        "inicio" => assert_eq!(evento, "SessionStart"),
                        otro => panic!("{evento}: sub que no va, {otro}"),
                    }
                    vistos.push(sub);
                }
            }
        }
        dentro.sort_unstable();
        let mut quiere = DENTRO.to_vec();
        quiere.sort_unstable();
        assert_eq!(dentro, quiere);
        vistos.sort_unstable();
        assert_eq!(
            vistos,
            [
                "contestada",
                "dentro",
                "dentro",
                "dentro",
                "dentro",
                "inicio",
                "pide",
                "pregunta"
            ]
        );
    }

    #[test]
    fn vive_finds_the_old_binary_like_the_shell() {
        use std::ffi::OsStr;
        let root = crate::transcripcion::tests::scratch("vive");
        let hacer = |dir: &str, modo: u32| {
            let bin = root.join(dir).join("tsuba-agentes");
            fs::create_dir_all(bin.parent().unwrap()).unwrap();
            fs::write(&bin, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&bin, Permissions::from_mode(modo)).unwrap();
            bin
        };
        let corre = hacer("corre", 0o755);
        let sin_x = hacer("sin-x", 0o644);
        // Una carpeta con el nombre y el bit de ejecución tampoco.
        fs::create_dir_all(root.join("carpeta/tsuba-agentes")).unwrap();
        let s = |p: &Path| p.to_str().unwrap().to_owned();
        let (home, path) = (Some(root.as_os_str()), None::<&OsStr>);
        assert!(vive(&s(&corre), home, path));
        assert!(!vive(&s(&sin_x), home, path));
        assert!(!vive(&s(&root.join("no-esta/tsuba-agentes")), home, path));
        assert!(!vive(&s(&root.join("carpeta/tsuba-agentes")), home, path));
        // `~/…`, en la carpeta de la persona; sin ella, no.
        assert!(vive("~/corre/tsuba-agentes", home, path));
        assert!(!vive("~/sin-x/tsuba-agentes", home, path));
        assert!(!vive("~/corre/tsuba-agentes", None, path));
        assert!(!vive("~/corre/tsuba-agentes", Some(OsStr::new("")), path));
        // Sin `/`, en el PATH.
        let en_path = std::env::join_paths([root.join("sin-x"), root.join("corre")]).unwrap();
        assert!(vive("tsuba-agentes", home, Some(&en_path)));
        let sin = std::env::join_paths([root.join("sin-x"), root.join("carpeta")]).unwrap();
        assert!(!vive("tsuba-agentes", home, Some(&sin)));
        assert!(!vive("tsuba-agentes", home, None));
        let _ = fs::remove_dir_all(&root);
    }
}
