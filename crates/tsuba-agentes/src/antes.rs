//! Lo de antes: lo que un Tsuba de antes dejó fuera de sus paneles. En el `settings.json` de Claude Code, la línea de
//! estado envuelta y los hooks de Tsuba (los de `instalar`); en `<claude>/skills`, los tres skills de Tsuba; y en
//! `~/.local/bin`, la copia de `tsuba-agentes` que pedía el README.
//!
//! `leer` solo lee. `quitar` es lo único de Tsuba que escribe en la carpeta de Claude, y solo con el sí de la persona
//! (el clic en «Quitar lo de antes»): quita lo de Tsuba del `settings.json` con su respaldo (`instalar::apply`) y mueve
//! los skills y la copia a los respaldos de Tsuba. Nada se borra.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, symlink};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::instalar::{self, Plan};

/// Los skills que dejaba el README en `<claude>/skills`, por el nombre de su carpeta y el `name:` de su `SKILL.md`.
pub const SKILLS: [&str; 3] = ["tsuba-taisho", "tsuba-avance", "tsuba-pagina"];

/// La copia que pedía el README, dentro de la casa.
const COPIA: &str = ".local/bin/tsuba-agentes";

/// Lo que quedó de antes.
pub struct Antes {
    /// El plan de quitar la línea envuelta y los hooks; `None` si no hay nada de Tsuba en settings.json.
    pub settings: Option<Plan>,
    /// `<claude>/skills/<uno de SKILLS>` cuyo SKILL.md dice `name: <ese>` (un enlace cuenta como el enlace).
    pub skills: Vec<PathBuf>,
    /// `~/.local/bin/tsuba-agentes`, si es de Tsuba y el settings.json ya no la va a llamar.
    pub copia: Option<PathBuf>,
    /// Esa copia, si el settings.json la seguiría llamando después del plan (una línea envuelta que la persona editó,
    /// un hook que Tsuba no reconoce, un archivo que no sabe leer): se queda, o eso quedaría apuntando a nada.
    pub copia_queda: Option<PathBuf>,
}

impl Antes {
    /// No queda nada que quitar.
    pub fn nada(&self) -> bool {
        self.settings.is_none() && self.skills.is_empty() && self.copia.is_none()
    }
}

/// Lo que hizo `quitar`: lo que respaldó o movió, ya en los respaldos, y el error que lo paró, si hubo.
pub struct Quitado {
    pub hechos: Vec<PathBuf>,
    pub error: Option<io::Error>,
}

/// Lo que quedó de antes en `settings` (el `settings.json` de Claude Code), en la carpeta de Claude `claude` y en la
/// casa. Solo lee.
pub fn leer(settings: &Path, claude: &Path, home: Option<&Path>) -> Antes {
    let skills = SKILLS
        .iter()
        .map(|nombre| (claude.join("skills").join(nombre), nombre));
    let skills = skills.filter(|(dir, nombre)| {
        fs::read_to_string(dir.join("SKILL.md")).is_ok_and(|md| se_llama(&md, nombre))
    });
    let leido = leido(settings);
    let copia = home.map(|h| h.join(COPIA)).filter(|p| es_la_copia(p));
    let (copia, copia_queda) = match copia {
        Some(copia) if la_llama(&leido, &copia) => (None, Some(copia)),
        copia => (copia, None),
    };
    Antes {
        settings: leido.ok().and_then(|l| l.plan.ok().flatten()),
        skills: skills.map(|(dir, _)| dir).collect(),
        copia,
        copia_queda,
    }
}

/// El `settings.json` como dice ahora: dónde está de verdad (un enlace se sigue), su texto (`None` si no existe) y el
/// plan que quita lo de Tsuba, si hay algo que quitar. El plan es un error si no se puede planear (JSON inválido, una
/// clave repetida); todo, si no se puede leer.
struct Leido {
    path: PathBuf,
    text: Option<String>,
    plan: Result<Option<Plan>, String>,
}

fn leido(settings: &Path) -> Result<Leido, String> {
    let (path, text) = instalar::resolve(settings)?;
    let plan = match &text {
        None => Ok(None),
        // `plan_uninstall` reconoce a Tsuba en cualquier ruta: no le hace falta la suya.
        Some(text) => instalar::plan_uninstall(text, Path::new(""))
            .map(|plan| (!plan.changes.is_empty()).then_some(plan)),
    };
    Ok(Leido { path, text, plan })
}

/// Si `p` es la copia de antes: un archivo normal, o un enlace (aunque esté roto) a un `tsuba-agentes`.
fn es_la_copia(p: &Path) -> bool {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => true,
        Ok(m) if m.is_symlink() => {
            fs::read_link(p).is_ok_and(|d| d.file_name().is_some_and(|n| n == "tsuba-agentes"))
        }
        _ => false,
    }
}

/// Si el `settings.json`, como quedaría con su plan, seguiría llamando a `copia`: algo de Tsuba que el plan no quita,
/// o la ruta de la copia (entera, con `~` o con `$HOME`) en cualquier parte. Si no se puede leer, o nombra a
/// `tsuba-agentes` y no se puede planear, no se sabe que no: cuenta como que sí.
fn la_llama(leido: &Result<Leido, String>, copia: &Path) -> bool {
    let Ok(leido) = leido else {
        return true;
    };
    let Some(ahora) = &leido.text else {
        return false;
    };
    let (despues, text) = match &leido.plan {
        Ok(Some(plan)) => (plan.after.clone(), plan.text.as_str()),
        Ok(None) => (
            serde_json::from_str::<Value>(ahora).unwrap_or_default(),
            ahora.as_str(),
        ),
        Err(_) => return ahora.contains("tsuba-agentes"),
    };
    let (linea, pide, pregunta, contestada) = instalar::present(&despues);
    let de_tsuba = linea.or(pide).or(pregunta).or(contestada).is_some()
        || !instalar::dentro_present(&despues).is_empty();
    let rutas = [
        copia.display().to_string(),
        format!("~/{COPIA}"),
        format!("$HOME/{COPIA}"),
        format!("${{HOME}}/{COPIA}"),
    ];
    de_tsuba || rutas.iter().any(|r| text.contains(r.as_str()))
}

/// Si el encabezado de un `SKILL.md` (entre las dos primeras `---`) dice `name: <nombre>`, con o sin comillas.
fn se_llama(md: &str, nombre: &str) -> bool {
    let mut lineas = md.lines().map(str::trim_end);
    lineas.next() == Some("---")
        && lineas.take_while(|l| *l != "---").any(|l| {
            l.strip_prefix("name:")
                .is_some_and(|v| v.trim().trim_matches(['"', '\'']) == nombre)
        })
}

/// Quita lo de antes: lo de Tsuba del `settings.json` como dice ahora, con su respaldo (`instalar::apply`), y mueve los
/// skills y la copia de `a` a `<respaldos>/antes-<fecha>/` (0700). La copia, solo si el `settings.json` ya no la llama.
/// Para en el primer error, y aun así devuelve lo que alcanzó a respaldar o mover: eso ya está en los respaldos, y lo
/// demás sigue donde estaba.
pub fn quitar(a: &Antes, settings: &Path, respaldos: &Path) -> Quitado {
    quitar_con(a, settings, respaldos, &mueve)
}

/// `quitar`, moviendo con `mueve`.
fn quitar_con(
    a: &Antes,
    settings: &Path,
    respaldos: &Path,
    mueve: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> Quitado {
    let mut hechos = Vec::new();
    let error = (|| {
        // Sobre lo que dice ahora, no lo que se leyó: Claude Code también lo escribe. `apply` no escribe si cambió
        // entre leerlo y escribirlo.
        if a.settings.is_some() {
            let leido = leido(settings).map_err(io::Error::other)?;
            if let Some(plan) = leido.plan.map_err(io::Error::other)? {
                let old = leido.text.as_deref();
                hechos.extend(instalar::apply(&leido.path, old, &plan.text, respaldos)?);
            }
        }
        let copia = a.copia.as_ref().filter(|c| !la_llama(&leido(settings), c));
        // La carpeta se hace al mover lo primero, y se deshace si eso no se pudo: no quedan carpetas vacías.
        let mut dir: Option<PathBuf> = None;
        for de in a.skills.iter().chain(copia) {
            let Some(nombre) = de.file_name() else {
                continue;
            };
            // Ya no estaba: alguien lo movió entre leer y quitar.
            if fs::symlink_metadata(de).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
                continue;
            }
            let nueva = dir.is_none();
            let carpeta = match &dir {
                Some(dir) => dir.clone(),
                None => dir.insert(carpeta(respaldos)?).clone(),
            };
            let a = carpeta.join(nombre);
            match mueve(de, &a) {
                Ok(()) => hechos.push(a),
                Err(e) => {
                    if nueva {
                        // Solo si quedó vacía.
                        let _ = fs::remove_dir(&carpeta);
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    })()
    .err();
    Quitado { hechos, error }
}

/// Una carpeta nueva `antes-<fecha>` en `respaldos` (las dos 0700).
fn carpeta(respaldos: &Path) -> io::Result<PathBuf> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(respaldos)?;
    let stamp = instalar::stamp();
    let mut n = 0;
    loop {
        let dir = match n {
            0 => respaldos.join(format!("antes-{stamp}")),
            n => respaldos.join(format!("antes-{stamp}-{n}")),
        };
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Mueve `de` a `a` sin seguir enlaces.
fn mueve(de: &Path, a: &Path) -> io::Result<()> {
    mueve_con(de, a, &|de, a| fs::rename(de, a))
}

/// `mueve`, renombrando con `renombra`. Un enlace relativo se vuelve absoluto: movido a otra carpeta ya no llevaría a
/// su destino. Si `de` y `a` están en discos distintos (`CrossesDevices`), copia, comprueba la copia y solo entonces
/// quita el original; si algo falla, deja el original y lo copiado.
fn mueve_con(
    de: &Path,
    a: &Path,
    renombra: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    if let Ok(destino) = fs::read_link(de)
        && destino.is_relative()
    {
        let destino = de.parent().unwrap_or(Path::new("")).join(destino);
        symlink(destino, a)?;
        return fs::remove_file(de);
    }
    match renombra(de, a) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            copia(de, a)?;
            if !igual(de, a)? {
                return Err(io::Error::other(
                    "la copia en los respaldos no quedó igual al original",
                ));
            }
            if fs::symlink_metadata(de)?.is_dir() {
                fs::remove_dir_all(de)
            } else {
                fs::remove_file(de)
            }
        }
        otro => otro,
    }
}

/// Copia `de` en `a`, que no existe: sin seguir enlaces (van como enlaces) y con sus permisos.
fn copia(de: &Path, a: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(de)?;
    if meta.is_symlink() {
        symlink(fs::read_link(de)?, a)
    } else if meta.is_dir() {
        fs::create_dir(a)?;
        for entrada in fs::read_dir(de)? {
            let entrada = entrada?;
            copia(&entrada.path(), &a.join(entrada.file_name()))?;
        }
        // Al final: una carpeta sin permiso de escritura no dejaría copiar lo de adentro.
        fs::set_permissions(a, meta.permissions())
    } else {
        // `fs::copy` también copia los permisos.
        fs::copy(de, a).map(|_| ())
    }
}

/// Si `a` es una copia completa de `de`: lo mismo en cada lugar, con los mismos permisos.
fn igual(de: &Path, a: &Path) -> io::Result<bool> {
    let (m, n) = (fs::symlink_metadata(de)?, fs::symlink_metadata(a)?);
    if m.file_type() != n.file_type() || (!m.is_symlink() && m.permissions() != n.permissions()) {
        return Ok(false);
    }
    if m.is_symlink() {
        return Ok(fs::read_link(de)? == fs::read_link(a)?);
    }
    if !m.is_dir() {
        return Ok(m.len() == n.len() && fs::read(de)? == fs::read(a)?);
    }
    let nombres = |d: &Path| -> io::Result<Vec<_>> {
        let mut v = fs::read_dir(d)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        v.sort();
        Ok(v)
    };
    let (unos, otros) = (nombres(de)?, nombres(a)?);
    if unos != otros {
        return Ok(false);
    }
    for nombre in unos {
        if !igual(&de.join(&nombre), &a.join(&nombre))? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::instalar::plan_install;
    use crate::transcripcion::tests::scratch;

    /// Lo que dejaba «Instalar» en un `settings.json` con línea de estado y otra clave.
    fn instalado(me: &Path) -> String {
        let original = r#"{
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "bash ~/.claude/statusline-command.sh"
  }
}
"#;
        plan_install(Some(original), me).unwrap().text
    }

    /// Un skill en `<claude>/skills/<carpeta>` cuyo SKILL.md dice `name: <nombre>`.
    fn skill(claude: &Path, carpeta: &str, nombre: &str) -> PathBuf {
        let dir = claude.join("skills").join(carpeta);
        fs::create_dir_all(&dir).unwrap();
        let md = format!("---\nname: {nombre}\ndescription: algo\n---\n\n# {nombre}\n");
        fs::write(dir.join("SKILL.md"), md).unwrap();
        dir
    }

    #[test]
    fn the_old_setup_is_read_and_only_ours() {
        let dir = scratch("antes-leer");
        let (claude, home) = (dir.join("claude"), dir.join("casa"));
        let settings = claude.join("settings.json");
        fs::create_dir_all(&claude).unwrap();
        // Sin nada: ni archivo, ni skills, ni copia.
        let a = leer(&settings, &claude, Some(&home));
        assert!(a.nada());
        // Un settings.json sin nada de Tsuba tampoco cuenta.
        fs::write(&settings, "{\"model\": \"opus\"}\n").unwrap();
        assert!(leer(&settings, &claude, Some(&home)).nada());

        let me = home.join(".local/bin/tsuba-agentes");
        fs::write(&settings, instalado(&me)).unwrap();
        let avance = skill(&claude, "tsuba-avance", "tsuba-avance");
        // Uno que no es de los tres, y uno de los tres que se llama de otro modo: no son de Tsuba.
        skill(&claude, "tsuba-otro", "tsuba-otro");
        skill(&claude, "tsuba-pagina", "otra");
        // Un archivo suelto con el nombre de uno, sin SKILL.md.
        fs::write(claude.join("skills/tsuba-taisho"), "").unwrap();
        let a = leer(&settings, &claude, Some(&home));
        assert!(!a.nada());
        let plan = a.settings.as_ref().expect("lo de Tsuba en settings.json");
        assert_eq!(
            plan.text,
            instalar::plan_uninstall(&instalado(&me), &me).unwrap().text
        );
        assert_eq!(a.skills, std::slice::from_ref(&avance));
        assert_eq!(a.copia, None);

        // La copia de ~/.local/bin, si existe.
        fs::create_dir_all(me.parent().unwrap()).unwrap();
        fs::write(&me, "viejo").unwrap();
        assert_eq!(
            leer(&settings, &claude, Some(&home)).copia,
            Some(me.clone())
        );
        assert_eq!(leer(&settings, &claude, None).copia, None);

        // Un skill que es un enlace cuenta como el enlace; su `name:` puede ir entre comillas.
        let fuera = dir.join("dotfiles/taisho");
        fs::create_dir_all(&fuera).unwrap();
        fs::write(fuera.join("SKILL.md"), "---\nname: \"tsuba-taisho\"\n---\n").unwrap();
        fs::remove_file(claude.join("skills/tsuba-taisho")).unwrap();
        symlink(&fuera, claude.join("skills/tsuba-taisho")).unwrap();
        let a = leer(&settings, &claude, Some(&home));
        assert_eq!(a.skills, [claude.join("skills/tsuba-taisho"), avance]);

        // Leer no cambió nada.
        assert_eq!(fs::read_to_string(&settings).unwrap(), instalado(&me));
        assert_eq!(fs::read_to_string(&me).unwrap(), "viejo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quitar_backs_up_and_moves() {
        let dir = scratch("antes-quitar");
        let (claude, home) = (dir.join("claude"), dir.join("casa"));
        let respaldos = dir.join("estado").join(instalar::BACKUPS);
        let settings = claude.join("settings.json");
        let me = home.join(".local/bin/tsuba-agentes");
        fs::create_dir_all(me.parent().unwrap()).unwrap();
        fs::write(&me, "viejo").unwrap();
        fs::create_dir_all(&claude).unwrap();
        let texto = instalado(&me);
        fs::write(&settings, &texto).unwrap();
        skill(&claude, "tsuba-avance", "tsuba-avance");
        // Un skill que es un enlace relativo: se mueve como enlace y su destino sigue donde estaba.
        let fuera = dir.join("dotfiles/pagina");
        fs::create_dir_all(&fuera).unwrap();
        fs::write(fuera.join("SKILL.md"), "---\nname: tsuba-pagina\n---\n").unwrap();
        symlink("../../dotfiles/pagina", claude.join("skills/tsuba-pagina")).unwrap();
        let a = leer(&settings, &claude, Some(&home));
        assert_eq!(a.skills.len(), 2);

        let Quitado { hechos, error } = quitar(&a, &settings, &respaldos);
        assert!(error.is_none(), "{error:?}");
        // settings.json, como lo deja `plan_uninstall`; su respaldo es lo de antes, solo para la persona.
        let sin = instalar::plan_uninstall(&texto, &me).unwrap().text;
        assert_eq!(fs::read_to_string(&settings).unwrap(), sin);
        let [copia, avance, pagina, agentes] = &hechos[..] else {
            panic!("{hechos:?}");
        };
        assert!(copia.starts_with(&respaldos), "{copia:?}");
        assert_eq!(fs::read_to_string(copia).unwrap(), texto);
        let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo(copia), 0o600);
        // Lo demás, en una carpeta `antes-<fecha>` de los respaldos, solo para la persona.
        let antes = pagina.parent().unwrap();
        assert_eq!(antes.parent().unwrap(), respaldos);
        assert!(
            antes
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("antes-")
        );
        assert_eq!(modo(antes), 0o700);
        assert_eq!(
            [avance, pagina, agentes].map(|p| p.file_name().unwrap().to_owned()),
            ["tsuba-avance", "tsuba-pagina", "tsuba-agentes"].map(std::ffi::OsString::from)
        );
        assert!(
            fs::read_to_string(avance.join("SKILL.md"))
                .unwrap()
                .contains("tsuba-avance")
        );
        assert!(
            fs::symlink_metadata(pagina)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read_link(pagina).unwrap().canonicalize().unwrap(),
            fuera.canonicalize().unwrap()
        );
        assert!(fuera.join("SKILL.md").is_file());
        assert_eq!(fs::read_to_string(agentes).unwrap(), "viejo");
        // Y ya no donde estaban.
        for p in [
            claude.join("skills/tsuba-avance"),
            claude.join("skills/tsuba-pagina"),
            me.clone(),
        ] {
            assert!(fs::symlink_metadata(&p).is_err(), "{p:?}");
        }
        assert!(leer(&settings, &claude, Some(&home)).nada());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quitar_works_on_the_file_as_it_is_now() {
        let dir = scratch("antes-ahora");
        let claude = dir.join("claude");
        let respaldos = dir.join("respaldos");
        let settings = claude.join("settings.json");
        let me = dir.join("bin/tsuba-agentes");
        fs::create_dir_all(&claude).unwrap();
        fs::write(&settings, instalado(&me)).unwrap();
        let a = leer(&settings, &claude, None);
        // Entre leer y quitar, Claude Code escribió otra clave: se queda.
        let ahora = instalado(&me).replacen("{\n", "{\n  \"theme\": \"dark\",\n", 1);
        fs::write(&settings, &ahora).unwrap();
        assert!(quitar(&a, &settings, &respaldos).error.is_none());
        let quedo = fs::read_to_string(&settings).unwrap();
        assert!(
            quedo.contains("\"theme\": \"dark\"") && !quedo.contains("tsuba-agentes"),
            "{quedo}"
        );
        // Y si ya no hay nada de Tsuba, no lo toca ni lo respalda.
        let otra = respaldos.join("otra");
        let hecho = quitar(&a, &settings, &otra);
        assert!(hecho.hechos.is_empty() && hecho.error.is_none());
        assert_eq!(fs::read_to_string(&settings).unwrap(), quedo);
        assert!(!otra.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Una casa con lo de antes instalado por la copia de `~/.local/bin`: (dir, claude, casa, settings, copia).
    fn con_copia(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
        let dir = scratch(name);
        let (claude, home) = (dir.join("claude"), dir.join("casa"));
        let settings = claude.join("settings.json");
        let copia = home.join(COPIA);
        fs::create_dir_all(copia.parent().unwrap()).unwrap();
        fs::write(&copia, "viejo").unwrap();
        fs::create_dir_all(&claude).unwrap();
        fs::write(&settings, instalado(&copia)).unwrap();
        (dir, claude, home, settings, copia)
    }

    #[test]
    fn the_copy_stays_while_settings_still_calls_it() {
        let (dir, claude, home, settings, copia) = con_copia("antes-copia-queda");
        let respaldos = dir.join("respaldos");
        // Con todo lo de Tsuba quitable, la copia se va con lo demás.
        let a = leer(&settings, &claude, Some(&home));
        assert_eq!(
            (a.copia.as_ref(), a.copia_queda.as_ref()),
            (Some(&copia), None)
        );
        // La línea envuelta que la persona editó se queda, y llama a la copia: la copia también.
        let mut todo: Value = serde_json::from_str(&instalado(&copia)).unwrap();
        let linea = format!("{} | cat", todo["statusLine"]["command"].as_str().unwrap());
        todo["statusLine"]["command"] = linea.into();
        fs::write(&settings, todo.to_string()).unwrap();
        let a = leer(&settings, &claude, Some(&home));
        assert!(a.settings.is_some(), "los hooks sí se van");
        assert_eq!(
            (a.copia.as_ref(), a.copia_queda.as_ref()),
            (None, Some(&copia))
        );
        let hecho = quitar(&a, &settings, &respaldos);
        assert!(hecho.error.is_none(), "{:?}", hecho.error);
        assert_eq!(fs::read_to_string(&copia).unwrap(), "viejo");
        assert!(!fs::read_to_string(&settings).unwrap().contains(" pide"));
        // Ni aunque la lista de antes la trajera: al quitar se vuelve a mirar el archivo.
        let vieja = Antes {
            copia: Some(copia.clone()),
            ..leer(&settings, &claude, Some(&home))
        };
        assert!(quitar(&vieja, &settings, &respaldos).error.is_none());
        assert!(copia.is_file());
        // Un hook que Tsuba no reconoce, con su ruta, con `~` o con `$HOME`.
        let ruta = copia.display().to_string();
        for llama in [
            ruta.as_str(),
            "~/.local/bin/tsuba-agentes",
            "$HOME/.local/bin/tsuba-agentes",
        ] {
            let hook = format!(
                r#"{{"hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"{llama} otra-cosa"}}]}}]}}}}"#
            );
            fs::write(&settings, &hook).unwrap();
            let a = leer(&settings, &claude, Some(&home));
            assert_eq!(a.copia_queda.as_ref(), Some(&copia), "{llama}");
            assert!(a.nada(), "{llama}");
        }
        // Un archivo que no se sabe leer y nombra a tsuba-agentes; o uno que no se puede leer.
        fs::write(&settings, "{\"x\": \"tsuba-agentes pide\", tru}").unwrap();
        assert_eq!(
            leer(&settings, &claude, Some(&home)).copia_queda,
            Some(copia.clone())
        );
        fs::remove_file(&settings).unwrap();
        symlink(dir.join("no-existe.json"), &settings).unwrap();
        assert_eq!(
            leer(&settings, &claude, Some(&home)).copia_queda,
            Some(copia.clone())
        );
        // Sin archivo, o con uno sin nada de Tsuba, se ofrece.
        fs::remove_file(&settings).unwrap();
        assert_eq!(
            leer(&settings, &claude, Some(&home)).copia,
            Some(copia.clone())
        );
        fs::write(&settings, "[1]").unwrap();
        assert_eq!(
            leer(&settings, &claude, Some(&home)).copia,
            Some(copia.clone())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_tsuba_agentes_counts_as_the_copy() {
        let (dir, claude, home, settings, copia) = con_copia("antes-solo-la-copia");
        fs::write(&settings, "{}").unwrap();
        let es = |casa: &Path| leer(&settings, &claude, Some(casa)).copia.is_some();
        assert!(es(&home));
        // Un enlace a otro programa no; a un tsuba-agentes sí, aunque esté roto.
        fs::remove_file(&copia).unwrap();
        symlink("/usr/bin/true", &copia).unwrap();
        assert!(!es(&home));
        fs::remove_file(&copia).unwrap();
        symlink("/no/existe/tsuba-agentes", &copia).unwrap();
        assert!(es(&home));
        // Una carpeta no.
        fs::remove_file(&copia).unwrap();
        fs::create_dir(&copia).unwrap();
        assert!(!es(&home));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_half_done_quitar_says_what_it_did() {
        let (dir, claude, home, settings, copia) = con_copia("antes-a-medias");
        let respaldos = dir.join("respaldos");
        let avance = skill(&claude, "tsuba-avance", "tsuba-avance");
        let pagina = skill(&claude, "tsuba-pagina", "tsuba-pagina");
        let a = leer(&settings, &claude, Some(&home));
        // El segundo movimiento falla.
        let cuenta = std::cell::Cell::new(0);
        let falla = |de: &Path, a: &Path| {
            cuenta.set(cuenta.get() + 1);
            if cuenta.get() == 2 {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            mueve(de, a)
        };
        let Quitado { hechos, error } = quitar_con(&a, &settings, &respaldos, &falla);
        assert_eq!(
            error.map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        // Lo que sí hizo: el respaldo del archivo y el primer skill, ya en los respaldos.
        let [respaldo, movido] = &hechos[..] else {
            panic!("{hechos:?}");
        };
        assert!(respaldo.is_file() && respaldo.starts_with(&respaldos));
        assert!(movido.join("SKILL.md").is_file() && !avance.exists());
        // Lo demás, donde estaba.
        assert!(pagina.join("SKILL.md").is_file() && copia.is_file());

        // Si falla lo primero que se mueve, no queda una carpeta vacía en los respaldos.
        let otros = dir.join("otros");
        let nunca = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::PermissionDenied));
        let a = leer(&settings, &claude, Some(&home));
        let Quitado { hechos, error } = quitar_con(&a, &settings, &otros, &nunca);
        assert!(hechos.is_empty() && error.is_some());
        let dentro: Vec<_> = fs::read_dir(&otros).unwrap().collect();
        assert!(dentro.is_empty(), "{dentro:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Un árbol como un skill: un archivo 0640, una carpeta 0750 con otro adentro, y un enlace relativo.
    fn arbol(dir: &Path) {
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("SKILL.md"), "---\nname: tsuba-avance\n---\n").unwrap();
        fs::set_permissions(dir.join("SKILL.md"), fs::Permissions::from_mode(0o640)).unwrap();
        fs::write(dir.join("sub/x.txt"), "x").unwrap();
        fs::set_permissions(dir.join("sub"), fs::Permissions::from_mode(0o750)).unwrap();
        symlink("SKILL.md", dir.join("enlace")).unwrap();
    }

    #[test]
    fn across_disks_it_copies_checks_and_then_removes() {
        let dir = scratch("antes-otro-disco");
        let (de, a) = (
            dir.join("skills/tsuba-avance"),
            dir.join("respaldos/tsuba-avance"),
        );
        arbol(&de);
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        let otro_disco = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::CrossesDevices));
        mueve_con(&de, &a, &otro_disco).unwrap();
        assert!(!de.exists());
        let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(fs::read_to_string(a.join("sub/x.txt")).unwrap(), "x");
        assert_eq!(
            (modo(&a.join("SKILL.md")), modo(&a.join("sub"))),
            (0o640, 0o750)
        );
        assert_eq!(
            fs::read_link(a.join("enlace")).unwrap(),
            Path::new("SKILL.md")
        );
        // Un archivo suelto también.
        let (bin, copia) = (
            dir.join("bin/tsuba-agentes"),
            dir.join("respaldos/tsuba-agentes"),
        );
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "viejo").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        mueve_con(&bin, &copia, &otro_disco).unwrap();
        assert!(!bin.exists() && modo(&copia) == 0o755);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn across_disks_a_failed_copy_keeps_the_original() {
        let dir = scratch("antes-otro-disco-falla");
        let (de, a) = (
            dir.join("skills/tsuba-avance"),
            dir.join("respaldos/tsuba-avance"),
        );
        arbol(&de);
        // Uno que no se puede leer: la copia queda a medias.
        let cerrado = de.join("sub/cerrado");
        fs::write(&cerrado, "no").unwrap();
        fs::set_permissions(&cerrado, fs::Permissions::from_mode(0o000)).unwrap();
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        let otro_disco = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::CrossesDevices));
        assert!(mueve_con(&de, &a, &otro_disco).is_err());
        // El original, entero; lo copiado, ahí sigue: nada se borra.
        assert_eq!(fs::read_to_string(de.join("sub/x.txt")).unwrap(), "x");
        assert!(fs::symlink_metadata(&cerrado).is_ok() && de.join("SKILL.md").is_file());
        assert!(a.is_dir());
        fs::set_permissions(&cerrado, fs::Permissions::from_mode(0o600)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
