//! La medición de cuadros, solo para desarrollo: existe con la feature `medir` y corre con `TSUBA_MEDIR`.
//!
//! `TSUBA_MEDIR=40:4` abre 40 pestañas, las 4 últimas con `yes`, y deja activa la primera (sin carga). La app
//! redibuja sin parar mientras mide, y cada 5 s agrega una línea a `$TSUBA_MEDIR_CSV` (por omisión
//! `./medir.csv`). La estadística es la de la fase 0 (`spike/src/frames.rs`, en el historial de git).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tsuba_term::timers::{PUMP_TIMES, SYNC_TIMES, Samples};

use crate::grid::PaneId;

/// Lo que tarda el `prepare` de la rejilla.
pub static DRAW_TIMES: Samples = Samples::new();

const WINDOW: Duration = Duration::from_secs(5);
/// Con vsync el p50 es el periodo: un intervalo de más de 1.5 periodos es un cuadro perdido.
const MISSED_FACTOR: f32 = 1.5;
const DEFAULT_CSV: &str = "medir.csv";
const CSV_HEADER: &str =
    "unix_ts,p50,p95,p99,frames,missed,active_loaded,pump_p95,sync_p95,draw_p95";

/// `"40:4"`: 40 pestañas, 4 con `yes`. Al menos una pestaña, y no más con carga que pestañas.
pub fn parse(spec: &str) -> Option<(usize, usize)> {
    let (tabs, loaded) = spec.split_once(':')?;
    let (tabs, loaded) = (tabs.parse().ok()?, loaded.parse().ok()?);
    (tabs > 0 && loaded <= tabs).then_some((tabs, loaded))
}

/// El percentil `p` de `sorted` por rango más cercano: rango = ⌈p·n/100⌉, en enteros para que el redondeo de
/// f32 no lo mueva de lugar. Sin muestras da cero.
fn nearest_rank(sorted: &[f32], p: usize) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[(p * sorted.len()).div_ceil(100).max(1) - 1]
}

/// El p95 en ms de unas muestras sin ordenar.
fn p95_of(mut samples: Vec<f32>) -> f32 {
    samples.sort_by(f32::total_cmp);
    nearest_rank(&samples, 95)
}

/// Intervalos entre cuadros, en ms, desde el primero de la ventana.
#[derive(Default)]
struct FrameStats {
    samples: Vec<f32>,
    since: Option<Instant>,
}

impl FrameStats {
    fn push(&mut self, dt: Duration) {
        self.since.get_or_insert_with(Instant::now);
        self.samples.push(dt.as_secs_f32() * 1000.0);
    }

    /// Ya pasaron 5 s desde el primer intervalo de la ventana.
    fn due(&self) -> bool {
        self.since.is_some_and(|t| t.elapsed() >= WINDOW)
    }

    /// Fracción (0..1) de intervalos mayores que `factor` × p50.
    fn missed_share(&self, factor: f32) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let mut s = self.samples.clone();
        s.sort_by(f32::total_cmp);
        let limit = factor * nearest_rank(&s, 50);
        s.iter().filter(|&&ms| ms > limit).count() as f32 / s.len() as f32
    }

    /// p50, p95 y p99 en ms; empieza otra ventana.
    fn take(&mut self) -> (f32, f32, f32) {
        let mut s = std::mem::take(&mut self.samples);
        self.since = None;
        s.sort_by(f32::total_cmp);
        (
            nearest_rank(&s, 50),
            nearest_rank(&s, 95),
            nearest_rank(&s, 99),
        )
    }
}

/// Una línea del CSV.
#[derive(Default)]
struct Report {
    unix_ts: u64,
    p50: f32,
    p95: f32,
    p99: f32,
    frames: usize,
    missed: f32,
    active_loaded: bool,
    pump_p95: f32,
    sync_p95: f32,
    draw_p95: f32,
}

impl Report {
    /// En el orden de `CSV_HEADER`, con su salto de línea.
    fn csv(&self) -> String {
        format!(
            "{},{:.2},{:.2},{:.2},{},{:.4},{},{:.2},{:.2},{:.2}\n",
            self.unix_ts,
            self.p50,
            self.p95,
            self.p99,
            self.frames,
            self.missed,
            u8::from(self.active_loaded),
            self.pump_p95,
            self.sync_p95,
            self.draw_p95
        )
    }
}

/// La medición en curso.
pub struct Bench {
    /// Pestañas y cuántas de ellas con `yes`.
    pub spec: (usize, usize),
    /// Los paneles que corren `yes`.
    pub loaded: Vec<PaneId>,
    csv: PathBuf,
    stats: FrameStats,
    last: Option<Instant>,
    /// Si la pestaña activa corría `yes` en esta ventana.
    window_loaded: Option<bool>,
}

impl Bench {
    /// Con `TSUBA_MEDIR` mide; sin ella, o si no se entiende, no.
    pub fn from_env() -> Option<Bench> {
        let raw = std::env::var("TSUBA_MEDIR").ok()?;
        let Some(spec) = parse(&raw) else {
            eprintln!(
                "tsuba: TSUBA_MEDIR={raw} no se entiende: va pestañas:con_yes, como 40:4 · no mido"
            );
            return None;
        };
        let csv =
            std::env::var_os("TSUBA_MEDIR_CSV").map_or_else(|| DEFAULT_CSV.into(), PathBuf::from);
        eprintln!(
            "tsuba: midiendo {} pestañas, {} con yes · {}",
            spec.0,
            spec.1,
            csv.display()
        );
        Some(Bench {
            spec,
            loaded: Vec::new(),
            csv,
            stats: FrameStats::default(),
            last: None,
            window_loaded: None,
        })
    }

    /// Un cuadro se dibujó en `at`. Si la pestaña activa pasó de tener carga a no tenerla, o al revés, la
    /// ventana empieza de nuevo: cada línea del CSV es de un solo caso.
    pub fn frame(&mut self, at: Instant, active_loaded: bool) {
        if self.window_loaded != Some(active_loaded) {
            self.window_loaded = Some(active_loaded);
            self.stats = FrameStats::default();
            self.last = Some(at);
            for timer in [&PUMP_TIMES, &SYNC_TIMES, &DRAW_TIMES] {
                timer.take();
            }
            return;
        }
        if let Some(last) = self.last {
            self.stats.push(at.saturating_duration_since(last));
        }
        self.last = Some(at);
        if self.stats.due() {
            self.report(active_loaded);
        }
    }

    /// Escribe la ventana a stderr y al CSV.
    fn report(&mut self, active_loaded: bool) {
        let frames = self.stats.samples.len();
        let missed = self.stats.missed_share(MISSED_FACTOR);
        let (p50, p95, p99) = self.stats.take();
        let report = Report {
            unix_ts: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            p50,
            p95,
            p99,
            frames,
            missed,
            active_loaded,
            pump_p95: p95_of(PUMP_TIMES.take()),
            sync_p95: p95_of(SYNC_TIMES.take()),
            draw_p95: p95_of(DRAW_TIMES.take()),
        };
        eprintln!(
            "medir frames={frames} p50={p50:.2} p95={p95:.2} p99={p99:.2} ms missed={:.1}% carga_activa={} \
             pump_p95={:.2} sync_p95={:.2} draw_p95={:.2} ms",
            missed * 100.0,
            u8::from(active_loaded),
            report.pump_p95,
            report.sync_p95,
            report.draw_p95
        );
        if let Err(e) = append_csv(&self.csv, &report.csv()) {
            eprintln!("tsuba: no se pudo escribir {}: {e}", self.csv.display());
        }
    }
}

/// Agrega `line` a `path`; si el archivo está vacío o no existe, primero el encabezado.
fn append_csv(path: &Path, line: &str) -> std::io::Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    if f.metadata()?.len() == 0 {
        writeln!(f, "{CSV_HEADER}")?;
    }
    f.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_by_nearest_rank() {
        let mut s = FrameStats::default();
        for ms in 1..=100 {
            s.push(Duration::from_millis(ms));
        }
        let (p50, p95, p99) = s.take();
        assert_eq!((p50.round(), p95.round(), p99.round()), (50.0, 95.0, 99.0));
        assert!(
            s.samples.is_empty() && s.since.is_none(),
            "take empieza otra ventana"
        );
        assert_eq!(s.take(), (0.0, 0.0, 0.0), "sin muestras, ceros");

        // 3 de 100 intervalos pasan de 1.5 × p50 (16 ms → 24 ms).
        for _ in 0..97 {
            s.push(Duration::from_millis(16));
        }
        for _ in 0..3 {
            s.push(Duration::from_millis(40));
        }
        assert_eq!(s.missed_share(1.5), 0.03);
        assert_eq!(FrameStats::default().missed_share(1.5), 0.0);
    }

    #[test]
    fn parses_spec() {
        assert_eq!(parse("40:4"), Some((40, 4)));
        assert_eq!(parse("4:40"), None);
        assert_eq!(parse("40:0"), Some((40, 0)));
        assert_eq!(parse("4:4"), Some((4, 4)));
        for bad in [
            "", "40", "0:0", "40:", ":4", "40:4:1", "x:4", "-1:0", " 40:4",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn p95_of_unsorted_samples() {
        let samples: Vec<f32> = (1..=100).rev().map(|ms| ms as f32).collect();
        assert_eq!(p95_of(samples), 95.0);
        assert_eq!(p95_of(Vec::new()), 0.0);
    }

    #[test]
    fn csv_line_matches_header() {
        let report = Report {
            unix_ts: 1_700_000_000,
            p50: 16.666,
            p95: 17.0,
            p99: 33.3,
            frames: 300,
            missed: 0.0123,
            active_loaded: true,
            pump_p95: 1.0,
            sync_p95: 0.5,
            draw_p95: 2.25,
        };
        let line = report.csv();
        assert_eq!(
            line,
            "1700000000,16.67,17.00,33.30,300,0.0123,1,1.00,0.50,2.25\n"
        );
        assert_eq!(
            line.trim_end().split(',').count(),
            CSV_HEADER.split(',').count()
        );
        assert!(
            Report::default().csv().contains(",0,0.00,"),
            "sin carga es 0"
        );
    }
}
