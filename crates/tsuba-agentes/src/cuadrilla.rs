//! Los tokens de cada agente de un plan, leídos de su transcript: la sesión desde que Tsuba la vio (`Sesion::inicio`)
//! y cada subagente desde el principio del suyo. Cada línea se cuenta con la regla del consumo
//! (`consumo::tokens_de_linea`: sin lo leído del caché, un `message.id` una vez, `<synthetic>` no).
//!
//! **Cómo se lee.** Un transcript puede ser grande y seguir creciendo: de cada uno se guarda hasta dónde se leyó, y
//! cada vez se lee solo lo nuevo, a lo más `MAX_LECTURA` bytes; lo que falte, en la siguiente vuelta. Se cuenta hasta
//! el último `\n`: un renglón a medias espera a que se cierre. Uno de más de `MAX_LECTURA` no cabe en una lectura y
//! se salta entero. Un archivo más corto que lo leído es otro y se vuelve a leer desde el principio.
//!
//! El transcript de un subagente es la `agent_transcript_path` de su `SubagentStop`. Antes de eso, la ruta que da
//! Claude Code junto al de su sesión: `<transcript sin .jsonl>/subagents/agent-<id>.jsonl`, o una subcarpeta de
//! `subagents`, que es donde los busca el consumo.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::consumo::{DEPTH, tokens_de_linea, walk};
use crate::dentro::{Sesion, Subagente};
use crate::lineas::file_name;

/// Lo más que se lee de un transcript en una vuelta.
pub const MAX_LECTURA: u64 = 4 << 20;

/// Lo leído de cada transcript: hasta dónde, los ids vistos y la cuenta.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "la cuadrilla los cuenta desde la Task 7")
)]
pub struct Fichas {
    fichas: BTreeMap<PathBuf, Ficha>,
    tope: u64,
}

#[derive(Default)]
struct Ficha {
    /// Lo leído: justo después de un `\n`, o dentro del renglón que se salta.
    hasta: u64,
    /// Se salta un renglón de más del tope: lo que sigue hasta su `\n` no cuenta.
    saltando: bool,
    vistos: HashSet<String>,
    tokens: u64,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "la cuadrilla los cuenta desde la Task 7")
)]
impl Fichas {
    pub fn new() -> Fichas {
        Fichas {
            fichas: BTreeMap::new(),
            tope: MAX_LECTURA,
        }
    }

    #[cfg(test)]
    fn con_tope(tope: u64) -> Fichas {
        Fichas {
            tope,
            ..Fichas::new()
        }
    }

    /// Lee lo nuevo de `path` desde `desde` (o desde donde quedó), hasta el tope; no pasa de un renglón sin `\n`; uno
    /// más corto que lo leído es otro y se lee de nuevo. Los tokens contados.
    pub fn leer(&mut self, path: &Path, desde: u64) -> u64 {
        let tope = self.tope;
        let ficha = self
            .fichas
            .entry(path.to_path_buf())
            .or_insert_with(|| Ficha {
                hasta: desde,
                ..Ficha::default()
            });
        let Ok(mut f) = File::open(path) else {
            return ficha.tokens;
        };
        let largo = f.metadata().map_or(0, |m| m.len());
        if largo < ficha.hasta {
            *ficha = Ficha::default();
        }
        let mut leido = Vec::new();
        let pedazo = (largo - ficha.hasta).min(tope);
        if pedazo == 0
            || f.seek(SeekFrom::Start(ficha.hasta)).is_err()
            || f.take(pedazo).read_to_end(&mut leido).is_err()
        {
            return ficha.tokens;
        }
        let mut usado = 0;
        for renglon in leido.split_inclusive(|&b| b == b'\n') {
            let Some(linea) = renglon.strip_suffix(b"\n") else {
                break;
            };
            usado += renglon.len();
            if !std::mem::take(&mut ficha.saltando) {
                let n = tokens_de_linea(linea, &mut ficha.vistos);
                ficha.tokens = ficha.tokens.saturating_add(n);
            }
        }
        if usado == 0 && leido.len() as u64 == tope {
            usado = leido.len();
            ficha.saltando = true;
        }
        ficha.hasta += usado as u64;
        ficha.tokens
    }

    /// Los de cada sesión (desde su `inicio`) y de cada subagente; olvida los que ya no están.
    pub fn al_dia(&mut self, sesiones: &BTreeMap<String, Sesion>) -> BTreeMap<PathBuf, u64> {
        let mut cuentas = BTreeMap::new();
        for s in sesiones.values() {
            if let Some(t) = &s.transcript {
                let n = self.leer(t, s.inicio);
                cuentas.insert(t.clone(), n);
            }
            for sub in &s.subagentes {
                if let Some(t) = transcript_de(sub, s) {
                    let n = self.leer(&t, 0);
                    cuentas.insert(t, n);
                }
            }
        }
        self.fichas.retain(|path, _| cuentas.contains_key(path));
        cuentas
    }
}

/// El transcript de un subagente: el de su `SubagentStop`, o junto al de su sesión,
/// `<transcript sin .jsonl>/subagents/agent-<id>.jsonl` (o en una subcarpeta de `subagents`).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "la cuadrilla los cuenta desde la Task 7")
)]
pub fn transcript_de(sub: &Subagente, s: &Sesion) -> Option<PathBuf> {
    if let Some(t) = &sub.transcript {
        return Some(t.clone());
    }
    let id = file_name(&sub.id)?;
    let sesion = s.transcript.as_deref()?;
    if sesion.extension()? != "jsonl" {
        return None;
    }
    let carpeta = sesion.with_extension("").join("subagents");
    let nombre = format!("agent-{id}.jsonl");
    let ruta = carpeta.join(&nombre);
    if ruta.is_file() {
        return Some(ruta);
    }
    // En una subcarpeta; si no está en ninguna, todavía no se escribe y será la de arriba.
    let mut halladas = Vec::new();
    walk(&carpeta, DEPTH, &|n| n == nombre, &mut halladas);
    Some(halladas.into_iter().next().unwrap_or(ruta))
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    use super::*;
    use crate::dentro::tests::scratch;

    /// 100 + 20 + 1000 (lo leído del caché no cuenta).
    const L1: &str = r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":100,"output_tokens":20,"cache_creation_input_tokens":1000,"cache_read_input_tokens":5000}}}"#;
    /// 50 + 10.
    const L2: &str = r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-5-5","usage":{"input_tokens":50,"output_tokens":10}}}"#;
    /// 25 + 5.
    const L3: &str = r#"{"type":"assistant","message":{"id":"m3","model":"claude-opus-5-5","usage":{"input_tokens":25,"output_tokens":5}}}"#;
    /// 7.
    const L4: &str = r#"{"type":"assistant","message":{"id":"m4","model":"claude-opus-5-5","usage":{"output_tokens":7}}}"#;

    fn agregar(path: &Path, texto: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(texto.as_bytes()).unwrap();
    }

    fn renglones(lineas: &[&str]) -> String {
        lineas.iter().map(|l| format!("{l}\n")).collect()
    }

    #[test]
    fn tokens_are_read_from_where_they_were_left() {
        let dir = scratch("cuadrilla-donde");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1, L2]));
        let mut fichas = Fichas::new();
        assert_eq!(fichas.leer(&t, 0), 1180);
        assert_eq!(fichas.leer(&t, 0), 1180, "sin nada nuevo, la misma cuenta");
        agregar(&t, &renglones(&[L3]));
        assert_eq!(fichas.leer(&t, 0), 1210);
        // Un renglón a medias (sin su `\n`) no cuenta ni se pasa: se lee entero cuando se cierra.
        let (mitad, resto) = L4.split_at(30);
        agregar(&t, mitad);
        assert_eq!(fichas.leer(&t, 0), 1210);
        let largo = renglones(&[L1, L2, L3]).len() as u64;
        assert_eq!(fichas.fichas[&t].hasta, largo);
        agregar(&t, &format!("{resto}\n"));
        assert_eq!(fichas.leer(&t, 0), 1217);
    }

    #[test]
    fn a_long_transcript_is_read_in_steps() {
        let dir = scratch("cuadrilla-pasos");
        let t = dir.join("s-1.jsonl");
        let lineas: Vec<String> = (0..120)
            .map(|i| {
                format!(
                    r#"{{"type":"assistant","message":{{"id":"m{i}","model":"claude-opus-5-5","usage":{{"input_tokens":{i},"output_tokens":1}}}}}}"#
                )
            })
            .collect();
        let todo = lineas.iter().map(|l| format!("{l}\n")).collect::<String>();
        assert!(todo.len() > 10 << 10, "pesa {}", todo.len());
        agregar(&t, &todo);
        let total: u64 = (0..120).map(|i| i + 1).sum();
        let mut fichas = Fichas::con_tope(1024);
        let (mut antes, mut lecturas) = (0, 0);
        let cuenta = loop {
            let cuenta = fichas.leer(&t, 0);
            let hasta = fichas.fichas[&t].hasta;
            assert!(
                hasta - antes <= 1024,
                "una lectura avanzó {}",
                hasta - antes
            );
            if hasta == antes {
                break cuenta;
            }
            antes = hasta;
            lecturas += 1;
        };
        assert!(lecturas >= 10, "{lecturas} lecturas");
        assert_eq!(antes, todo.len() as u64);
        assert_eq!(cuenta, total);
    }

    #[test]
    fn a_line_longer_than_the_cap_is_skipped() {
        let dir = scratch("cuadrilla-enorme");
        let t = dir.join("s-1.jsonl");
        let enorme = format!(
            r#"{{"type":"assistant","message":{{"id":"mx","model":"claude-opus-5-5","usage":{{"input_tokens":999}}}},"relleno":"{}"}}"#,
            "x".repeat(3000)
        );
        agregar(&t, &renglones(&[L1, &enorme, L2]));
        let mut fichas = Fichas::con_tope(1024);
        let mut cuenta = 0;
        for _ in 0..10 {
            cuenta = fichas.leer(&t, 0);
        }
        assert_eq!(cuenta, 1180);
        assert_eq!(fichas.fichas[&t].hasta, fs::metadata(&t).unwrap().len());
    }

    #[test]
    fn a_shorter_file_starts_again() {
        let dir = scratch("cuadrilla-corto");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1, L2, L3]));
        let mut fichas = Fichas::new();
        assert_eq!(fichas.leer(&t, 0), 1210);
        // Otro archivo con el mismo nombre, más corto: su `m1` es otro y cuenta de nuevo.
        fs::write(&t, renglones(&[L1])).unwrap();
        assert_eq!(fichas.leer(&t, 0), 1120);
        assert_eq!(fichas.fichas[&t].hasta, renglones(&[L1]).len() as u64);
    }

    #[test]
    fn a_session_counts_from_where_tsuba_first_saw_it() {
        let dir = scratch("cuadrilla-inicio");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1, L2, L3]));
        let sub = dir.join("s-1/subagents/agent-a1.jsonl");
        agregar(&sub, &renglones(&[L1, L4]));
        let sesion = Sesion {
            transcript: Some(t.clone()),
            inicio: renglones(&[L1, L2]).len() as u64,
            subagentes: vec![Subagente {
                id: "a1".into(),
                ..Subagente::default()
            }],
            ..Sesion::nueva("s-1", 0)
        };
        let sesiones = BTreeMap::from([("s-1".to_string(), sesion)]);
        let mut fichas = Fichas::new();
        let cuentas = fichas.al_dia(&sesiones);
        assert_eq!(cuentas.get(&t), Some(&30), "solo la tercera");
        assert_eq!(
            cuentas.get(&sub),
            Some(&1127),
            "el subagente, desde el principio"
        );
        assert_eq!(cuentas.len(), 2);
    }

    #[test]
    fn the_ones_that_are_gone_are_forgotten() {
        let dir = scratch("cuadrilla-olvida");
        let t = dir.join("s-1.jsonl");
        agregar(&t, &renglones(&[L1]));
        let sesion = Sesion {
            transcript: Some(t.clone()),
            ..Sesion::nueva("s-1", 0)
        };
        let mut fichas = Fichas::new();
        let cuentas = fichas.al_dia(&BTreeMap::from([("s-1".to_string(), sesion)]));
        assert_eq!(cuentas.get(&t), Some(&1120));
        assert!(fichas.al_dia(&BTreeMap::new()).is_empty());
        assert!(fichas.fichas.is_empty());
    }

    #[test]
    fn the_subagent_transcript_is_found() {
        let sesion = Sesion {
            transcript: Some(PathBuf::from("/p/-r/s-1.jsonl")),
            ..Sesion::nueva("s-1", 0)
        };
        let mut sub = Subagente {
            id: "a1".into(),
            ..Subagente::default()
        };
        assert_eq!(
            transcript_de(&sub, &sesion).as_deref(),
            Some(Path::new("/p/-r/s-1/subagents/agent-a1.jsonl"))
        );
        // El de su `SubagentStop` gana.
        sub.transcript = Some(PathBuf::from("/p/-r/s-1/subagents/otro/agent-a1.jsonl"));
        assert_eq!(
            transcript_de(&sub, &sesion).as_deref(),
            Some(Path::new("/p/-r/s-1/subagents/otro/agent-a1.jsonl"))
        );
        // Un id que no sirve de nombre de archivo, o una sesión sin transcript, no dan ruta.
        let raro = Subagente {
            id: "../a1".into(),
            ..Subagente::default()
        };
        assert_eq!(transcript_de(&raro, &sesion), None);
        assert_eq!(
            transcript_de(&Subagente::default(), &Sesion::nueva("s-1", 0)),
            None
        );
    }

    #[test]
    fn a_subagent_in_a_subfolder_is_found() {
        let dir = scratch("cuadrilla-subcarpeta");
        let t = dir.join("s-1.jsonl");
        let dentro = dir.join("s-1/subagents/flujo/agent-a2.jsonl");
        agregar(&dentro, &renglones(&[L4]));
        let sesion = Sesion {
            transcript: Some(t),
            ..Sesion::nueva("s-1", 0)
        };
        let sub = Subagente {
            id: "a2".into(),
            ..Subagente::default()
        };
        assert_eq!(transcript_de(&sub, &sesion), Some(dentro));
    }
}
