//! La capa partida de GitHub: la frase de la conexión, la lista y el detalle, con la copia del boceto.

use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tsuba_plugin::{
    Art, Block, Button, Chip, Conn, Half, Item, Load, MAX_MD, Sheet, Split, Tab, Tone, Top,
};

use super::github::{Ci, Filtro, Guardado, Issue, Pestana, Pr, Review};
use crate::acciones::{menu_fusionar, por_que_no, rama_del_issue, ruta_worktree};
use crate::api::Cuota;
use crate::idioma::t;
use crate::repo::Repo;

/// El botón «Reintentar» de una mitad que no cargó.
pub(super) const REINTENTAR: &str = "reintentar";

/// «Pedir aprobación», el mismo botón que el de la sección de ajustes (lo atiende la sesión, R-12).
pub const APROBACION: &str = crate::sesion::APROBACION;

/// El alto de la capa (spec 5.1: 1 200 × 640).
pub(super) const MAX_H: f32 = 640.0;

/// Los archivos del detalle de un PR antes de «N archivos más».
pub(super) const ARCHIVOS: usize = 2;

/// Un dato de «Al empezar» que todavía no se sabe, como en el esqueleto del boceto.
pub(super) const PENDIENTE: &str = "———";

/// Cómo está la conexión de la capa: la frase de arriba a la derecha.
#[derive(Clone, Debug, PartialEq)]
pub enum Estado {
    /// Lo que se ve se confirmó en ese momento, en hora del reloj: va a la app en `Conn::since` (R-19).
    EnVivo(SystemTime),
    /// Sin red: lo que se ve es de ese momento.
    SinRed(Instant),
    /// Sin cuota hasta esa hora: la de lo demás o, en un filtro que busca, la de búsquedas.
    Limite(SystemTime, Cuota),
    SinVincular,
    /// La org dueña del repo no aprobó la app.
    Restringida(String),
    /// Nada guardado de la pestaña: se está pidiendo.
    Pidiendo(Pestana),
    /// Nada guardado y GitHub no contestó.
    NoContesto,
    /// GitHub rechazó la lista con un 4xx: lo que se dice.
    Rechazo(String),
}

/// Lo que la capa necesita saber además de lo guardado.
pub struct Carga<'a> {
    pub estado: Estado,
    pub ahora: Instant,
    /// La hora del reloj, para la antigüedad de cada PR e issue.
    pub reloj: SystemTime,
    /// El login de la sesión: donde aparece, dice «tú» (R-21).
    pub login: Option<&'a str>,
}

/// La frase y el punto de `estado` (boceto, «Cómo dice que está conectado»), en `lang`.
pub fn conn(estado: &Estado, ahora: Instant, lang: &str) -> Conn {
    let desde = |i: &Instant| hace(ahora.saturating_duration_since(*i), lang);
    let (text, tone, hollow) = match estado {
        Estado::EnVivo(_) => (t(lang, "en-vivo").into(), Tone::Green, false),
        Estado::SinRed(i) => (
            t(lang, "sin-red-desde").replace("{t}", &desde(i)),
            Tone::Dim,
            false,
        ),
        Estado::Limite(hasta, _) => (
            t(lang, "limite-vuelve").replace("{hora}", &hora_local(*hasta)),
            Tone::Amber,
            false,
        ),
        Estado::SinVincular => (t(lang, "sin-vincular").into(), Tone::Dim, true),
        Estado::Restringida(org) => (
            t(lang, "org-no-aprueba").replace("{org}", org),
            Tone::Amber,
            true,
        ),
        Estado::Pidiendo(Pestana::Prs) => (t(lang, "pidiendo-prs").into(), Tone::Dim, true),
        Estado::Pidiendo(Pestana::Issues) => (t(lang, "pidiendo-issues").into(), Tone::Dim, true),
        Estado::NoContesto => (t(lang, "no-contesto").into(), Tone::Rust, false),
        Estado::Rechazo(_) => (t(lang, "sin-acceso").into(), Tone::Rust, false),
    };
    let since = match estado {
        Estado::EnVivo(t) => t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs()),
        _ => None,
    };
    Conn {
        text,
        tone,
        hollow,
        since,
    }
}

/// «hace 4 s», «hace 12 min», «hace 2 h» («4s ago»…), en `lang`.
pub(super) fn hace(d: Duration, lang: &str) -> String {
    let (clave, n) = match d.as_secs() {
        s if s < 60 => ("hace-s", s),
        s if s < 3600 => ("hace-min", s / 60),
        s => ("hace-h", s / 3600),
    };
    t(lang, clave).replace("{n}", &n.to_string())
}

/// La capa partida del `repo`, en `lang`.
pub fn capa(
    repo: &Repo,
    guardado: &Guardado,
    pestana: Pestana,
    filtro: Filtro,
    elegido: Option<u32>,
    carga: &Carga<'_>,
    lang: &str,
) -> Sheet {
    let filters: Vec<Chip> = Filtro::de(pestana)
        .iter()
        .map(|f| Chip {
            text: f.texto(lang).into(),
            pressed: *f == filtro,
            button: f.boton().into(),
        })
        .collect();
    let total = |l: Option<u32>| l.unwrap_or(0);
    let tabs = vec![
        Tab {
            id: "prs".into(),
            icon: "git-pull-request".into(),
            text: t(lang, "prs").into(),
            count: total(guardado.prs.as_ref().map(|l| l.2)),
            active: pestana == Pestana::Prs,
            button: "tab:prs".into(),
        },
        Tab {
            id: "issues".into(),
            icon: "record".into(),
            text: t(lang, "issues").into(),
            count: total(guardado.issues.as_ref().map(|l| l.2)),
            active: pestana == Pestana::Issues,
            button: "tab:issues".into(),
        },
    ];
    let lista = |items: Vec<Item>| Half {
        filters: filters.clone(),
        items,
        ..mitad(Load::Ready)
    };
    // Sin nada guardado: el esqueleto o el error, con lo que no depende de GitHub.
    let sin_datos = |buttons: Vec<Button>, foot: Vec<Block>| {
        let state = if carga.estado == Estado::NoContesto {
            Load::Failed {
                retry: REINTENTAR.into(),
            }
        } else {
            Load::Loading
        };
        (
            Half {
                filters: filters.clone(),
                ..mitad(state.clone())
            },
            Half {
                foot,
                buttons,
                ..mitad(state)
            },
        )
    };
    let aviso = |text: String, buttons: Vec<Button>| Half {
        blocks: vec![Block::Say { text }],
        buttons,
        ..mitad(Load::Ready)
    };
    let off = apagado(&carga.estado, lang);
    let (list, detail) = match (&carga.estado, pestana) {
        (Estado::SinVincular, _) => (
            lista(Vec::new()),
            aviso(t(lang, "vincular-en-ajustes").into(), Vec::new()),
        ),
        (Estado::Restringida(org), _) => (
            lista(Vec::new()),
            aviso(
                t(lang, "org-no-aprueba-tsuba").replace("{org}", org),
                vec![
                    boton(
                        t(lang, "pedir-aprobacion"),
                        "arrow-square-out",
                        APROBACION.into(),
                        true,
                        None,
                    ),
                    // La org pudo aprobar la app entretanto: se vuelve a preguntar.
                    boton(t(lang, "reintentar"), "", REINTENTAR.into(), false, None),
                ],
            ),
        ),
        (Estado::Rechazo(que), _) => (
            lista(Vec::new()),
            aviso(
                que.clone(),
                vec![boton(
                    t(lang, "reintentar"),
                    "",
                    REINTENTAR.into(),
                    true,
                    None,
                )],
            ),
        ),
        (_, Pestana::Prs) => match &guardado.prs {
            None => sin_datos(botones_pr(None, off, lang), Vec::new()),
            Some((_, prs, _)) => {
                let sel = elegido_de(prs.iter().map(|p| p.number), elegido);
                let items = prs
                    .iter()
                    .map(|p| {
                        let elegido = sel == Some(p.number);
                        item_pr(p, elegido, aprobado(p, elegido, guardado), carga, lang)
                    })
                    .collect();
                let detail = prs.iter().find(|p| sel == Some(p.number)).map_or_else(
                    || mitad(Load::Ready),
                    |p| detalle_pr(p, guardado, repo, off, carga.login, lang),
                );
                (lista(items), detail)
            }
        },
        (_, Pestana::Issues) => match &guardado.issues {
            None => sin_datos(
                botones_issue(None, lang),
                al_empezar([None, None, None, None], lang),
            ),
            Some((_, issues, _)) => {
                let sel = elegido_de(issues.iter().map(|i| i.number), elegido);
                let items = issues
                    .iter()
                    .map(|i| item_issue(i, sel == Some(i.number), carga.reloj, lang))
                    .collect();
                let detail = issues.iter().find(|i| sel == Some(i.number)).map_or_else(
                    || mitad(Load::Ready),
                    |i| detalle_issue(i, guardado, repo, lang),
                );
                (lista(items), detail)
            }
        },
    };
    Sheet {
        label: "GITHUB".into(),
        title: format!("{}/{}", repo.owner, repo.name),
        max_h: MAX_H,
        split: Some(Box::new(Split {
            // El kanji del proyecto es de la app (su `Tramada`); el plugin no lo sabe.
            face: None,
            owner: repo.owner.clone(),
            name: repo.name.clone(),
            conn: conn(&carga.estado, carga.ahora, lang),
            tabs,
            list,
            detail,
            art: Art {
                kanji: None,
                ring: true,
                image: Some("casco".into()),
            },
        })),
        ..Sheet::default()
    }
}

/// La capa de un panel que no está en GitHub (G6).
pub(super) fn no_esta(lang: &str) -> Sheet {
    Sheet {
        label: "GITHUB".into(),
        title: t(lang, "no-esta").into(),
        max_h: 120.0,
        ..Sheet::default()
    }
}

pub(super) fn mitad(state: Load) -> Half {
    Half {
        state,
        filters: Vec::new(),
        items: Vec::new(),
        top: None,
        blocks: Vec::new(),
        foot: Vec::new(),
        buttons: Vec::new(),
    }
}

/// El elegido si sigue en la lista; si no, el primero.
pub(super) fn elegido_de(
    mut numeros: impl Iterator<Item = u32> + Clone,
    elegido: Option<u32>,
) -> Option<u32> {
    elegido
        .filter(|n| numeros.clone().any(|m| m == *n))
        .or_else(|| numeros.next())
}

/// Por qué «Aprobar» y «Fusionar» no pueden escribir ahora, en `lang`. Sin cuota de búsquedas sí pueden: escribir
/// gasta la de lo demás.
pub(super) fn apagado(estado: &Estado, lang: &str) -> Option<String> {
    match estado {
        Estado::SinRed(_) | Estado::NoContesto => Some(t(lang, "sin-red").into()),
        Estado::Limite(_, Cuota::Core) => Some(t(lang, "limite").into()),
        Estado::Rechazo(_) => Some(t(lang, "sin-acceso").into()),
        _ => None,
    }
}

pub(super) fn boton(
    text: &str,
    icon: &str,
    button: String,
    primary: bool,
    off: Option<String>,
) -> Button {
    Button {
        text: text.into(),
        icon: icon.into(),
        button,
        primary,
        off,
        menu: Vec::new(),
    }
}

/// El botón `base` del elegido: `aprobar:318`. Sin número, en el esqueleto, solo `base`.
pub(super) fn id(base: &str, n: Option<u32>) -> String {
    n.map_or_else(|| base.into(), |n| format!("{base}:{n}"))
}

/// Los botones de un PR (R-7), en `lang`. El menú de «Fusionar» lo pone `detalle_pr`.
pub(super) fn botones_pr(n: Option<u32>, off: Option<String>, lang: &str) -> Vec<Button> {
    vec![
        boton(
            t(lang, "revisar-worktree"),
            "git-branch",
            id("revisar", n),
            false,
            None,
        ),
        boton(
            t(lang, "aprobar"),
            "check",
            id("aprobar", n),
            false,
            off.clone(),
        ),
        boton(
            t(lang, "fusionar"),
            "git-merge",
            id("fusionar", n),
            true,
            off,
        ),
    ]
}

/// Los botones de un issue (R-7), en `lang`.
pub(super) fn botones_issue(n: Option<u32>, lang: &str) -> Vec<Button> {
    vec![
        boton("GitHub", "arrow-square-out", id("github", n), false, None),
        boton(
            t(lang, "empezar-aqui"),
            "terminal-window",
            id("aqui", n),
            false,
            None,
        ),
        boton(
            t(lang, "empezar-worktree"),
            "git-branch",
            id("worktree", n),
            true,
            None,
        ),
    ]
}

/// «+182 −12», «+120», «−4».
pub(super) fn cambios(mas: u32, menos: u32) -> String {
    let mut partes = Vec::new();
    if mas > 0 {
        partes.push(format!("+{mas}"));
    }
    if menos > 0 {
        partes.push(format!("−{menos}"));
    }
    partes.join(" ")
}

/// `quien`, o «tú» si es el de la sesión (R-21), en `lang`.
pub(super) fn tu(quien: &str, login: Option<&str>, lang: &str) -> String {
    if login == Some(quien) {
        t(lang, "tu").into()
    } else {
        quien.into()
    }
}

/// Si el renglón de `p` dice «aprobado» (R-25): en el elegido, lo que dicen sus revisiones; en los demás, la búsqueda
/// de aprobados y, mientras no se lee, lo que se sabía de sus revisiones.
fn aprobado(p: &Pr, elegido: bool, g: &Guardado) -> bool {
    let por_revisiones = p.review == Review::Aprobado;
    match &g.aprobados {
        Some(aprobados) if !elegido => aprobados.contains(&p.number),
        _ => por_revisiones,
    }
}

pub(super) fn item_pr(
    p: &Pr,
    selected: bool,
    aprobado: bool,
    carga: &Carga<'_>,
    lang: &str,
) -> Item {
    let mut meta = format!(
        "{} · {}",
        tu(&p.author, carga.login, lang),
        edad(p.creado, carga.reloj, lang)
    );
    if p.detalle.is_some() {
        meta.push_str(&format!(" · +{} −{}", p.added, p.removed));
    }
    let badge = match (&p.ci, aprobado) {
        (Ci::Falla(_), _) => Some(("ci-falla", Tone::Rust)),
        (Ci::Corriendo, _) => Some(("corriendo", Tone::Dim)),
        (_, true) => Some(("aprobado", Tone::Green)),
        (Ci::Pasa, _) => Some(("ci-pasa", Tone::Dim)),
        (Ci::Nada, _) => None,
    };
    Item {
        number: format!("#{}", p.number),
        title: p.title.clone(),
        meta,
        badge: badge.map(|(clave, tone)| (t(lang, clave).into(), tone)),
        selected,
        button: format!("pr:{}", p.number),
    }
}

/// El detalle de un PR. «Fusionar» se apaga y dice por qué (spec 5.1); si no, lleva su menú: la fusión es en dos
/// pasos y solo sale con «Fusionar ahora en <base>». En `lang`.
pub(super) fn detalle_pr(
    p: &Pr,
    g: &Guardado,
    repo: &Repo,
    off: Option<String>,
    login: Option<&str>,
    lang: &str,
) -> Half {
    let mut meta = vec!["PR".into(), tu(&p.author, login, lang)];
    if !p.head.is_empty() {
        meta.push(format!("{} → {}", p.head, p.base));
    }
    let fila = |left: &str, right: &str, tone: Tone, mono| Block::Row {
        left: left.into(),
        right: right.into(),
        tone,
        mono,
    };
    let seccion = |title: String| Block::Section { title };
    let mut blocks = Vec::new();
    if let Some(d) = &p.detalle {
        if !d.checks.is_empty() {
            blocks.push(seccion("CI".into()));
            for (nombre, ci) in &d.checks {
                let (clave, tone) = match ci {
                    Ci::Pasa => ("pasa", Tone::Green),
                    Ci::Falla(_) => ("falla", Tone::Rust),
                    Ci::Corriendo | Ci::Nada => ("corriendo", Tone::Dim),
                };
                blocks.push(fila(nombre, t(lang, clave), tone, false));
            }
        }
        let mut revisiones: Vec<Block> = d
            .revisiones
            .iter()
            .filter_map(|(quien, state)| {
                let (clave, tone) = match state.as_str() {
                    "APPROVED" => ("aprobo", Tone::Green),
                    "CHANGES_REQUESTED" => ("pidio-cambios", Tone::Rust),
                    "COMMENTED" => ("comento", Tone::Dim),
                    _ => return None,
                };
                Some(fila(&tu(quien, login, lang), t(lang, clave), tone, false))
            })
            .collect();
        revisiones.extend(d.pedidas.iter().map(|quien| {
            let pendiente = t(lang, "pendiente");
            fila(&tu(quien, login, lang), pendiente, Tone::Amber, false)
        }));
        if !revisiones.is_empty() {
            blocks.push(seccion(t(lang, "revisiones").into()));
            blocks.extend(revisiones);
        }
        if !d.archivos.is_empty() {
            let titulo = format!("{} · +{} −{}", t(lang, "cambios"), p.added, p.removed);
            blocks.push(seccion(titulo));
            for (archivo, mas, menos) in d.archivos.iter().take(ARCHIVOS) {
                blocks.push(fila(archivo, &cambios(*mas, *menos), Tone::Dim, true));
            }
            let resto = &d.archivos[ARCHIVOS.min(d.archivos.len())..];
            if !resto.is_empty() {
                let mas = resto.iter().map(|a| a.1).sum();
                let menos = resto.iter().map(|a| a.2).sum();
                let cuantos = match resto.len() {
                    1 => t(lang, "archivo-mas").to_owned(),
                    n => t(lang, "archivos-mas").replace("{n}", &n.to_string()),
                };
                blocks.push(fila(&cuantos, &cambios(mas, menos), Tone::Dim, true));
            }
        }
    }
    let cuerpo = cuerpo(&p.body, repo, &format!("pull/{}", p.number), lang);
    if !cuerpo.is_empty() {
        blocks.push(seccion(t(lang, "descripcion").into()));
        blocks.extend(cuerpo);
    }
    let mut buttons = botones_pr(Some(p.number), off.clone(), lang);
    // «Aprobar» aprueba la cabeza que se ve: va en su id, y sin ella espera al detalle.
    let sha = p.detalle.as_ref().map_or("", |d| d.sha.as_str());
    if sha.is_empty() {
        buttons[1].off = off.clone().or_else(|| Some(t(lang, "leyendo").into()));
    } else {
        buttons[1].button = format!("aprobar:{}:{sha}", p.number);
    }
    // GitHub no deja aprobar tu propio PR (contesta 422).
    if login == Some(p.author.as_str()) {
        buttons[1].off = Some(t(lang, "es-tuyo").into());
    }
    // El menú necesita lo que permite el repo y el detalle del PR (su base, sus commits, si la rama es propia, sus
    // revisiones).
    let info = g.info.as_ref().filter(|_| {
        p.detalle
            .as_ref()
            .is_some_and(|d| d.revisado && !d.sha.is_empty())
    });
    let fusionar = &mut buttons[2];
    fusionar.off = off
        .or_else(|| por_que_no(p, lang))
        .or_else(|| info.is_none().then(|| t(lang, "leyendo").into()));
    if let (None, Some(info)) = (&fusionar.off, info) {
        let eleccion = g.fusiones.get(&p.number).cloned().unwrap_or_default();
        fusionar.menu = menu_fusionar(info, p, &eleccion, lang);
    }
    Half {
        top: Some(Top {
            meta,
            chips: Vec::new(),
            number: format!("#{}", p.number),
            title: p.title.clone(),
        }),
        blocks,
        foot: aviso(g, p.number),
        buttons,
        ..mitad(Load::Ready)
    }
}

/// Lo que salió mal en la última acción de `n`, en una línea con el nombre de su botón. Va en el pie, junto a los
/// botones: después de un cuerpo largo no se vería.
fn aviso(g: &Guardado, n: u32) -> Vec<Block> {
    let aviso = g.avisos.get(&n).map(|(boton, que)| Block::Row {
        left: (*boton).into(),
        right: que.clone(),
        tone: Tone::Rust,
        mono: false,
    });
    aviso.into_iter().collect()
}

/// «Al empezar» (spec 5.1, R-21): la rama, desde qué base, el worktree y si se puede empezar en esta terminal. Lo que
/// no se sabe todavía va como «———», también en el esqueleto. En `lang`.
pub(super) fn al_empezar(valores: [Option<String>; 4], lang: &str) -> Vec<Block> {
    let mut blocks = vec![Block::Section {
        title: t(lang, "al-empezar").into(),
    }];
    let etiquetas = [
        t(lang, "rama"),
        t(lang, "desde"),
        "Worktree",
        t(lang, "esta-terminal"),
    ];
    for (label, value) in etiquetas.into_iter().zip(valores) {
        blocks.push(Block::Data {
            label: label.into(),
            value: value.unwrap_or_else(|| PENDIENTE.into()),
        });
    }
    blocks
}

/// La rama por omisión del repo, de `GET /repos/o/r`: la base de «Empezar».
pub(super) fn rama_base(g: &Guardado) -> Option<String> {
    g.info
        .as_ref()
        .map(|i| super::github::texto(i, "default_branch"))
        .filter(|b| !b.is_empty())
}

/// `ruta` con `~` en lugar de la carpeta de la persona, como en el boceto: «~/Sites/kiosko-api-304».
fn con_casa(ruta: &Path) -> String {
    let casa = std::env::var_os("HOME").map(PathBuf::from);
    match casa.as_deref().and_then(|c| ruta.strip_prefix(c).ok()) {
        Some(resto) if !resto.as_os_str().is_empty() => format!("~/{}", resto.display()),
        _ => ruta.display().to_string(),
    }
}

pub(super) fn item_issue(i: &Issue, selected: bool, reloj: SystemTime, lang: &str) -> Item {
    let mut meta = i.labels.clone();
    meta.push(edad(i.creado, reloj, lang));
    Item {
        number: format!("#{}", i.number),
        title: i.title.clone(),
        meta: meta.join(" · "),
        badge: i.pr.map(|n| (format!("PR #{n}"), Tone::Dim)),
        selected,
        button: format!("issue:{}", i.number),
    }
}

pub(super) fn detalle_issue(i: &Issue, g: &Guardado, repo: &Repo, lang: &str) -> Half {
    let base = rama_base(g);
    let terminal = g.limpio.map(|limpio| {
        let clave = if limpio {
            "arbol-limpio"
        } else {
            "hay-cambios"
        };
        t(lang, clave).to_owned()
    });
    // El aviso va primero: si el pie no cabe entero, es lo que se ve.
    let mut foot = aviso(g, i.number);
    foot.extend(al_empezar(
        [
            Some(rama_del_issue(i.number, &i.title)),
            base.clone(),
            Some(con_casa(&ruta_worktree(&repo.root, &repo.name, i.number))),
            terminal,
        ],
        lang,
    ));
    let mut buttons = botones_issue(Some(i.number), lang);
    if base.is_none() {
        buttons[1].off = Some(t(lang, "leyendo").into());
        buttons[2].off = Some(t(lang, "leyendo").into());
    } else if g.limpio == Some(false) {
        buttons[1].off = Some(t(lang, "sin-guardar").into());
    }
    Half {
        top: Some(Top {
            meta: vec!["Issue".into()],
            chips: i.labels.clone(),
            number: format!("#{}", i.number),
            title: i.title.clone(),
        }),
        blocks: cuerpo(&i.body, repo, &format!("issues/{}", i.number), lang),
        foot,
        buttons,
        ..mitad(Load::Ready)
    }
}

/// El cuerpo entero del issue o del PR de `repo` que está en `donde` (`issues/304`, `pull/318`), o nada si va vacío. Si
/// pasa de `MAX_MD`, detrás va el enlace a lo demás, en un bloque aparte: así no cae dentro de una cerca de código o de
/// un comentario que el corte haya dejado abiertos.
fn cuerpo(body: &str, repo: &Repo, donde: &str, lang: &str) -> Vec<Block> {
    if body.trim().is_empty() {
        return Vec::new();
    }
    let repo = format!("{}/{}", repo.owner, repo.name);
    let md = |text: String| Block::Md {
        text,
        repo: Some(repo.clone()),
    };
    let cabe = &body[..body.floor_char_boundary(MAX_MD)];
    let mut blocks = vec![md(cabe.into())];
    if cabe.len() < body.len() {
        let sigue = t(lang, "sigue-en-github");
        blocks.push(md(format!("[{sigue}](https://github.com/{repo}/{donde})")));
    }
    blocks
}

/// La antigüedad de algo creado en `creado`, a `ahora`, en `lang`: «hace 20 min», «ayer», «hace 1 sem».
pub(super) fn edad(creado: SystemTime, ahora: SystemTime, lang: &str) -> String {
    let s = ahora.duration_since(creado).unwrap_or_default().as_secs();
    let (h, d) = (s / 3600, s / 86_400);
    let (clave, n) = match d {
        0 if h == 0 => ("hace-min", s / 60),
        0 => ("hace-h", h),
        1 => ("ayer", 1),
        2..7 => ("hace-dias", d),
        7..30 => ("hace-sem", d / 7),
        30..60 => ("hace-mes", 1),
        _ => ("hace-meses", d / 30),
    };
    t(lang, clave).replace("{n}", &n.to_string())
}

/// La hora local de `t`, «10:40» (R-9): `localtime_r` aquí y el formato en `hh_mm`.
pub(super) fn hora_local(t: SystemTime) -> String {
    local(t).map_or_else(String::new, |tm| hh_mm(tm.tm_hour, tm.tm_min))
}

pub(super) fn hh_mm(hora: i32, minuto: i32) -> String {
    format!("{hora:02}:{minuto:02}")
}

/// La fecha y hora locales de `t`, con la zona del sistema y su horario de verano.
pub(super) fn local(t: SystemTime) -> Option<libc::tm> {
    let secs = libc::time_t::try_from(t.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `localtime_r` solo lee `secs` y escribe en `tm`, los dos vivos durante la llamada; es la versión
    // reentrante, sin estado compartido entre hilos.
    let lleno = unsafe { !libc::localtime_r(&secs, tm.as_mut_ptr()).is_null() };
    // SAFETY: `localtime_r` no devolvió nulo, así que llenó `tm`.
    lleno.then(|| unsafe { tm.assume_init() })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::github::{Detalle, Leido};
    use super::super::tests::pr;
    use super::*;

    fn carga(estado: Estado, login: Option<&str>) -> Carga<'_> {
        Carga {
            estado,
            ahora: Instant::now(),
            reloj: SystemTime::now(),
            login,
        }
    }

    fn data(blocks: &[Block]) -> Vec<(&str, &str)> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Data { label, value } => Some((label.as_str(), value.as_str())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn al_empezar_goes_in_the_foot() {
        let casa = std::env::var_os("HOME").map_or_else(|| "/home/ana".into(), PathBuf::from);
        let repo = Repo {
            root: casa.join("Sites/kiosko-api"),
            owner: "estudio-ana".into(),
            name: "kiosko-api".into(),
        };
        // El esqueleto: «Al empezar» ya está, con «———» en lugar de los datos.
        let mut g = Guardado::default();
        let filtro = Filtro::Asignados;
        let pidiendo = carga(Estado::Pidiendo(Pestana::Issues), Some("ana"));
        let s = capa(&repo, &g, Pestana::Issues, filtro, None, &pidiendo, "es");
        let detail = s.split.unwrap().detail;
        assert_eq!(detail.state, Load::Loading);
        assert_eq!(detail.blocks, []);
        assert_eq!(
            detail.foot[0],
            Block::Section {
                title: "Al empezar".into()
            }
        );
        assert_eq!(
            data(&detail.foot),
            [
                ("Rama", "———"),
                ("Desde", "———"),
                ("Worktree", "———"),
                ("Esta terminal", "———")
            ]
        );
        // Con el issue, el repo y el árbol: los datos del boceto.
        g.issues = Some((
            Leido::ahora(),
            vec![Issue {
                number: 304,
                title: "Reembolsos parciales".into(),
                labels: vec!["pagos".into()],
                creado: SystemTime::now(),
                pr: None,
                body: "Hoy solo se puede reembolsar un pedido completo.".into(),
            }],
            1,
        ));
        let vivo = carga(Estado::EnVivo(SystemTime::now()), Some("ana"));
        let s = capa(&repo, &g, Pestana::Issues, filtro, None, &vivo, "es");
        let detail = s.split.unwrap().detail;
        // Sin el repo todavía: no se sabe la base, y «Empezar» espera.
        assert_eq!(data(&detail.foot)[1], ("Desde", "———"));
        let offs: Vec<Option<&str>> = detail.buttons.iter().map(|b| b.off.as_deref()).collect();
        assert_eq!(
            offs,
            [None, Some("Leyendo GitHub…"), Some("Leyendo GitHub…")]
        );
        g.info = Some(json!({"default_branch": "main"}));
        g.limpio = Some(true);
        let s = capa(&repo, &g, Pestana::Issues, filtro, None, &vivo, "es");
        let detail = s.split.unwrap().detail;
        // Arriba, solo el cuerpo; lo que pasa al empezar, en el pie.
        assert_eq!(
            detail.blocks,
            [Block::Md {
                text: "Hoy solo se puede reembolsar un pedido completo.".into(),
                repo: Some("estudio-ana/kiosko-api".into()),
            }]
        );
        assert_eq!(
            data(&detail.foot),
            [
                ("Rama", "issue/304-reembolsos-parciales"),
                ("Desde", "main"),
                ("Worktree", "~/Sites/kiosko-api-304"),
                ("Esta terminal", "árbol limpio: se puede")
            ]
        );
        assert!(detail.buttons.iter().all(|b| b.off.is_none()));
        // Con cambios sin guardar, «Empezar aquí» se apaga y lo dice; el worktree sí se puede.
        g.limpio = Some(false);
        let s = capa(&repo, &g, Pestana::Issues, filtro, None, &vivo, "es");
        let detail = s.split.unwrap().detail;
        assert_eq!(
            data(&detail.foot)[3],
            ("Esta terminal", "hay cambios sin guardar")
        );
        let offs: Vec<Option<&str>> = detail.buttons.iter().map(|b| b.off.as_deref()).collect();
        assert_eq!(offs, [None, Some("Hay cambios sin guardar"), None]);
    }

    #[test]
    fn what_an_action_says_goes_first_in_the_foot() {
        let repo = Repo {
            root: "/tmp/r".into(),
            owner: "o".into(),
            name: "r".into(),
        };
        let mut g = Guardado {
            prs: Some((Leido::ahora(), vec![pr(318)], 1)),
            ..Guardado::default()
        };
        let vivo = carga(Estado::EnVivo(SystemTime::now()), Some("ana"));
        let pie = |g: &Guardado| {
            let s = capa(&repo, g, Pestana::Prs, Filtro::Tuyos, None, &vivo, "es");
            s.split.unwrap().detail.foot
        };
        // Sin nada que decir, un PR no lleva pie.
        assert_eq!(pie(&g), []);
        let aviso = Block::Row {
            left: "Aprobar".into(),
            right: "GitHub no contestó".into(),
            tone: Tone::Rust,
            mono: false,
        };
        for n in [304, 318] {
            g.avisos.insert(n, ("Aprobar", "GitHub no contestó".into()));
        }
        assert_eq!(pie(&g), std::slice::from_ref(&aviso));
        let issue = Issue {
            number: 304,
            title: "Reembolsos".into(),
            labels: Vec::new(),
            creado: SystemTime::now(),
            pr: None,
            body: "x".into(),
        };
        let detalle = detalle_issue(&issue, &g, &repo, "es");
        // Antes de «Al empezar»: si el pie no cabe, es lo que se ve.
        assert_eq!((&detalle.foot[0], detalle.foot.len()), (&aviso, 6));
    }

    #[test]
    fn your_own_login_reads_tu() {
        let repo = Repo {
            root: "/tmp/r".into(),
            owner: "o".into(),
            name: "r".into(),
        };
        let mut p = pr(321);
        p.author = "ana".into();
        p.detalle = Some(Detalle {
            revisiones: vec![("leo".into(), "APPROVED".into())],
            pedidas: vec!["ana".into()],
            ..Detalle::default()
        });
        let g = Guardado {
            prs: Some((Leido::ahora(), vec![p], 1)),
            ..Guardado::default()
        };
        let vivo = carga(Estado::EnVivo(SystemTime::now()), Some("ana"));
        let s = capa(&repo, &g, Pestana::Prs, Filtro::Tuyos, None, &vivo, "es");
        let split = s.split.unwrap();
        assert!(
            split.list.items[0].meta.starts_with("tú · "),
            "{}",
            split.list.items[0].meta
        );
        assert_eq!(split.detail.top.as_ref().unwrap().meta[1], "tú");
        let filas: Vec<(&str, &str)> = split
            .detail
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Row { left, right, .. } => Some((left.as_str(), right.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(filas, [("leo", "aprobó"), ("tú", "pendiente")]);
    }

    #[test]
    fn approved_rows_follow_the_search_and_the_chosen_its_reviews() {
        let repo = Repo {
            root: "/tmp/r".into(),
            owner: "o".into(),
            name: "r".into(),
        };
        let con = |n: u32, review: Review| {
            let mut p = pr(n);
            (p.ci, p.review) = (Ci::Pasa, review);
            p
        };
        // El 318, elegido, no tiene aprobación en sus revisiones aunque la búsqueda lo traiga; el 309 tenía una de un
        // detalle de antes, pero la búsqueda ya no lo trae.
        let mut g = Guardado {
            prs: Some((
                Leido::ahora(),
                vec![con(318, Review::Nada), con(309, Review::Aprobado)],
                2,
            )),
            aprobados: Some([318].into()),
            ..Guardado::default()
        };
        let vivo = carga(Estado::EnVivo(SystemTime::now()), Some("ana"));
        let marcas = |g: &Guardado| {
            let s = capa(&repo, g, Pestana::Prs, Filtro::Tuyos, None, &vivo, "es");
            s.split
                .unwrap()
                .list
                .items
                .into_iter()
                .map(|i| i.badge.map(|b| b.0))
                .collect::<Vec<_>>()
        };
        assert_eq!(marcas(&g), [Some("CI pasa".into()), Some("CI pasa".into())]);
        // Sin la búsqueda todavía, cada renglón dice lo que se sabe de sus revisiones.
        g.aprobados = None;
        assert_eq!(
            marcas(&g),
            [Some("CI pasa".into()), Some("aprobado".into())]
        );
    }

    #[test]
    fn ages_read_like_the_mock() {
        let ahora = UNIX_EPOCH + Duration::from_secs(100 * 86_400);
        let hace = |s: u64| edad(ahora - Duration::from_secs(s), ahora, "es");
        assert_eq!(hace(20 * 60), "hace 20 min");
        assert_eq!(hace(2 * 3600), "hace 2 h");
        assert_eq!(hace(30 * 3600), "ayer");
        assert_eq!(hace(3 * 86_400), "hace 3 días");
        assert_eq!(hace(8 * 86_400), "hace 1 sem");
        assert_eq!(hace(45 * 86_400), "hace 1 mes");
        assert_eq!(hace(70 * 86_400), "hace 2 meses");
        let en = |s: u64| edad(ahora - Duration::from_secs(s), ahora, "en");
        assert_eq!(en(20 * 60), "20 min ago");
        assert_eq!(en(2 * 3600), "2h ago");
        assert_eq!(en(30 * 3600), "yesterday");
        assert_eq!(en(3 * 86_400), "3 days ago");
        assert_eq!(en(8 * 86_400), "1 wk ago");
        assert_eq!(en(45 * 86_400), "1 month ago");
        assert_eq!(en(70 * 86_400), "2 months ago");
    }

    #[test]
    fn the_connection_speaks_the_hello_language() {
        let ahora = Instant::now();
        let en = |e: Estado| conn(&e, ahora, "en").text;
        assert_eq!(en(Estado::EnVivo(SystemTime::now())), "live");
        assert_eq!(
            en(Estado::SinRed(ahora - Duration::from_secs(240))),
            "offline · as of 4 min ago"
        );
        assert_eq!(en(Estado::SinVincular), "not linked");
        assert_eq!(
            en(Estado::Restringida("o".into())),
            "o hasn't approved the app yet"
        );
        assert_eq!(en(Estado::Pidiendo(Pestana::Prs)), "fetching PRs…");
        assert_eq!(en(Estado::Pidiendo(Pestana::Issues)), "fetching issues…");
        assert_eq!(en(Estado::NoContesto), "GitHub didn't respond");
        assert!(
            en(Estado::Limite(SystemTime::now(), Cuota::Core))
                .starts_with("GitHub rate limit · back at ")
        );
        assert_eq!(
            apagado(&Estado::NoContesto, "en").as_deref(),
            Some("Offline")
        );
        assert_eq!(no_esta("en").title, "This project isn't on GitHub");
    }

    #[test]
    fn a_pr_reads_in_english() {
        let repo = Repo {
            root: "/tmp/r".into(),
            owner: "o".into(),
            name: "r".into(),
        };
        let mut p = pr(321);
        p.author = "ana".into();
        (p.ci, p.added, p.removed) = (Ci::Falla("lint".into()), 12, 3);
        p.detalle = Some(Detalle {
            sha: "c321".into(),
            checks: vec![("lint".into(), Ci::Falla("lint".into()))],
            revisiones: vec![("leo".into(), "CHANGES_REQUESTED".into())],
            pedidas: vec!["ana".into()],
            archivos: vec![
                ("a.rs".into(), 10, 1),
                ("b.rs".into(), 1, 1),
                ("c.rs".into(), 1, 1),
            ],
            ..Detalle::default()
        });
        let g = Guardado {
            prs: Some((Leido::ahora(), vec![p], 1)),
            ..Guardado::default()
        };
        let vivo = carga(Estado::EnVivo(SystemTime::now()), Some("ana"));
        let s = capa(&repo, &g, Pestana::Prs, Filtro::Tuyos, None, &vivo, "en");
        let split = s.split.unwrap();
        let item = &split.list.items[0];
        assert!(item.meta.starts_with("you · "), "{}", item.meta);
        assert_eq!(
            item.badge.as_ref().map(|b| b.0.as_str()),
            Some("CI failing")
        );
        let textos: Vec<String> = split
            .detail
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Section { title } => Some(title.clone()),
                Block::Row { left, right, .. } => Some(format!("{left}: {right}")),
                _ => None,
            })
            .collect();
        assert_eq!(
            textos,
            [
                "CI",
                "lint: failing",
                "Reviews",
                "leo: requested changes",
                "you: pending",
                "Changes · +12 −3",
                "a.rs: +10 −1",
                "b.rs: +1 −1",
                "1 more file: +1 −1",
            ]
        );
        let botones: Vec<(&str, Option<&str>)> = split
            .detail
            .buttons
            .iter()
            .map(|b| (b.text.as_str(), b.off.as_deref()))
            .collect();
        assert_eq!(
            botones,
            [
                ("Review in worktree", None),
                // Es de «ana», la de la sesión.
                ("Approve", Some("It's yours")),
                ("Merge", Some("CI is failing")),
            ]
        );
    }
}
