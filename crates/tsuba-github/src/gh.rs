//! La sesión de `gh`, el cliente de GitHub, si la persona ya entró con él (decisión de Javier, 11-dic): de ahí se lee el
//! token de una cuenta una sola vez, al elegirla en los ajustes. `gh` no es el transporte: la API es la de `api.rs`.
//! Todo corre un proceso: solo en un hilo, nunca en el bucle del protocolo. Lo que imprime `gh` no va a ningún registro.

use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::api::Secret;

const HOST: &str = "github.com";

/// Dónde lo dejan Homebrew y los instaladores: una app abierta desde el Finder no hereda el PATH de la shell.
pub const DE_SIEMPRE: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];
/// Lo más que se espera a `gh`, que prueba cada cuenta contra GitHub.
pub const PLAZO: Duration = Duration::from_secs(10);

/// El `gh` que se puede ejecutar: el primero de `path` y, si no está, el de `de_siempre`. Una carpeta relativa del PATH
/// no cuenta: dependería de dónde se abrió la app.
pub fn buscar(path: Option<&OsStr>, de_siempre: &[&str]) -> Option<PathBuf> {
    path.into_iter()
        .flat_map(std::env::split_paths)
        .chain(de_siempre.iter().map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("gh"))
        .find(|gh| {
            gh.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Las cuentas de github.com con sesión en `gh`, por su login. Las que GitHub ya no acepta no salen; una que no
/// contestó a tiempo, sí. Sin sesión, o con un `gh` de antes de la 2.81 (no conoce `--json`), ninguna.
pub fn cuentas(gh: &Path, plazo: Duration) -> Vec<String> {
    // Con `--hostname` no prueba las de otros servidores, que pueden tardar o no contestar.
    let args = ["auth", "status", "--hostname", HOST, "--json", "hosts"];
    correr(gh, &args, plazo)
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .iter()
        .filter_map(|v| v["hosts"][HOST].as_array())
        .flatten()
        .filter(|c| matches!(c["state"].as_str(), Some("success" | "timeout")))
        .filter_map(|c| c["login"].as_str())
        .filter(|login| !login.is_empty())
        .map(String::from)
        .collect()
}

/// El token de `login` en `gh`.
pub fn token(gh: &Path, login: &str, plazo: Duration) -> Option<Secret> {
    let args = ["auth", "token", "--hostname", HOST, "--user", login];
    let salida = correr(gh, &args, plazo)?;
    let token = salida.trim();
    (!token.is_empty()).then(|| Secret(token.into()))
}

/// `gh` con `args`, sin entrada y sin sus errores. Sin `GH_TOKEN` ni `GITHUB_TOKEN`, que le ganan a su sesión, ni las
/// variables que le hacen poner colores en el JSON.
fn comando(gh: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(gh);
    c.args(args)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("GH_FORCE_TTY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    c
}

/// Lo que imprimió `gh`, si terminó bien antes de `plazo`; si no, se termina.
fn correr(gh: &Path, args: &[&str], plazo: Duration) -> Option<String> {
    let limite = Instant::now() + plazo;
    let mut hijo = comando(gh, args).spawn().ok()?;
    let mut stdout = hijo.stdout.take()?;
    // Se lee mientras corre: con la tubería llena no terminaría.
    let (tx, leido) = mpsc::channel();
    thread::spawn(move || {
        let mut s = String::new();
        if stdout.read_to_string(&mut s).is_ok() {
            let _ = tx.send(s);
        }
    });
    let bien = loop {
        match hijo.try_wait() {
            Ok(Some(estado)) => break estado.success(),
            Ok(None) if Instant::now() < limite => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = hijo.kill();
                let _ = hijo.wait();
                return None;
            }
        }
    };
    // Con plazo también: un hijo suyo puede conservar la salida abierta.
    let queda = limite.saturating_duration_since(Instant::now());
    leido.recv_timeout(queda).ok().filter(|_| bien)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Lo que imprime `gh auth status --json hosts` (la forma sale de su código, v2.105.0), con dos cuentas de
    /// github.com con sesión, una que GitHub ya no acepta y otra de un GitHub Enterprise.
    const HOSTS: &str = r#"{"hosts":{
        "ghe.ejemplo.com":[{"state":"success","active":true,"host":"ghe.ejemplo.com","login":"otra","tokenSource":"keyring","gitProtocol":"ssh"}],
        "github.com":[
            {"state":"success","active":true,"host":"github.com","login":"ana","tokenSource":"keyring","scopes":"admin:org, gist, repo","gitProtocol":"ssh"},
            {"state":"timeout","error":"timeout","active":false,"host":"github.com","login":"beto","tokenSource":"keyring","gitProtocol":"ssh"},
            {"state":"error","error":"HTTP 401","active":false,"host":"github.com","login":"vieja","tokenSource":"keyring","gitProtocol":"ssh"}]}}"#;

    /// Un `gh` falso en una carpeta propia, que contesta como el de verdad a las dos preguntas de Tsuba. El token de
    /// `ana` es `gho_de_ana`; de las demás no tiene.
    pub(crate) fn falso(nombre: &str) -> PathBuf {
        guion(
            nombre,
            &format!(
                "case \"$*\" in\n\
                 'auth status --hostname github.com --json hosts') cat <<'FIN'\n{HOSTS}\nFIN\n;;\n\
                 'auth token --hostname github.com --user ana') echo gho_de_ana ;;\n\
                 *) echo 'no oauth token found for github.com' >&2; exit 1 ;;\n\
                 esac\n"
            ),
        )
    }

    /// Como `falso`, con el token de `beto`, que tarda un segundo.
    pub(crate) fn lento(nombre: &str) -> PathBuf {
        guion(
            nombre,
            &format!(
                "case \"$2\" in\n\
                 status) cat <<'FIN'\n{HOSTS}\nFIN\n;;\n\
                 token) sleep 1; echo gho_de_beto ;;\n\
                 esac\n"
            ),
        )
    }

    fn guion(nombre: &str, cuerpo: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-gh-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gh = dir.join("gh");
        std::fs::write(&gh, format!("#!/bin/sh\n{cuerpo}")).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        gh
    }

    #[test]
    fn gh_is_found_without_the_shell_path() {
        let gh = falso("buscar");
        let dir = gh.parent().unwrap();
        let vacia = dir.join("vacia");
        std::fs::create_dir_all(&vacia).unwrap();
        // Sin estar en el PATH (o sin PATH), en los lugares de siempre.
        let de_siempre = [dir.to_str().unwrap()];
        assert_eq!(buscar(None, &de_siempre).as_ref(), Some(&gh));
        assert_eq!(
            buscar(Some(vacia.as_os_str()), &de_siempre).as_ref(),
            Some(&gh)
        );
        // En el PATH.
        let path = std::env::join_paths([&vacia, dir]).unwrap();
        assert_eq!(buscar(Some(&path), &[]).as_ref(), Some(&gh));
        assert_eq!(buscar(Some(vacia.as_os_str()), &[]), None);
        // Una carpeta relativa no cuenta, aunque lo tenga.
        let aqui = std::env::current_dir().unwrap();
        let arriba: PathBuf = aqui.components().skip(1).map(|_| "..").collect();
        let relativa = arriba.join(dir.strip_prefix("/").unwrap());
        assert!(relativa.join("gh").exists());
        assert_eq!(buscar(Some(relativa.as_os_str()), &[]), None);
        // Uno que no se puede ejecutar tampoco.
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(buscar(Some(&path), &[]), None);
        assert_eq!(DE_SIEMPRE, ["/opt/homebrew/bin", "/usr/local/bin"]);
    }

    #[test]
    fn only_github_com_accounts_with_a_session_are_listed() {
        assert_eq!(cuentas(&falso("cuentas"), PLAZO), ["ana", "beto"]);
        // Sin sesión, con una versión que no conoce `--json`, con algo que no es JSON o sin `gh`: ninguna.
        for (nombre, cuerpo) in [
            ("sin-sesion", r#"echo '{"hosts":{}}'"#),
            ("vieja", "echo 'unknown flag: --json' >&2; exit 1"),
            ("rara", "echo hola"),
        ] {
            assert!(
                cuentas(&guion(nombre, cuerpo), PLAZO).is_empty(),
                "{nombre}"
            );
        }
        assert!(cuentas(Path::new("/no/hay/gh"), PLAZO).is_empty());
    }

    #[test]
    fn the_token_is_the_chosen_accounts() {
        let gh = falso("token");
        assert_eq!(
            token(&gh, "ana", PLAZO).map(|t| t.0).as_deref(),
            Some("gho_de_ana")
        );
        assert!(token(&gh, "beto", PLAZO).is_none());
        assert!(token(&guion("vacio", "echo"), "ana", PLAZO).is_none());
        assert!(token(Path::new("/no/hay/gh"), "ana", PLAZO).is_none());
    }

    #[test]
    fn gh_answers_for_its_own_session() {
        // `GH_TOKEN` y `GITHUB_TOKEN` le ganan a la sesión de `gh`: daría el mismo token para cualquier cuenta.
        let c = comando(Path::new("/x/gh"), &["auth", "status"]);
        // Los otros dos le ponen colores al JSON.
        for v in ["GH_TOKEN", "GITHUB_TOKEN", "CLICOLOR_FORCE", "GH_FORCE_TTY"] {
            assert!(
                c.get_envs().any(|(k, val)| k == v && val.is_none()),
                "{v} llega a gh"
            );
        }
    }

    #[test]
    fn a_hung_gh_does_not_wait_forever() {
        let gh = guion("colgado", "exec sleep 30");
        let t0 = Instant::now();
        assert!(cuentas(&gh, Duration::from_millis(200)).is_empty());
        assert!(token(&gh, "ana", Duration::from_millis(200)).is_none());
        // Ni si terminó y un hijo suyo conserva su salida.
        let gh = guion("con-hijo", "sleep 6 &\necho gho_x");
        assert!(token(&gh, "ana", Duration::from_millis(200)).is_none());
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    }
}
