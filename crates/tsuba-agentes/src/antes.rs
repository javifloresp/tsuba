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

use crate::instalar::{self, Plan};

/// Los skills que dejaba el README en `<claude>/skills`, por el nombre de su carpeta y el `name:` de su `SKILL.md`.
pub const SKILLS: [&str; 3] = ["tsuba-taisho", "tsuba-avance", "tsuba-pagina"];

/// Lo que quedó de antes.
pub struct Antes {
    /// El plan de quitar la línea envuelta y los hooks; `None` si no hay nada de Tsuba en settings.json.
    pub settings: Option<Plan>,
    /// `<claude>/skills/<uno de SKILLS>` cuyo SKILL.md dice `name: <ese>` (un enlace cuenta como el enlace).
    pub skills: Vec<PathBuf>,
    /// `~/.local/bin/tsuba-agentes`, si existe.
    pub copia: Option<PathBuf>,
}

impl Antes {
    /// No quedó nada.
    pub fn nada(&self) -> bool {
        self.settings.is_none() && self.skills.is_empty() && self.copia.is_none()
    }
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
    // Un enlace roto también es la copia de antes: moverlo no le hace nada a nadie.
    let copia = home.map(|h| h.join(".local/bin/tsuba-agentes"));
    let copia = copia.filter(|p| fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()));
    Antes {
        settings: plan(settings).ok().flatten().map(|(.., plan)| plan),
        skills: skills.map(|(dir, _)| dir).collect(),
        copia,
    }
}

/// Lo de Tsuba en `settings` como dice ahora: dónde está de verdad (un enlace se sigue), su texto y el plan que lo
/// quita. `None` si no existe o no tiene nada de Tsuba que quitar; un error si no se puede leer o planear (JSON
/// inválido, una clave repetida).
fn plan(settings: &Path) -> Result<Option<(PathBuf, String, Plan)>, String> {
    let (path, old) = instalar::resolve(settings)?;
    let Some(old) = old else {
        return Ok(None);
    };
    // `plan_uninstall` reconoce a Tsuba en cualquier ruta: no le hace falta la suya.
    let plan = instalar::plan_uninstall(&old, Path::new(""))?;
    Ok((!plan.changes.is_empty()).then_some((path, old, plan)))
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
/// skills y la copia de `a` a `<respaldos>/antes-<fecha>/` (0700). Devuelve lo que respaldó o movió, ya en los
/// respaldos. Con un error para en ese paso: lo de antes sigue como estaba.
pub fn quitar(a: &Antes, settings: &Path, respaldos: &Path) -> io::Result<Vec<PathBuf>> {
    let mut hechos = Vec::new();
    // Sobre lo que dice ahora, no lo que se leyó: Claude Code también lo escribe. `apply` no escribe si cambió entre
    // leerlo y escribirlo.
    if a.settings.is_some()
        && let Some((path, old, plan)) = plan(settings).map_err(io::Error::other)?
    {
        hechos.extend(instalar::apply(&path, Some(&old), &plan.text, respaldos)?);
    }
    let van: Vec<&PathBuf> = a.skills.iter().chain(&a.copia).collect();
    if van.is_empty() {
        return Ok(hechos);
    }
    let dir = carpeta(respaldos)?;
    for de in van {
        let Some(nombre) = de.file_name() else {
            continue;
        };
        let a = dir.join(nombre);
        match mueve(de, &a) {
            Ok(()) => hechos.push(a),
            // Ya no estaba: alguien lo movió entre leer y quitar.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(hechos)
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

/// Mueve `de` a `a` sin seguir enlaces. Un enlace relativo se vuelve absoluto: movido a otra carpeta ya no llevaría a
/// su destino.
fn mueve(de: &Path, a: &Path) -> io::Result<()> {
    match fs::read_link(de) {
        Ok(destino) if destino.is_relative() => {
            let destino = de.parent().unwrap_or(Path::new("")).join(destino);
            symlink(destino, a)?;
            fs::remove_file(de)
        }
        _ => fs::rename(de, a),
    }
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

        let hechos = quitar(&a, &settings, &respaldos).unwrap();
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
        quitar(&a, &settings, &respaldos).unwrap();
        let quedo = fs::read_to_string(&settings).unwrap();
        assert!(
            quedo.contains("\"theme\": \"dark\"") && !quedo.contains("tsuba-agentes"),
            "{quedo}"
        );
        // Y si ya no hay nada de Tsuba, no lo toca ni lo respalda.
        let otra = respaldos.join("otra");
        assert_eq!(quitar(&a, &settings, &otra).unwrap(), Vec::<PathBuf>::new());
        assert_eq!(fs::read_to_string(&settings).unwrap(), quedo);
        assert!(!otra.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
