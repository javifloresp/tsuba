//! Las acciones del detalle (spec 5.1): aprobar un PR, fusionarlo en dos pasos, empezar un issue aquí o en un worktree
//! y revisar un PR en un worktree. Las que van a GitHub o a `git` corren en un hilo, nunca en el bucle del protocolo.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};
use tsuba_plugin::MenuItem;

use crate::api::{Api, Resp, cifrar};
use crate::datos::github::{Ci, Pr, Review};
use crate::idioma::t;
use crate::repo;

/// El largo máximo del título en la rama de un issue.
const SLUG: usize = 40;

/// Cómo se fusiona un PR. Su `merge_method` es también la primera parte de su botón (`squash:318`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metodo {
    Squash,
    Merge,
    Rebase,
}

impl Metodo {
    /// En el orden del boceto.
    const TODOS: [Metodo; 3] = [Metodo::Squash, Metodo::Merge, Metodo::Rebase];

    /// El `merge_method` de la API.
    pub fn api(self) -> &'static str {
        match self {
            Metodo::Squash => "squash",
            Metodo::Merge => "merge",
            Metodo::Rebase => "rebase",
        }
    }

    /// El método de un botón del menú (`rebase` de `rebase:318`).
    pub fn del_boton(que: &str) -> Option<Metodo> {
        Metodo::TODOS.into_iter().find(|m| m.api() == que)
    }

    /// Si el repo lo permite, según `GET /repos/o/r`. Sin el campo (GitHub no siempre lo da), se ofrece, y si no se
    /// puede, GitHub lo dice al fusionar.
    fn permitido(self, info: &Value) -> bool {
        let campo = match self {
            Metodo::Squash => "allow_squash_merge",
            Metodo::Merge => "allow_merge_commit",
            Metodo::Rebase => "allow_rebase_merge",
        };
        info.get(campo).and_then(Value::as_bool).unwrap_or(true)
    }

    /// Su renglón del menú en `lang`, con lo que deja en la base (boceto del 10-dic).
    fn texto(self, pr: &Pr, lang: &str) -> String {
        let commits = pr.detalle.as_ref().map_or(0, |d| d.commits);
        let clave = match (self, commits) {
            (Metodo::Squash, _) => "squash",
            (Metodo::Merge, 0) => "merge",
            (Metodo::Merge, 1) => "merge-1",
            (Metodo::Merge, _) => "merge-n",
            (Metodo::Rebase, 0) => "rebase",
            (Metodo::Rebase, 1) => "rebase-1",
            (Metodo::Rebase, _) => "rebase-n",
        };
        t(lang, clave)
            .replace("{base}", &pr.base)
            .replace("{n}", &commits.to_string())
    }
}

/// Lo elegido en el menú de fusionar de un PR y, si GitHub no lo fusionó, lo que dijo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Eleccion {
    /// `None`: el primero que permite el repo.
    pub metodo: Option<Metodo>,
    /// «Borrar la rama al fusionar»; `None`: lo de omisión según la rama (`borra`).
    pub borrar: Option<bool>,
    pub error: Option<String>,
}

impl Eleccion {
    /// Si se borra la rama `head` al fusionar: lo que marcó la persona o, si no tocó la casilla, sí en una rama de
    /// trabajo y no en una que vive (R-23).
    pub fn borra(&self, head: &str) -> bool {
        self.borrar.unwrap_or_else(|| !se_queda(head))
    }
}

/// Las ramas que no se borran por omisión al fusionarlas (R-23): `main`, `master`, `develop` y `release/…`.
fn se_queda(rama: &str) -> bool {
    matches!(rama, "main" | "master" | "develop") || rama.starts_with("release/")
}

/// El método con el que se va a fusionar: el elegido si el repo lo permite; si no, el primero que permite.
pub fn metodo_elegido(info: &Value, eleccion: &Eleccion) -> Option<Metodo> {
    let permitidos = || Metodo::TODOS.into_iter().filter(|m| m.permitido(info));
    eleccion
        .metodo
        .filter(|m| permitidos().any(|p| p == *m))
        .or_else(|| permitidos().next())
}

/// Aprueba el PR `n` de `repo` («o/r») en la cabeza `sha`, la que se vio: `POST /repos/o/r/pulls/{n}/reviews` con
/// `commit_id`. Si alguien empujó después, la aprobación queda en el commit que se revisó, no en el nuevo.
pub fn aprobar(api: &Api, repo: &str, n: u32, sha: &str) -> Resp {
    api.send(
        "POST",
        &format!("/repos/{repo}/pulls/{n}/reviews"),
        json!({"event": "APPROVE", "commit_id": sha}),
    )
}

/// El menú de «Fusionar» (spec 5.1): los métodos que permite el repo (`info`, de `GET /repos/o/r`) con el elegido
/// marcado, «Borrar la rama al fusionar» si la rama es de este repo, lo que dijo GitHub si no se pudo y, al final,
/// «Fusionar ahora en <base>». Solo ese último manda algo a GitHub. En `lang`.
pub fn menu_fusionar(info: &Value, pr: &Pr, eleccion: &Eleccion, lang: &str) -> Vec<MenuItem> {
    let n = pr.number;
    let elegido = metodo_elegido(info, eleccion);
    let item = |text: String, button: String, checked, danger| MenuItem {
        text,
        button,
        checked,
        danger,
    };
    let mut menu: Vec<MenuItem> = Metodo::TODOS
        .into_iter()
        .filter(|m| m.permitido(info))
        .map(|m| {
            let boton = format!("{}:{n}", m.api());
            item(m.texto(pr, lang), boton, Some(Some(m) == elegido), false)
        })
        .collect();
    if pr.detalle.as_ref().is_some_and(|d| d.propia) {
        let texto = t(lang, "borrar-rama").into();
        menu.push(item(
            texto,
            format!("borrar:{n}"),
            Some(eleccion.borra(&pr.head)),
            false,
        ));
    }
    if let Some(error) = &eleccion.error {
        menu.push(item(error.clone(), format!("nota:{n}"), None, false));
    }
    // La cabeza y la base que se ven van en el id: «Fusionar ahora» fusiona esa cabeza en esa base, o nada. Una rama
    // de git no lleva «:», así que la base va al final entera.
    let sha = pr.detalle.as_ref().map_or("", |d| d.sha.as_str());
    let ahora = t(lang, "fusionar-ahora").replace("{base}", &pr.base);
    menu.push(item(
        ahora,
        format!("ahora:{n}:{sha}:{}", pr.base),
        None,
        true,
    ));
    menu
}

/// Fusiona el PR `n` de `repo` con `metodo`: `PUT /repos/o/r/pulls/{n}/merge`, con `sha` (la cabeza que se vio: si
/// cambió, GitHub contesta 409 y no fusiona). Sin `sha` no se fusiona. Solo si contesta `merged: true`, borra la rama
/// `borrar` (`DELETE /repos/o/r/git/refs/heads/{rama}`). Devuelve lo que contestó la fusión; lo que dice el plugin,
/// en `lang`.
pub fn fusionar(
    api: &Api,
    repo: &str,
    n: u32,
    metodo: Metodo,
    sha: &str,
    borrar: Option<&str>,
    lang: &str,
) -> Resp {
    if sha.is_empty() {
        return Resp::Rejected {
            status: 0,
            message: t(lang, "sin-cabeza").into(),
        };
    }
    let cuerpo = json!({"merge_method": metodo.api(), "sha": sha});
    let resp = api.send("PUT", &format!("/repos/{repo}/pulls/{n}/merge"), cuerpo);
    let fusionado =
        matches!(&resp, Resp::Fresh { body, .. } if body.get("merged") == Some(&Value::Bool(true)));
    if fusionado && let Some(rama) = borrar.filter(|r| !r.is_empty()) {
        let rama: Vec<String> = rama.split('/').map(cifrar).collect();
        let ruta = format!("/repos/{repo}/git/refs/heads/{}", rama.join("/"));
        // Ya fusionado, que la rama no se borre (el repo la borra solo, o ya no está) no es un error de la fusión.
        if let Resp::Rejected { status, message } = api.send("DELETE", &ruta, Value::Null) {
            eprintln!("github: la rama del PR #{n} no se borró ({status}): {message}");
        }
    }
    resp
}

/// Por qué «Fusionar» está apagado (spec 5.1): la CI falla, faltan revisiones o GitHub no lo permite, según su
/// `mergeable_state`. `None` si se puede, o si GitHub todavía lo está calculando (`unknown`): entonces lo dice al
/// fusionar. En `lang`.
pub fn por_que_no(pr: &Pr, lang: &str) -> Option<String> {
    let clave = if matches!(pr.ci, Ci::Falla(_)) {
        "ci-falla-larga"
    } else if pr.review == Review::Pendiente {
        "faltan-revisiones"
    } else {
        match pr.detalle.as_ref()?.estado.as_str() {
            "dirty" => "conflictos",
            "behind" => "atras",
            "draft" => "borrador",
            "blocked" => "no-permite",
            _ => return None,
        }
    };
    Some(t(lang, clave).replace("{base}", &pr.base))
}

/// La rama de un issue: `issue/<n>-<título>`, con el título en minúsculas ASCII, sin acentos, con `-` entre palabras
/// y de a lo más 40 letras, cortado entre palabras.
pub fn rama_del_issue(n: u32, titulo: &str) -> String {
    let ascii: String = titulo
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'ý' | 'ÿ' => 'y',
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    let mut slug = String::new();
    for palabra in ascii.split_whitespace() {
        let mas = if slug.is_empty() { 0 } else { 1 } + palabra.len();
        if slug.len() + mas > SLUG {
            if slug.is_empty() {
                slug = palabra[..SLUG].into();
            }
            break;
        }
        if !slug.is_empty() {
            slug.push('-');
        }
        slug.push_str(palabra);
    }
    if slug.is_empty() {
        format!("issue/{n}")
    } else {
        format!("issue/{n}-{slug}")
    }
}

/// Dónde va el worktree del PR o issue `n`: junto al checkout, `<padre de root>/<repo>-<n>` (`~/Sites/kiosko-api-304`).
pub fn ruta_worktree(root: &Path, repo: &str, n: u32) -> PathBuf {
    root.parent().unwrap_or(root).join(format!("{repo}-{n}"))
}

/// Si el árbol de `root` está limpio: `git status --porcelain` vacío. Lo que dice si no se pudo, en `lang`.
pub fn arbol_limpio(root: &Path, lang: &str) -> Result<bool, String> {
    Ok(git(root, &[os("status"), os("--porcelain")], lang)?
        .trim()
        .is_empty())
}

/// «Empezar aquí»: el plugin mismo cambia `root` a la rama del issue, sin escribir en la terminal (spec 5.2). Solo con
/// el árbol limpio. La rama sale de `origin/<base>`, recién traída (`traer_base`), sin seguirla (un `git push` la
/// publica con su nombre); si ya existe, solo cambia a ella. Lo que dice si no se pudo, en `lang`.
pub fn empezar_aqui(root: &Path, rama: &str, base: &str, lang: &str) -> Result<(), String> {
    if !arbol_limpio(root, lang)? {
        return Err(t(lang, "sin-guardar").into());
    }
    if existe_rama(root, rama, lang) {
        git(root, &[os("switch"), os("--quiet"), os(rama)], lang)?;
    } else {
        traer_base(root, base, lang);
        let desde = format!("origin/{base}");
        let args = [os("switch"), os("--quiet"), os("--no-track"), os("-c")];
        git(root, &[&args[..], &[os(rama), os(&desde)]].concat(), lang)?;
    }
    Ok(())
}

/// «Empezar en worktree»: `git worktree add -b <rama> <ruta> origin/<base>`, con la base recién traída y sin seguirla
/// (como «Empezar aquí»). Si la rama ya existe, el worktree va en ella; si la carpeta ya existe, el issue ya se empezó: solo se abre.
/// Lo que dice si no se pudo, en `lang`.
pub fn empezar_en_worktree(
    root: &Path,
    rama: &str,
    base: &str,
    ruta: &Path,
    lang: &str,
) -> Result<(), String> {
    if ruta.exists() {
        return Ok(());
    }
    let ruta = ruta.as_os_str();
    if existe_rama(root, rama, lang) {
        git(root, &[os("worktree"), os("add"), ruta, os(rama)], lang)?;
    } else {
        traer_base(root, base, lang);
        let desde = format!("origin/{base}");
        let args = [os("worktree"), os("add"), os("--no-track"), os("-b")];
        git(
            root,
            &[&args[..], &[os(rama), ruta, os(&desde)]].concat(),
            lang,
        )?;
    }
    Ok(())
}

/// «Revisar en worktree»: trae la cabeza del PR `n` a la rama `pr/<n>` (`git fetch origin +pull/<n>/head:pr/<n>`, con
/// `+` para que un force-push del PR no lo rompa) y hace su worktree en `ruta`. Si la carpeta ya existe, solo se abre.
/// Lo que dice si no se pudo, en `lang`.
pub fn revisar_en_worktree(root: &Path, n: u32, ruta: &Path, lang: &str) -> Result<(), String> {
    if ruta.exists() {
        return Ok(());
    }
    let rama = format!("pr/{n}");
    let refspec = format!("+pull/{n}/head:{rama}");
    // Sin la línea de git: podría traer la URL del remoto con sus credenciales.
    git(
        root,
        &[os("fetch"), os("--quiet"), os("origin"), os(&refspec)],
        lang,
    )
    .map_err(|_| t(lang, "no-trajo-pr").replace("{n}", &n.to_string()))?;
    git(
        root,
        &[os("worktree"), os("add"), ruta.as_os_str(), os(&rama)],
        lang,
    )?;
    Ok(())
}

/// `git fetch origin <base>`, para que una rama nueva parta de lo último de GitHub. Si no se puede (sin red), se sigue con
/// el `origin/<base>` que ya está: no es un error.
fn traer_base(root: &Path, base: &str, lang: &str) {
    let _ = git(
        root,
        &[os("fetch"), os("--quiet"), os("origin"), os(base)],
        lang,
    );
}

fn existe_rama(root: &Path, rama: &str, lang: &str) -> bool {
    let llave = format!("refs/heads/{rama}");
    git(
        root,
        &[os("rev-parse"), os("--verify"), os("--quiet"), os(&llave)],
        lang,
    )
    .is_ok()
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

/// `git` en `dir`, con el entorno limpio de `repo::git` y sin preguntas por la terminal: lo que escribió, o la última
/// línea de su error (si no hay, o no corrió, lo dice en `lang`).
fn git(dir: &Path, args: &[&OsStr], lang: &str) -> Result<String, String> {
    let out = repo::git(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| t(lang, "no-corrio-git").replace("{t}", &e.to_string()))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    let linea = error.lines().rev().map(str::trim).find(|l| !l.is_empty());
    Err(linea.unwrap_or(t(lang, "git-no-pudo")).into())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::{Command, Stdio};
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant, SystemTime};

    use serde_json::json;
    use tsuba_plugin::{Block, Button};

    use super::*;
    use crate::api::Secret;
    use crate::api::tests::{servidor, servidor_rutas};
    use crate::datos::github::{Ci, Detalle, Review};
    use crate::datos::tests::{aplicar_todo, datos, github, pr, split, token};
    use crate::datos::{Datos, Pestana};

    fn cred(t: &Secret) -> Option<(&Secret, &str)> {
        Some((t, "ana"))
    }

    /// Un PR que se puede fusionar: CI que pasa, aprobado y `clean`, de una rama del mismo repo.
    fn fusionable() -> Pr {
        let mut p = pr(318);
        p.head = "feat/vendedor-recibos".into();
        p.ci = Ci::Pasa;
        p.review = Review::Aprobado;
        p.detalle = Some(Detalle {
            sha: "aaa318".into(),
            commits: 6,
            estado: "clean".into(),
            propia: true,
            ..Detalle::default()
        });
        p
    }

    fn textos(menu: &[MenuItem]) -> Vec<(&str, Option<bool>, bool)> {
        menu.iter()
            .map(|m| (m.text.as_str(), m.checked, m.danger))
            .collect()
    }

    #[test]
    fn the_merge_menu_lists_allowed_methods() {
        let todos = json!({"allow_squash_merge": true, "allow_merge_commit": true, "allow_rebase_merge": true});
        let p = fusionable();
        let menu = menu_fusionar(&todos, &p, &Eleccion::default(), "es");
        assert_eq!(
            textos(&menu),
            [
                ("Squash y fusionar · 1 commit en main", Some(true), false),
                ("Fusionar con commit · guarda los 6", Some(false), false),
                ("Rebase y fusionar · 6 commits", Some(false), false),
                ("Borrar la rama al fusionar", Some(true), false),
                ("Fusionar ahora en main", None, true),
            ]
        );
        let botones: Vec<&str> = menu.iter().map(|m| m.button.as_str()).collect();
        assert_eq!(
            botones,
            [
                "squash:318",
                "merge:318",
                "rebase:318",
                "borrar:318",
                "ahora:318:aaa318:main"
            ]
        );
        // Un repo que solo permite squash: un solo método.
        let solo = json!({"allow_squash_merge": true, "allow_merge_commit": false, "allow_rebase_merge": false});
        let menu = menu_fusionar(&solo, &p, &Eleccion::default(), "es");
        assert_eq!(
            textos(&menu),
            [
                ("Squash y fusionar · 1 commit en main", Some(true), false),
                ("Borrar la rama al fusionar", Some(true), false),
                ("Fusionar ahora en main", None, true),
            ]
        );
        // Lo elegido se marca; lo que no permite el repo no se elige aunque se haya elegido antes.
        let rebase = Eleccion {
            metodo: Some(Metodo::Rebase),
            borrar: Some(false),
            error: Some("Head branch was modified. Review and try the merge again.".into()),
        };
        let menu = menu_fusionar(&todos, &p, &rebase, "es");
        assert_eq!(menu[2].checked, Some(true));
        assert_eq!(menu[3].checked, Some(false));
        // Lo que dijo GitHub va en una línea, antes de «Fusionar ahora».
        assert_eq!(
            menu[4].text,
            "Head branch was modified. Review and try the merge again."
        );
        assert_eq!(menu[0].checked, Some(false));
        let menu = menu_fusionar(&solo, &p, &rebase, "es");
        assert_eq!(menu[0].checked, Some(true));
        // La rama de un fork no es de este repo: no se ofrece borrarla.
        let mut ajeno = fusionable();
        ajeno.detalle.as_mut().unwrap().propia = false;
        let menu = menu_fusionar(&solo, &ajeno, &Eleccion::default(), "es");
        assert!(!menu.iter().any(|m| m.button == "borrar:318"));
    }

    #[test]
    fn deleting_the_branch_is_off_by_default_on_long_lived_heads() {
        let todos = json!({"allow_squash_merge": true});
        for (head, marcada) in [
            ("feat/vendedor-recibos", true),
            ("issue/304-reembolsos", true),
            ("release-notas", true),
            ("hotfix/main", true),
            ("main", false),
            ("master", false),
            ("develop", false),
            ("release/1.2", false),
        ] {
            let mut p = fusionable();
            p.head = head.into();
            let menu = menu_fusionar(&todos, &p, &Eleccion::default(), "es");
            let borrar = menu.iter().find(|m| m.button == "borrar:318").unwrap();
            assert_eq!(borrar.checked, Some(marcada), "{head}");
        }
    }

    /// Un GitHub falso donde el PR 318 se puede fusionar y su rama es `release/1.2`.
    fn de_release() -> impl Fn(&str) -> (String, String) {
        let base = fusionable_en(("HTTP/1.1 200 OK", r#"{"merged":true}"#));
        move |ruta: &str| {
            if ruta == "/repos/o/r/pulls/318" {
                let mut pull: Value =
                    serde_json::from_str(crate::datos::tests::fixture("pull-318")).unwrap();
                pull["head"]["ref"] = "release/1.2".into();
                ("HTTP/1.1 200 OK".into(), pull.to_string())
            } else {
                base(ruta)
            }
        }
    }

    #[test]
    fn a_release_branch_stays_unless_marked() {
        let borrar_de = |d: &mut Datos| {
            fusionar_de(d)
                .menu
                .iter()
                .find(|m| m.button == "borrar:318")
                .and_then(|m| m.checked)
        };
        // Sin tocar la casilla: se fusiona y la rama se queda.
        let (base, pedidos) = servidor_rutas(de_release());
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        assert_eq!(borrar_de(&mut d), Some(false));
        pedidos.try_iter().count();
        d.clic("ahora:318:aaa318:main", cred(&t));
        aplicar_todo(&mut d, &rx);
        let hechos = pedidos_de(&pedidos);
        assert!(
            hechos.contains(&"put /repos/o/r/pulls/318/merge".into()),
            "{hechos:?}"
        );
        assert!(
            !hechos.iter().any(|p| p.starts_with("delete")),
            "{hechos:?}"
        );
        // La persona la marca (y la desmarca y la vuelve a marcar) en el menú: entonces sí se borra.
        let (base, pedidos) = servidor_rutas(de_release());
        let (mut d, rx) = con_el_318(&base);
        for marcada in [true, false, true] {
            assert!(d.clic("borrar:318", cred(&t)).is_empty());
            assert_eq!(borrar_de(&mut d), Some(marcada));
        }
        pedidos.try_iter().count();
        d.clic("ahora:318:aaa318:main", cred(&t));
        aplicar_todo(&mut d, &rx);
        let hechos = pedidos_de(&pedidos);
        assert!(
            hechos.contains(&"delete /repos/o/r/git/refs/heads/release/1.2".into()),
            "{hechos:?}"
        );
    }

    #[test]
    fn the_merge_menu_reads_in_english() {
        let todos = json!({"allow_squash_merge": true, "allow_merge_commit": true, "allow_rebase_merge": true});
        let menu = menu_fusionar(&todos, &fusionable(), &Eleccion::default(), "en");
        assert_eq!(
            textos(&menu),
            [
                ("Squash and merge · 1 commit into main", Some(true), false),
                ("Create a merge commit · keeps all 6", Some(false), false),
                ("Rebase and merge · 6 commits", Some(false), false),
                ("Delete the branch after merging", Some(true), false),
                ("Merge now into main", None, true),
            ]
        );
        let mut p = fusionable();
        p.detalle.as_mut().unwrap().estado = "behind".into();
        assert_eq!(
            por_que_no(&p, "en").as_deref(),
            Some("The branch is behind main")
        );
    }

    #[test]
    fn why_merge_is_off() {
        assert_eq!(por_que_no(&fusionable(), "es"), None);
        let mut p = fusionable();
        p.ci = Ci::Falla("lint".into());
        assert_eq!(por_que_no(&p, "es"), Some("La CI falla".into()));
        let mut p = fusionable();
        p.review = Review::Pendiente;
        assert_eq!(por_que_no(&p, "es"), Some("Faltan revisiones".into()));
        for (estado, dice) in [
            ("dirty", Some("Tiene conflictos con main")),
            ("behind", Some("La rama va atrás de main")),
            ("draft", Some("Es un borrador")),
            ("blocked", Some("GitHub no lo permite")),
            ("unstable", None),
            ("unknown", None),
        ] {
            let mut p = fusionable();
            p.detalle.as_mut().unwrap().estado = estado.into();
            assert_eq!(por_que_no(&p, "es").as_deref(), dice, "{estado}");
        }
    }

    /// Un GitHub falso donde el PR 318 se puede fusionar (su CI pasa, el repo permite squash y rebase) y `merge`
    /// contesta `fusion`.
    fn fusionable_en(fusion: (&'static str, &'static str)) -> impl Fn(&str) -> (String, String) {
        move |ruta: &str| {
            let ok = |cuerpo: &str| ("HTTP/1.1 200 OK".to_string(), cuerpo.to_string());
            if ruta == "/repos/o/r" {
                ok(
                    r#"{"default_branch":"main","allow_squash_merge":true,"allow_merge_commit":false,"allow_rebase_merge":true}"#,
                )
            } else if ruta.starts_with("/repos/o/r/commits/aaa318/check-runs") {
                ok(
                    r#"{"check_runs":[{"name":"tests","status":"completed","conclusion":"success"}]}"#,
                )
            } else if ruta == "/repos/o/r/pulls/318/merge" {
                (fusion.0.into(), fusion.1.into())
            } else if ruta.starts_with("/repos/o/r/git/refs/heads/") {
                ("HTTP/1.1 204 No Content".into(), String::new())
            } else {
                github(ruta)
            }
        }
    }

    /// La capa con el PR 318 elegido y su detalle ya leído.
    fn con_el_318(base: &str) -> (Datos, Receiver<crate::datos::Llegada>) {
        let (mut d, rx) = datos(base);
        let t = token();
        d.abrir(Pestana::Prs);
        d.pedir(cred(&t), false);
        aplicar_todo(&mut d, &rx);
        (d, rx)
    }

    /// La capa de ahora, aunque sea igual a la última que se mandó (reabrirla la vuelve a mandar).
    fn capa_de(d: &mut Datos) -> tsuba_plugin::Split {
        d.abrir(Pestana::Prs);
        split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()))
    }

    fn fusionar_de(d: &mut Datos) -> Button {
        let s = capa_de(d);
        s.detail
            .buttons
            .into_iter()
            .find(|b| b.button == "fusionar:318")
            .expect("el botón de fusionar")
    }

    /// Las rutas pedidas, con su método: `put /repos/o/r/pulls/318/merge`.
    fn pedidos_de(pedidos: &Receiver<String>) -> Vec<String> {
        pedidos
            .try_iter()
            .map(|p| p.split(' ').take(2).collect::<Vec<_>>().join(" "))
            .collect()
    }

    #[test]
    fn merging_takes_two_steps() {
        let (base, pedidos) = servidor_rutas(fusionable_en((
            "HTTP/1.1 200 OK",
            r#"{"sha":"bbb","merged":true,"message":"Pull Request successfully merged"}"#,
        )));
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        let boton = fusionar_de(&mut d);
        assert_eq!(boton.off, None);
        assert_eq!(
            textos(&boton.menu),
            [
                ("Squash y fusionar · 1 commit en main", Some(true), false),
                ("Rebase y fusionar · 6 commits", Some(false), false),
                ("Borrar la rama al fusionar", Some(true), false),
                ("Fusionar ahora en main", None, true),
            ]
        );
        pedidos.try_iter().count();
        // El primer clic solo abre el menú; elegir el método tampoco manda nada.
        assert!(d.clic("fusionar:318", cred(&t)).is_empty());
        assert!(d.clic("rebase:318", cred(&t)).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(pedidos_de(&pedidos), Vec::<String>::new());
        assert_eq!(fusionar_de(&mut d).menu[1].checked, Some(true));
        // «Fusionar ahora en main»: la fusión con el método elegido y la cabeza que se vio, y después se borra la rama.
        assert!(d.clic("ahora:318:aaa318:main", cred(&t)).is_empty());
        aplicar_todo(&mut d, &rx);
        let todos: Vec<String> = pedidos.try_iter().collect();
        let put = todos
            .iter()
            .position(|p| p.starts_with("put /repos/o/r/pulls/318/merge "))
            .expect("la fusión");
        assert!(
            todos[put].ends_with(r#"{"merge_method":"rebase","sha":"aaa318"}"#),
            "{}",
            todos[put]
        );
        let borra = todos
            .iter()
            .position(|p| p.starts_with("delete /repos/o/r/git/refs/heads/feat/vendedor-recibos "))
            .expect("la rama se borra");
        assert!(put < borra);
        // Y la lista se pone al día sin esperar el sondeo.
        assert!(
            todos[put..]
                .iter()
                .any(|p| p.starts_with("get /search/issues")),
            "{todos:?}"
        );
    }

    #[test]
    fn a_failed_merge_never_deletes_the_branch() {
        for (cabeza, mensaje) in [
            (
                "HTTP/1.1 405 Method Not Allowed",
                "Pull Request is not mergeable",
            ),
            (
                "HTTP/1.1 409 Conflict",
                "Head branch was modified. Review and try the merge again.",
            ),
        ] {
            let cuerpo: &'static str =
                Box::leak(json!({ "message": mensaje }).to_string().into_boxed_str());
            let (base, pedidos) = servidor_rutas(fusionable_en((cabeza, cuerpo)));
            let (mut d, rx) = con_el_318(&base);
            let t = token();
            pedidos.try_iter().count();
            d.clic("ahora:318:aaa318:main", cred(&t));
            aplicar_todo(&mut d, &rx);
            let hechos = pedidos_de(&pedidos);
            assert!(
                hechos.contains(&"put /repos/o/r/pulls/318/merge".into()),
                "{hechos:?}"
            );
            assert!(
                !hechos.iter().any(|p| p.starts_with("delete")),
                "{hechos:?}"
            );
            // El menú dice por qué, en una línea, y «Fusionar ahora» sigue al final.
            let menu = fusionar_de(&mut d).menu;
            let n = menu.len();
            assert_eq!(menu[n - 2].text, mensaje);
            assert_eq!(menu[n - 1].text, "Fusionar ahora en main");
            // Y también en el renglón del aviso, por si la app cerró el menú.
            assert!(aviso_de(&mut d).contains(&("Fusionar".into(), mensaje.into())));
        }
        // `fusionar` a secas: con `merged: false` tampoco se borra nada.
        let (base, pedidos) = servidor(vec![(
            "HTTP/1.1 200 OK",
            r#"{"merged":false,"message":"no"}"#.into(),
        )]);
        let api = Api::new(base, Some(token()));
        fusionar(
            &api,
            "o/r",
            318,
            Metodo::Squash,
            "aaa",
            Some("feat/x"),
            "es",
        );
        thread_sleep_corto();
        assert_eq!(pedidos.try_iter().count(), 1);
    }

    /// Los renglones de aviso del detalle: `(botón, lo que pasó)`.
    fn aviso_de(d: &mut Datos) -> Vec<(String, String)> {
        let s = capa_de(d);
        s.detail
            .foot
            .into_iter()
            .filter_map(|b| match b {
                Block::Row {
                    left,
                    right,
                    tone: tsuba_plugin::Tone::Rust,
                    ..
                } => Some((left, right)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn merging_binds_the_head_it_showed() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let movida = Arc::new(AtomicBool::new(false));
        let cabeza = movida.clone();
        let base = fusionable_en((
            "HTTP/1.1 409 Conflict",
            r#"{"message":"Head branch was modified. Review and try the merge again."}"#,
        ));
        let (base, pedidos) = servidor_rutas(move |ruta| {
            if ruta == "/repos/o/r/pulls/318" && cabeza.load(Ordering::SeqCst) {
                let pull = crate::datos::tests::fixture("pull-318").replace("aaa318", "ccc318");
                ("HTTP/1.1 200 OK".into(), pull)
            } else {
                base(ruta)
            }
        });
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        let vista = fusionar_de(&mut d).menu.last().unwrap().button.clone();
        assert_eq!(vista, "ahora:318:aaa318:main");
        // Alguien empuja a la rama con el menú abierto; el sondeo trae la cabeza nueva.
        movida.store(true, Ordering::SeqCst);
        d.pedir(cred(&t), true);
        aplicar_todo(&mut d, &rx);
        assert_eq!(
            fusionar_de(&mut d).menu.last().unwrap().button,
            "ahora:318:ccc318:main"
        );
        pedidos.try_iter().count();
        // La confirmación es la del menú que se vio: va con esa cabeza, GitHub contesta 409 y nada se fusiona ni se
        // borra.
        d.clic(&vista, cred(&t));
        aplicar_todo(&mut d, &rx);
        let todos: Vec<String> = pedidos.try_iter().collect();
        let put = todos
            .iter()
            .position(|p| p.starts_with("put /repos/o/r/pulls/318/merge "))
            .expect("la fusión");
        assert!(todos[put].contains(r#""sha":"aaa318""#), "{}", todos[put]);
        assert!(!todos.iter().any(|p| p.starts_with("delete")), "{todos:?}");
        // Tras el 409, el detalle se vuelve a pedir.
        assert!(
            todos[put..]
                .iter()
                .any(|p| p.starts_with("get /repos/o/r/pulls/318 ")),
            "{todos:?}"
        );
        assert!(aviso_de(&mut d).contains(&(
            "Fusionar".into(),
            "Head branch was modified. Review and try the merge again.".into()
        )));
    }

    #[test]
    fn merging_binds_the_base_it_showed() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let movida = Arc::new(AtomicBool::new(false));
        let otra = movida.clone();
        let base = fusionable_en(("HTTP/1.1 200 OK", r#"{"merged":true}"#));
        let (base, pedidos) = servidor_rutas(move |ruta| {
            if ruta == "/repos/o/r/pulls/318" && otra.load(Ordering::SeqCst) {
                let mut pull: Value =
                    serde_json::from_str(crate::datos::tests::fixture("pull-318")).unwrap();
                pull["base"]["ref"] = "develop".into();
                ("HTTP/1.1 200 OK".into(), pull.to_string())
            } else {
                base(ruta)
            }
        });
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        let vista = fusionar_de(&mut d).menu.last().unwrap().button.clone();
        assert_eq!(vista, "ahora:318:aaa318:main");
        // Alguien cambia la base del PR con el menú abierto; el sondeo la trae.
        movida.store(true, Ordering::SeqCst);
        d.pedir(cred(&t), true);
        aplicar_todo(&mut d, &rx);
        assert_eq!(
            fusionar_de(&mut d).menu.last().unwrap().button,
            "ahora:318:aaa318:develop"
        );
        pedidos.try_iter().count();
        // La confirmación del menú viejo no manda nada, y el renglón del aviso dice por qué.
        assert!(d.clic(&vista, cred(&t)).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(pedidos_de(&pedidos), Vec::<String>::new());
        assert!(aviso_de(&mut d).contains(&(
            "Fusionar".into(),
            "El menú decía main y ahora es develop".into()
        )));
        // Sin la base en el id, tampoco.
        assert!(d.clic("ahora:318:aaa318", cred(&t)).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(pedidos_de(&pedidos), Vec::<String>::new());
    }

    #[test]
    fn merge_off_sends_nothing() {
        // La CI del 318 falla (el `lint` del fixture): «Fusionar» está apagado.
        let (base, pedidos) = servidor_rutas(|ruta| {
            if ruta == "/repos/o/r/pulls/318/merge" {
                ("HTTP/1.1 200 OK".into(), r#"{"merged":true}"#.into())
            } else {
                github(ruta)
            }
        });
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        assert_eq!(fusionar_de(&mut d).off.as_deref(), Some("La CI falla"));
        pedidos.try_iter().count();
        // «Fusionar ahora» de un menú que se abrió antes de que fallara: nada va a GitHub, y el porqué se ve.
        assert!(d.clic("ahora:318:aaa318:main", cred(&t)).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(pedidos_de(&pedidos), Vec::<String>::new());
        assert!(aviso_de(&mut d).contains(&("Fusionar".into(), "La CI falla".into())));
        // Sin cabeza en el id, tampoco.
        assert!(d.clic("ahora:318", cred(&t)).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(pedidos_de(&pedidos), Vec::<String>::new());
    }

    #[test]
    fn a_fork_branch_is_never_deleted() {
        let base = fusionable_en(("HTTP/1.1 200 OK", r#"{"merged":true}"#));
        let (base, pedidos) = servidor_rutas(move |ruta| {
            if ruta == "/repos/o/r/pulls/318" {
                let mut pull: Value =
                    serde_json::from_str(crate::datos::tests::fixture("pull-318")).unwrap();
                pull["head"]["repo"]["full_name"] = "fork/r".into();
                ("HTTP/1.1 200 OK".into(), pull.to_string())
            } else {
                base(ruta)
            }
        });
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        // La casilla queda marcada por omisión; con una rama de fork, ni se ofrece ni se borra.
        assert!(
            !fusionar_de(&mut d)
                .menu
                .iter()
                .any(|m| m.button == "borrar:318")
        );
        pedidos.try_iter().count();
        d.clic("ahora:318:aaa318:main", cred(&t));
        aplicar_todo(&mut d, &rx);
        let hechos = pedidos_de(&pedidos);
        assert!(
            hechos.contains(&"put /repos/o/r/pulls/318/merge".into()),
            "{hechos:?}"
        );
        assert!(
            !hechos.iter().any(|p| p.starts_with("delete")),
            "{hechos:?}"
        );
        // `fusionar` a secas: sin cabeza no fusiona, y con la rama vacía no borra.
        let (base, pedidos) = servidor(vec![("HTTP/1.1 200 OK", r#"{"merged":true}"#.into())]);
        let api = Api::new(base, Some(token()));
        assert!(matches!(
            fusionar(&api, "o/r", 318, Metodo::Squash, "", Some("feat/x"), "es"),
            Resp::Rejected { status: 0, .. }
        ));
        fusionar(&api, "o/r", 318, Metodo::Squash, "aaa", Some(""), "es");
        thread_sleep_corto();
        assert_eq!(pedidos_de(&pedidos), ["put /repos/o/r/pulls/318/merge"]);
    }

    fn thread_sleep_corto() {
        std::thread::sleep(Duration::from_millis(200));
    }

    #[test]
    fn approving_sends_the_review_and_refreshes() {
        let (base, pedidos) = servidor_rutas(|ruta| {
            if ruta == "/repos/o/r/pulls/318/reviews" {
                ("HTTP/1.1 200 OK".into(), r#"{"state":"APPROVED"}"#.into())
            } else {
                github(ruta)
            }
        });
        let (mut d, rx) = con_el_318(&base);
        let t = token();
        pedidos.try_iter().count();
        assert!(d.clic("aprobar:318:aaa318", cred(&t)).is_empty());
        aplicar_todo(&mut d, &rx);
        let todos: Vec<String> = pedidos.try_iter().collect();
        assert!(
            todos[0].starts_with("post /repos/o/r/pulls/318/reviews ")
                && todos[0].ends_with(r#"{"commit_id":"aaa318","event":"APPROVE"}"#),
            "{todos:?}"
        );
        // El detalle se vuelve a pedir en cuanto GitHub contesta.
        assert!(
            todos[1..]
                .iter()
                .any(|p| p.starts_with("get /repos/o/r/pulls/318 ")),
            "{todos:?}"
        );
    }

    #[test]
    fn issue_branch_names() {
        assert_eq!(
            rama_del_issue(304, "Reembolsos parciales"),
            "issue/304-reembolsos-parciales"
        );
        assert_eq!(
            rama_del_issue(287, "La impresora no corta el ticket de 80 mm"),
            "issue/287-la-impresora-no-corta-el-ticket-de-80-mm"
        );
        // Acentos fuera, y lo que no es letra ni número separa.
        assert_eq!(
            rama_del_issue(5, "  Límite de recibos: ¿por cuenta?  "),
            "issue/5-limite-de-recibos-por-cuenta"
        );
        assert_eq!(
            rama_del_issue(6, "Añadir pingüino"),
            "issue/6-anadir-pinguino"
        );
        // A lo más 40, sin guion al final.
        let larga = rama_del_issue(
            9,
            "Reintentar correos rebotados cuando el proveedor tarda mucho",
        );
        let slug = larga.strip_prefix("issue/9-").unwrap();
        assert!(slug.len() <= 40, "{slug}");
        assert_eq!(slug, "reintentar-correos-rebotados-cuando-el");
        assert_eq!(rama_del_issue(7, "🚀"), "issue/7");
    }

    /// Una carpeta temporal nueva, como la da git (en la Mac, con `/private`). Nada en `~/Sites`.
    fn temporal(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tsuba-github-acciones-{nombre}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap()
    }

    /// `git` para las pruebas: sin el repo que exporte el shell ni la configuración de la persona.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    /// Un repo con un commit en `main` y su `origin/main`, como si ya se hubiera traído.
    fn checkout(dir: &Path) {
        git(dir, &["init", "-q", "-b", "main"]);
        fs::write(dir.join("README"), "hola\n").unwrap();
        git(dir, &["add", "README"]);
        git(dir, &["commit", "-q", "-m", "inicio"]);
        git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }

    #[test]
    fn start_here_needs_a_clean_tree() {
        let dir = temporal("aqui");
        let root = dir.join("r");
        fs::create_dir(&root).unwrap();
        checkout(&root);
        assert_eq!(arbol_limpio(&root, "es"), Ok(true));
        fs::write(root.join("README"), "cambio\n").unwrap();
        assert_eq!(arbol_limpio(&root, "es"), Ok(false));
        let rama = rama_del_issue(304, "Reembolsos parciales");
        assert_eq!(
            empezar_aqui(&root, &rama, "main", "es"),
            Err("Hay cambios sin guardar".into())
        );
        assert_eq!(git(&root, &["branch", "--show-current"]), "main");
        // Con el árbol limpio, el plugin mismo cambia de rama, desde `origin/main` y sin seguirla.
        git(&root, &["checkout", "--", "README"]);
        assert_eq!(empezar_aqui(&root, &rama, "main", "es"), Ok(()));
        assert_eq!(git(&root, &["branch", "--show-current"]), rama);
        assert_eq!(
            git(&root, &["rev-parse", "HEAD"]),
            git(&root, &["rev-parse", "origin/main"])
        );
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["rev-parse", "--abbrev-ref", "@{upstream}"])
                .stderr(Stdio::null())
                .output()
                .unwrap()
                .stdout
                .is_empty()
        );
        // Otra vez, ya con la rama: solo cambia a ella.
        git(&root, &["switch", "-q", "main"]);
        assert_eq!(empezar_aqui(&root, &rama, "main", "es"), Ok(()));
        assert_eq!(git(&root, &["branch", "--show-current"]), rama);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn worktree_path_sits_next_to_the_checkout() {
        assert_eq!(
            ruta_worktree(Path::new("/Users/ana/Sites/kiosko-api"), "kiosko-api", 304),
            PathBuf::from("/Users/ana/Sites/kiosko-api-304")
        );
        let dir = temporal("worktree");
        let root = dir.join("r");
        fs::create_dir(&root).unwrap();
        checkout(&root);
        let ruta = ruta_worktree(&root, "r", 304);
        assert_eq!(ruta, dir.join("r-304"));
        let rama = rama_del_issue(304, "Reembolsos parciales");
        assert_eq!(
            empezar_en_worktree(&root, &rama, "main", &ruta, "es"),
            Ok(())
        );
        assert_eq!(git(&ruta, &["branch", "--show-current"]), rama);
        assert_eq!(
            git(&ruta, &["rev-parse", "HEAD"]),
            git(&root, &["rev-parse", "origin/main"])
        );
        // El checkout no cambió de rama.
        assert_eq!(git(&root, &["branch", "--show-current"]), "main");
        // Empezar otra vez el mismo issue: ya existe, solo se abre.
        assert_eq!(
            empezar_en_worktree(&root, &rama, "main", &ruta, "es"),
            Ok(())
        );
        // Una base que no existe: lo dice git, en una línea.
        let otra = ruta_worktree(&root, "r", 305);
        let error =
            empezar_en_worktree(&root, "issue/305-x", "no-existe", &otra, "es").unwrap_err();
        assert!(!error.is_empty() && !error.contains('\n'), "{error}");
        assert!(!otra.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn starting_fetches_the_base_first() {
        let dir = temporal("traer-base");
        let origin = dir.join("origin");
        fs::create_dir(&origin).unwrap();
        checkout(&origin);
        let root = dir.join("r");
        git(&dir, &["clone", "-q", origin.to_str().unwrap(), "r"]);
        // `main` avanzó en origin después del clon.
        fs::write(origin.join("nuevo"), "x\n").unwrap();
        git(&origin, &["add", "nuevo"]);
        git(&origin, &["commit", "-q", "-m", "nuevo"]);
        let nueva = git(&origin, &["rev-parse", "HEAD"]);
        assert_ne!(git(&root, &["rev-parse", "origin/main"]), nueva);
        // «Empezar en worktree» parte de lo último de origin.
        let ruta = ruta_worktree(&root, "r", 304);
        assert_eq!(
            empezar_en_worktree(&root, "issue/304-x", "main", &ruta, "es"),
            Ok(())
        );
        assert_eq!(git(&ruta, &["rev-parse", "HEAD"]), nueva);
        // «Empezar aquí» también, tras otro avance.
        fs::write(origin.join("otro"), "x\n").unwrap();
        git(&origin, &["add", "otro"]);
        git(&origin, &["commit", "-q", "-m", "otro"]);
        let otra = git(&origin, &["rev-parse", "HEAD"]);
        assert_eq!(empezar_aqui(&root, "issue/305-y", "main", "es"), Ok(()));
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), otra);
        // Sin red (origin ya no está), siguen con lo local y no fallan.
        fs::remove_dir_all(&origin).unwrap();
        git(&root, &["switch", "-q", "main"]);
        assert_eq!(empezar_aqui(&root, "issue/306-z", "main", "es"), Ok(()));
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), otra);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn revisar_fetches_the_pr_head() {
        let dir = temporal("revisar");
        // «origin»: otro repo con la cabeza del PR 7 en `refs/pull/7/head`, como en GitHub.
        let origin = dir.join("origin");
        fs::create_dir(&origin).unwrap();
        checkout(&origin);
        git(&origin, &["switch", "-q", "-c", "feat/x"]);
        fs::write(origin.join("x"), "x\n").unwrap();
        git(&origin, &["add", "x"]);
        git(&origin, &["commit", "-q", "-m", "el PR"]);
        let cabeza = git(&origin, &["rev-parse", "HEAD"]);
        git(&origin, &["update-ref", "refs/pull/7/head", &cabeza]);
        git(&origin, &["switch", "-q", "main"]);
        git(&origin, &["branch", "-q", "-D", "feat/x"]);
        let root = dir.join("r");
        git(&dir, &["clone", "-q", origin.to_str().unwrap(), "r"]);
        let ruta = ruta_worktree(&root, "r", 7);
        assert_eq!(revisar_en_worktree(&root, 7, &ruta, "es"), Ok(()));
        assert_eq!(git(&ruta, &["rev-parse", "HEAD"]), cabeza);
        assert_eq!(git(&ruta, &["branch", "--show-current"]), "pr/7");
        // Un PR que origin no tiene: no se crea nada.
        let otra = ruta_worktree(&root, "r", 8);
        assert!(revisar_en_worktree(&root, 8, &otra, "es").is_err());
        assert!(!otra.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_worktree_opens_a_tab_there() {
        let dir = temporal("pestana");
        let root = dir.join("r");
        fs::create_dir(&root).unwrap();
        checkout(&root);
        let issues = r#"[{"number":304,"title":"Reembolsos parciales","created_at":"2026-12-08T09:00:00Z","labels":[],"body":""}]"#;
        let (base, _pedidos) = servidor_rutas(move |ruta| {
            if ruta == "/repos/o/r" {
                (
                    "HTTP/1.1 200 OK".into(),
                    r#"{"default_branch":"main"}"#.into(),
                )
            } else {
                ("HTTP/1.1 200 OK".into(), issues.into())
            }
        });
        let (mut d, rx) = datos(&base);
        d.poner_repo(Some(crate::repo::Repo {
            root: root.clone(),
            owner: "o".into(),
            name: "r".into(),
        }));
        let t = token();
        d.abrir(Pestana::Issues);
        d.pedir(cred(&t), false);
        aplicar_todo(&mut d, &rx);
        assert!(d.clic("worktree:304", cred(&t)).is_empty());
        let pide = aplicar_todo(&mut d, &rx);
        assert_eq!(pide, [crate::datos::Pide::Pestana(dir.join("r-304"))]);
        // Lo que sale mal lo dice el detalle, en una línea con el botón.
        fs::write(root.join("README"), "cambio\n").unwrap();
        d.pedir(cred(&t), true);
        aplicar_todo(&mut d, &rx);
        let s = split(d.hoja(Some("ana"), Instant::now(), SystemTime::now()));
        let aqui = s
            .detail
            .buttons
            .iter()
            .find(|b| b.button == "aqui:304")
            .unwrap();
        assert_eq!(aqui.off.as_deref(), Some("Hay cambios sin guardar"));
        assert!(s.detail.foot.contains(&Block::Data {
            label: "Esta terminal".into(),
            value: "hay cambios sin guardar".into()
        }));
        let _ = fs::remove_dir_all(&dir);
    }
}
