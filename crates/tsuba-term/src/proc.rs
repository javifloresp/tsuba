//! El proceso en primer plano de un PTY, su nombre, su carpeta y su línea de comando, preguntándole al sistema:
//! `/proc` en Linux, `libproc` y `sysctl` en macOS.

use std::os::fd::RawFd;
use std::path::PathBuf;

/// Cuántos argumentos se leen como mucho; con más, `process_args` da `None`.
const MAX_ARGS: usize = 64;
/// Cuántos bytes suman los argumentos como mucho; con más, `process_args` da `None`.
const MAX_ARG_BYTES: usize = 4096;

/// Los argumentos, si no son demasiados (`MAX_ARGS`, `MAX_ARG_BYTES`). Lo que no es UTF-8 se lee con �.
fn within_limits<'a>(args: impl Iterator<Item = &'a [u8]>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut bytes = 0;
    for arg in args {
        bytes += arg.len();
        if out.len() == MAX_ARGS || bytes > MAX_ARG_BYTES {
            return None;
        }
        out.push(String::from_utf8_lossy(arg).into_owned());
    }
    (!out.is_empty()).then_some(out)
}

/// El grupo de procesos en primer plano de la terminal de `fd` (`tcgetpgrp`).
pub fn foreground_pgrp(fd: RawFd) -> Option<i32> {
    let pgrp = unsafe { libc::tcgetpgrp(fd) };
    (pgrp > 0).then_some(pgrp)
}

/// El nombre corto del programa, como lo muestra `ps -o comm`.
#[cfg(target_os = "linux")]
pub fn process_name(pid: i32) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let name = comm.trim_end_matches('\n');
    (!name.is_empty()).then(|| name.to_owned())
}

/// La carpeta actual del proceso.
#[cfg(target_os = "linux")]
pub fn process_cwd(pid: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// La línea de comando del proceso: el programa y sus argumentos, como se lanzó. `None` si son más de `MAX_ARGS` o
/// suman más de `MAX_ARG_BYTES`.
#[cfg(target_os = "linux")]
pub fn process_args(pid: i32) -> Option<Vec<String>> {
    use std::io::Read;

    // Cada argumento termina en NUL. Lo que pasa de los topes no hace falta leerlo entero.
    let limit = (MAX_ARG_BYTES + MAX_ARGS + 1) as u64;
    let mut cmdline = Vec::new();
    std::fs::File::open(format!("/proc/{pid}/cmdline"))
        .ok()?
        .take(limit)
        .read_to_end(&mut cmdline)
        .ok()?;
    let cmdline = cmdline.strip_suffix(&[0]).unwrap_or(&cmdline);
    if cmdline.is_empty() {
        return None;
    }
    within_limits(cmdline.split(|&b| b == 0))
}

/// El nombre corto del programa, como lo muestra `ps -o comm`.
#[cfg(target_os = "macos")]
pub fn process_name(pid: i32) -> Option<String> {
    // `proc_name` llena hasta 2·MAXCOMLEN; con 256 sobra.
    let mut buf = [0u8; 256];
    let len = unsafe { libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf8_lossy(&buf[..len as usize]).into_owned())
}

/// La carpeta actual del proceso.
#[cfg(target_os = "macos")]
pub fn process_cwd(pid: i32) -> Option<PathBuf> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;

    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    if got != size {
        return None;
    }
    // `vip_path` es un `char[MAXPATHLEN]` que libc parte en 32×32; la ruta termina en NUL.
    let path = &info.pvi_cdir.vip_path;
    let bytes =
        unsafe { std::slice::from_raw_parts(path.as_ptr().cast::<u8>(), size_of_val(path)) };
    let path = CStr::from_bytes_until_nul(bytes).ok()?.to_bytes();
    (!path.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(path)))
}

/// La línea de comando del proceso: el programa y sus argumentos, como se lanzó. `None` si son más de `MAX_ARGS` o
/// suman más de `MAX_ARG_BYTES`.
#[cfg(target_os = "macos")]
pub fn process_args(pid: i32) -> Option<Vec<String>> {
    // `KERN_PROCARGS2` necesita un búfer del tamaño de `KERN_ARGMAX`, aunque se use poco.
    let mut argmax: libc::c_int = 0;
    let mut size = size_of::<libc::c_int>();
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let ok = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&raw mut argmax).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 || argmax <= 0 {
        return None;
    }
    let mut buf = vec![0u8; argmax as usize];
    let mut size = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let ok = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 {
        return None;
    }
    // `argc`, la ruta del ejecutable, relleno de NUL y luego `argc` cadenas, cada una terminada en NUL.
    let buf = buf.get(..size)?;
    let (argc, rest) = buf.split_first_chunk::<4>()?;
    let argc = usize::try_from(i32::from_ne_bytes(*argc)).ok()?;
    let rest = &rest[rest.iter().position(|&b| b == 0)?..];
    let rest = &rest[rest.iter().position(|&b| b != 0)?..];
    within_limits(rest.split(|&b| b == 0).take(argc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_process_name_and_cwd() {
        let pid = std::process::id() as i32;
        let exe = std::env::current_exe().unwrap();
        let name = process_name(pid).unwrap();
        // El nombre corto puede venir cortado (16 bytes en Linux): basta con que sea el inicio.
        assert!(
            exe.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(&name),
            "{name:?} no es el inicio de {exe:?}"
        );
        assert_eq!(
            process_cwd(pid).unwrap().canonicalize().unwrap(),
            std::env::current_dir().unwrap().canonicalize().unwrap()
        );
    }

    /// Un hijo que corre `program args…` y se mata al soltarse.
    struct Child(std::process::Child);

    impl Child {
        fn run(program: &str, args: &[&str]) -> Child {
            let child = std::process::Command::new(program)
                .args(args)
                .spawn()
                .unwrap();
            // En Linux, recién lanzado, `/proc/<pid>/cmdline` sale vacío un instante (~1 ms): se espera a que se llene.
            #[cfg(target_os = "linux")]
            for _ in 0..1000 {
                let cmdline = std::fs::read(format!("/proc/{}/cmdline", child.id()));
                if cmdline.is_ok_and(|c| !c.is_empty()) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Child(child)
        }

        fn pid(&self) -> i32 {
            self.0.id() as i32
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn the_args_of_a_process_are_read() {
        let child = Child::run("sleep", &["30"]);
        assert_eq!(
            process_args(child.pid()),
            Some(vec!["sleep".to_owned(), "30".to_owned()])
        );
        // Un argumento vacío o con espacios llega tal cual.
        // `; :` evita que `sh` se cambie por `sleep` y pierda sus argumentos.
        let child = Child::run("sh", &["-c", "sleep 30; :", "", "a b"]);
        assert_eq!(
            process_args(child.pid()),
            Some(
                ["sh", "-c", "sleep 30; :", "", "a b"]
                    .map(String::from)
                    .to_vec()
            )
        );
        assert_eq!(process_args(0x7fff_fff0), None);
    }

    #[test]
    fn a_command_line_too_long_is_not_read() {
        // 64 argumentos sí; 65 no.
        let mut args = vec!["-c", "sleep 30; :"];
        args.extend(["x"; 61]);
        let child = Child::run("sh", &args);
        assert_eq!(process_args(child.pid()).map(|a| a.len()), Some(64));
        args.push("x");
        let child = Child::run("sh", &args);
        assert_eq!(process_args(child.pid()), None);
        // Más de 4 KiB en total, tampoco.
        let long = "x".repeat(4096);
        let child = Child::run("sh", &["-c", "sleep 30; :", &long]);
        assert_eq!(process_args(child.pid()), None);
    }

    #[test]
    fn missing_process_is_none() {
        // Un pid más grande que cualquier `pid_max` real.
        assert_eq!(process_name(i32::MAX), None);
        assert_eq!(process_cwd(i32::MAX), None);
    }
}
