//! La lista de proyectos conocidos: su nombre, su lema, su cara, su grabado y su lado, y cuándo se usó cada uno. Se
//! guarda en `<estado>/proyectos.json`.
//!
//! La guardan las dos instancias de la app, a diferencia de `ventana.json`: una segunda Tsuba (local) también conoce
//! proyectos, y si las dos escriben gana la última. Ni leer ni escribir pasan por el hilo de la interfaz: se lee junto
//! con `Session::connect` (`App::connect`) y se escribe en el hilo de `Guardador`, un segundo después del cambio, o ya
//! al salir.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};

use crate::app::App;
use crate::grabados::{Grabado, por_nombre};
use crate::lados::LadoId;
use crate::mesa::Mesa;
use crate::proyecto::{ProyectoId, nombre_por_omision};

/// La versión del archivo: otra se ignora.
pub const VERSION: u32 = 1;
/// El archivo, en la carpeta de estado.
pub const FILE: &str = "proyectos.json";
/// Cuánto espera un cambio antes de escribirse, como el acomodo: una ráfaga de cambios se escribe una vez.
const DELAY: Duration = Duration::from_secs(1);

/// La cara que eligió la persona. Sin elección: la imagen del repo y, si no hay, el kanji.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cara {
    Repo,
    Kanji(char),
    Imagen(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lema {
    pub kanji: Option<char>,
    pub frase: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proyecto {
    pub id: ProyectoId,
    /// El nombre que eligió la persona; sin él, `nombre_por_omision`.
    pub nombre: Option<String>,
    /// «dueño/repo» de github.com, el último que se leyó.
    pub origin: Option<String>,
    pub lema: Option<Lema>,
    pub cara: Option<Cara>,
    /// La última vez que se abrió una pestaña en él, en segundos unix.
    pub usado: u64,
    /// Sus pestañas de la última vez (`mesa.rs`). Un archivo del plan 6a no la trae.
    #[serde(default)]
    pub mesa: Option<Mesa>,
    /// El grabado de su panel (`grabados.rs`); `None` es «Automático», el de su nombre. Un archivo del plan 6b no lo
    /// trae, y uno que esta versión no conoce se lee como `None` (`grabado_o_nada`).
    #[serde(default, deserialize_with = "grabado_o_nada")]
    pub grabado: Option<Grabado>,
    /// El lado de sus terminales (`lados.rs`); `None` es el de por omisión. Un archivo de antes de «Lados» no lo trae,
    /// y uno que no se entiende se lee como `None` (`lado_o_nada`).
    #[serde(default, deserialize_with = "lado_o_nada")]
    pub lado: Option<LadoId>,
}

/// El grabado de un proyecto, tal como venga: uno que esta versión no conoce (de una más nueva) o que no es un texto
/// se lee como `None`, «Automático». Si fallara, `leer` tiraría el archivo entero y la lista quedaría vacía.
fn grabado_o_nada<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Grabado>, D::Error> {
    let valor = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(valor).ok())
}

/// El lado de un proyecto, tal como venga: uno que no es un texto se lee como `None`, el de por omisión, por la misma
/// razón que `grabado_o_nada`.
fn lado_o_nada<'de, D: Deserializer<'de>>(d: D) -> Result<Option<LadoId>, D::Error> {
    let valor = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(valor).ok())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proyectos {
    pub version: u32,
    pub todos: Vec<Proyecto>,
}

/// Vacía y de esta versión: lo que se guarde de ella se vuelve a leer.
impl Default for Proyectos {
    fn default() -> Proyectos {
        Proyectos {
            version: VERSION,
            todos: Vec::new(),
        }
    }
}

impl Proyectos {
    fn buscar(&self, id: &ProyectoId) -> Option<&Proyecto> {
        self.todos.iter().find(|p| &p.id == id)
    }

    /// El nombre elegido o, sin él, `nombre_por_omision` con el último `origin` que se leyó.
    pub fn nombre(&self, id: &ProyectoId) -> String {
        let proyecto = self.buscar(id);
        match proyecto.and_then(|p| p.nombre.clone()) {
            Some(nombre) => nombre,
            None => nombre_por_omision(id, proyecto.and_then(|p| p.origin.as_deref())),
        }
    }

    /// Si `id` está en github.com: tiene `origin` (`ubicar_con_origin` solo lo da de github.com).
    pub fn en_github(&self, id: &ProyectoId) -> bool {
        self.buscar(id).is_some_and(|p| p.origin.is_some())
    }

    /// El grabado de `id`: el elegido o, en «Automático», el de su nombre (`grabados::por_nombre`).
    pub fn grabado(&self, id: &ProyectoId) -> Grabado {
        self.buscar(id)
            .and_then(|p| p.grabado)
            .unwrap_or_else(|| por_nombre(&self.nombre(id)))
    }

    /// Se abrió una pestaña en `id`: lo agrega a la lista (`conocer`) y lo sube, con `ahora` (segundos unix).
    /// «Sueltas» no se guarda.
    pub fn tocar(&mut self, id: &ProyectoId, origin: Option<String>, ahora: u64) {
        self.conocer(id, origin);
        if let Some(p) = self.todos.iter_mut().find(|p| &p.id == id) {
            p.usado = ahora;
        }
    }

    /// Se supo de `id` sin usarlo, como al rehacer la sesión (Ruling R18): su `origin` se pone al día y su `usado` no
    /// cambia; si no estaba en la lista, entra con `usado` en 0. Un `origin` que no se pudo leer (`None`) no borra el
    /// que ya se conocía. «Sueltas» no se guarda.
    pub fn conocer(&mut self, id: &ProyectoId, origin: Option<String>) {
        if *id == ProyectoId::Sueltas {
            return;
        }
        match self.todos.iter_mut().find(|p| &p.id == id) {
            Some(p) => {
                if origin.is_some() {
                    p.origin = origin;
                }
            }
            None => self.todos.push(Proyecto {
                id: id.clone(),
                nombre: None,
                origin,
                lema: None,
                cara: None,
                usado: 0,
                mesa: None,
                grabado: None,
                lado: None,
            }),
        }
    }

    /// Todos, del usado más recientemente al más viejo. También los que ya no están en el disco: el cajón los atenúa.
    pub fn recientes(&self) -> Vec<&Proyecto> {
        let mut todos: Vec<&Proyecto> = self.todos.iter().collect();
        todos.sort_by_key(|p| std::cmp::Reverse(p.usado));
        todos
    }

    /// Lo que se elige en la hoja «Nombre y cara». Un nombre vacío vuelve al de por omisión. Un proyecto que no estaba
    /// en la lista entra con `usado` en 0. «Sueltas» no se guarda.
    pub fn cambiar(
        &mut self,
        id: &ProyectoId,
        nombre: Option<String>,
        lema: Option<Lema>,
        cara: Option<Cara>,
        grabado: Option<Grabado>,
        lado: Option<LadoId>,
    ) {
        if *id == ProyectoId::Sueltas {
            return;
        }
        let nombre = nombre
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty());
        self.conocer(id, None);
        if let Some(p) = self.todos.iter_mut().find(|p| &p.id == id) {
            p.nombre = nombre;
            p.lema = lema;
            p.cara = cara;
            p.grabado = grabado;
            p.lado = lado;
        }
    }

    /// El lado de `id`; `None` es el de por omisión.
    // Sin uso aún fuera de las pruebas: las tareas siguientes de «Lados» lo conectan.
    #[allow(dead_code)]
    pub fn lado(&self, id: &ProyectoId) -> Option<&LadoId> {
        self.buscar(id)?.lado.as_ref()
    }

    /// Cuántos proyectos tiene `lado`.
    // Sin uso aún fuera de las pruebas: las tareas siguientes de «Lados» lo conectan.
    #[allow(dead_code)]
    pub fn cuantos_en(&self, lado: &LadoId) -> usize {
        self.todos
            .iter()
            .filter(|p| p.lado.as_ref() == Some(lado))
            .count()
    }

    /// Se quitó `lado`: sus proyectos vuelven al de por omisión.
    // Sin uso aún fuera de las pruebas: las tareas siguientes de «Lados» lo conectan.
    #[allow(dead_code)]
    pub fn sacar_de(&mut self, lado: &LadoId) {
        for p in &mut self.todos {
            if p.lado.as_ref() == Some(lado) {
                p.lado = None;
            }
        }
    }

    /// Saca `id` de la lista, con todo lo que se guardó de él.
    pub fn quitar(&mut self, id: &ProyectoId) {
        self.todos.retain(|p| &p.id != id);
    }

    /// La Mesa de `id`, si se guardó.
    pub fn mesa(&self, id: &ProyectoId) -> Option<&Mesa> {
        self.buscar(id)?.mesa.as_ref()
    }

    /// Guarda la Mesa de `id`; si no estaba en la lista, entra con `usado` en 0. «Sueltas» no se guarda.
    pub fn poner_mesa(&mut self, id: &ProyectoId, mesa: Mesa) {
        self.conocer(id, None);
        if let Some(p) = self.todos.iter_mut().find(|p| &p.id == id) {
            p.mesa = Some(mesa);
        }
    }

    /// Junta encima de esta lista (la leída) la que la app ya tenía en memoria (Ruling R8): un proyecto que solo estaba
    /// en memoria entra; uno que está en las dos se queda con lo que memoria eligió (nombre, lema, cara, origin, Mesa,
    /// grabado, lado) y, lo que memoria no tiene, con lo del disco; `usado`, el mayor de los dos.
    fn juntar(&mut self, memoria: Proyectos) {
        for nuevo in memoria.todos {
            match self.todos.iter_mut().find(|p| p.id == nuevo.id) {
                Some(p) => {
                    p.nombre = nuevo.nombre.or(p.nombre.take());
                    p.origin = nuevo.origin.or(p.origin.take());
                    p.lema = nuevo.lema.or(p.lema.take());
                    p.cara = nuevo.cara.or(p.cara.take());
                    p.usado = p.usado.max(nuevo.usado);
                    p.mesa = nuevo.mesa.or(p.mesa.take());
                    p.grabado = nuevo.grabado.or(p.grabado.take());
                    p.lado = nuevo.lado.or(p.lado.take());
                }
                None => self.todos.push(nuevo),
            }
        }
    }
}

/// La lista de `<state>/proyectos.json`. Sin archivo, uno roto o de otra versión: vacía. Lee el disco: nunca en el
/// hilo de la interfaz.
pub fn leer(state: &Path) -> Proyectos {
    let path = state.join(FILE);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Proyectos::default(),
        Err(err) => {
            eprintln!("tsuba: no se pudo leer {}: {err}", path.display());
            return Proyectos::default();
        }
    };
    match serde_json::from_slice::<Proyectos>(&text) {
        Ok(mut lista) if lista.version == VERSION => {
            // Un archivo editado a mano: «Sueltas» no es de la lista.
            lista.todos.retain(|p| p.id != ProyectoId::Sueltas);
            lista
        }
        Ok(lista) => {
            eprintln!(
                "tsuba: {} es de la versión {} y no de la {VERSION}: se ignora",
                path.display(),
                lista.version
            );
            Proyectos::default()
        }
        Err(err) => {
            eprintln!(
                "tsuba: {} no se entiende ({err}): se ignora",
                path.display()
            );
            Proyectos::default()
        }
    }
}

/// Escribe junto con permisos 0600, lo baja al disco y luego renombra, como `acomodo`: quien lea nunca ve medio
/// archivo. La carpeta de estado se crea si falta: una app sin sesión puede ser la primera en escribir ahí.
///
/// Cada escritura usa su propio temporal (pid y cuenta): las dos instancias de la app escriben este archivo, y con un
/// temporal compartido una truncaría lo que la otra está por renombrar.
fn escribir(path: &Path, lista: &Proyectos) -> io::Result<()> {
    static CUENTA: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let n = CUENTA.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{n}.tmp", std::process::id()));
    let escrito = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(lista)?)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if escrito.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    escrito
}

enum Orden {
    /// La lista cambió: se escribe `DELAY` después del primer cambio que no se ha escrito.
    Luego(Proyectos),
    /// La app sale: se escribe ya, y el hilo termina.
    Ya(Proyectos),
}

/// El hilo que escribe `proyectos.json`, como `acomodo::Saver`. Al soltarlo, el hilo escribe lo que tenía pendiente y
/// termina.
pub struct Guardador {
    ordenes: Sender<Orden>,
    hecho: Receiver<()>,
}

impl Guardador {
    /// Escribe en `<state>/proyectos.json`.
    pub fn start(state: &Path) -> Guardador {
        let path = state.join(FILE);
        let (ordenes, rx) = mpsc::channel();
        let (hecho_tx, hecho) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("tsuba-proyectos".into())
            .spawn(move || guardar_en_hilo(&path, &rx, &hecho_tx));
        if let Err(err) = started {
            eprintln!("tsuba: la lista de proyectos no se guardará: {err}");
        }
        Guardador { ordenes, hecho }
    }

    pub fn guardar(&self, lista: Proyectos) {
        let _ = self.ordenes.send(Orden::Luego(lista));
    }

    /// Al salir: la última lista se escribe ya. No espera; lo que devuelve avisa cuando quedó escrita.
    pub fn terminar(self, lista: Proyectos) -> Receiver<()> {
        let _ = self.ordenes.send(Orden::Ya(lista));
        self.hecho
    }
}

fn guardar_en_hilo(path: &Path, ordenes: &Receiver<Orden>, hecho: &Sender<()>) {
    let write = |lista: &Proyectos| {
        if let Err(err) = escribir(path, lista) {
            eprintln!("tsuba: no se pudo guardar {}: {err}", path.display());
        }
    };
    let mut pendiente: Option<(Proyectos, Instant)> = None;
    loop {
        let orden = match &pendiente {
            Some((_, due)) => ordenes.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => ordenes.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match orden {
            Ok(Orden::Luego(lista)) => {
                let due = pendiente.map_or_else(|| Instant::now() + DELAY, |(_, due)| due);
                pendiente = Some((lista, due));
            }
            Ok(Orden::Ya(lista)) => {
                write(&lista);
                let _ = hecho.send(());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some((lista, _)) = pendiente.take() {
                    write(&lista);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                if let Some((lista, _)) = pendiente.take() {
                    write(&lista);
                }
                return;
            }
        }
    }
}

impl App {
    /// La lista que se leyó al conectarse: desde ahora es la de la app y se guarda. Antes no hay `Guardador`, así que
    /// nada pisa el archivo con una lista vacía. Lo que cambió en memoria antes de leerla se junta encima
    /// (`Proyectos::juntar`, Ruling R8) y, si había algo, se guarda.
    pub(crate) fn proyectos_leidos(&mut self, lista: Proyectos) {
        let antes = std::mem::replace(&mut self.proyectos, lista);
        if !antes.todos.is_empty() {
            self.proyectos.juntar(antes);
            self.proyectos_changed = true;
        }
        self.guardador = self.proyectos_dir.as_deref().map(Guardador::start);
    }

    /// Tras cada mensaje: si cambió la lista, va al hilo que la guarda. Sin `Guardador` (todavía no se lee) el cambio
    /// queda pendiente para cuando llegue.
    pub(crate) fn save_proyectos(&mut self) {
        if self.proyectos_changed
            && let Some(guardador) = &self.guardador
        {
            guardador.guardar(self.proyectos.clone());
            self.proyectos_changed = false;
        }
    }

    /// Al salir: la última lista va al hilo, que la escribe ya. `None` si todavía no se leía.
    pub(crate) fn finish_proyectos(&mut self) -> Option<Receiver<()>> {
        let guardador = self.guardador.take()?;
        Some(guardador.terminar(self.proyectos.clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::app::Message;
    use crate::app::tests::app;
    use crate::backend::Connected;
    use crate::backend::tests::{Fixture, eventually};

    /// Lo que se espera a que el hilo escriba: holgado, pero ninguna prueba lo espera si todo va bien.
    const WITHIN: Duration = Duration::from_secs(20);

    /// Una carpeta de estado temporal para una prueba.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tsuba-proyectos-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn repo(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from("/Users/ana/Sites").join(name))
    }

    #[test]
    fn the_list_round_trips() {
        let dir = scratch("ida-y-vuelta");
        let mut lista = Proyectos::default();
        lista.tocar(&repo("tsuba"), Some("ana/tsuba".into()), 100);
        lista.tocar(&repo("kiosko"), None, 200);
        lista.cambiar(
            &repo("tsuba"),
            Some("Tsuba".into()),
            Some(Lema {
                kanji: Some('鍔'),
                frase: "La guarda de la espada".into(),
            }),
            Some(Cara::Kanji('鍔')),
            None,
            None,
        );
        lista.cambiar(
            &repo("kiosko"),
            None,
            Some(Lema {
                kanji: None,
                frase: "Recibos".into(),
            }),
            Some(Cara::Imagen("/Users/ana/cara.png".into())),
            Some(Grabado::Quilon),
            None,
        );
        let hecho = Guardador::start(&dir).terminar(lista.clone());
        hecho.recv_timeout(WITHIN).unwrap();
        assert_eq!(leer(&dir), lista);
        let mode = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_without_grabado_reads() {
        // Un `proyectos.json` del plan 6b: versión 1, sin `grabado`.
        let dir = scratch("sin-grabado");
        let seis_b = r#"{"version":1,"todos":[{"id":{"Repo":"/Users/ana/Sites/tsuba"},"nombre":"Tsuba","origin":null,
            "lema":{"kanji":"鍔","frase":"la guarda"},"cara":{"Kanji":"鍔"},"usado":100,"mesa":null}]}"#;
        std::fs::write(dir.join(FILE), seis_b).unwrap();
        let leida = leer(&dir);
        assert_eq!(leida.version, 1);
        assert_eq!(leida.todos.len(), 1);
        let p = &leida.todos[0];
        assert_eq!(p.nombre.as_deref(), Some("Tsuba"));
        assert_eq!(p.cara, Some(Cara::Kanji('鍔')));
        assert_eq!(p.grabado, None);
        // Sin grabado elegido, el de su nombre.
        assert_eq!(leida.grabado(&repo("tsuba")), por_nombre("Tsuba"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_grabado_reads_as_automatic() {
        // Un `proyectos.json` de una versión más nueva, con un grabado que esta no conoce («kitsune») y otro que no es
        // un texto: los dos se leen como «Automático» y el resto del archivo llega entero.
        let dir = scratch("grabado-desconocido");
        let nuevo = r#"{"version":1,"todos":[{"id":{"Repo":"/Users/ana/Sites/tsuba"},"nombre":"Tsuba","origin":"ana/tsuba",
            "lema":{"kanji":"鍔","frase":"la guarda"},"cara":{"Kanji":"鍔"},"usado":100,"mesa":null,"grabado":"kitsune"},
            {"id":{"Repo":"/Users/ana/Sites/otro"},"nombre":null,"origin":null,"lema":null,"cara":null,"usado":50,
            "mesa":null,"grabado":7},
            {"id":{"Repo":"/Users/ana/Sites/kiosko"},"nombre":null,"origin":null,"lema":null,"cara":null,"usado":20,
            "mesa":null,"grabado":"menpo"}]}"#;
        std::fs::write(dir.join(FILE), nuevo).unwrap();
        let leida = leer(&dir);
        assert_eq!(leida.version, 1);
        assert_eq!(leida.todos.len(), 3);
        let p = &leida.todos[0];
        assert_eq!(p.grabado, None);
        assert_eq!(p.nombre.as_deref(), Some("Tsuba"));
        assert_eq!(p.origin.as_deref(), Some("ana/tsuba"));
        assert_eq!(p.cara, Some(Cara::Kanji('鍔')));
        assert_eq!(p.lema.as_ref().map(|l| l.frase.as_str()), Some("la guarda"));
        assert_eq!(p.usado, 100);
        assert_eq!(leida.todos[1].grabado, None);
        assert_eq!(leida.todos[1].usado, 50);
        // El que sí conoce, igual que siempre.
        assert_eq!(leida.todos[2].grabado, Some(Grabado::Menpo));
        // Sin grabado elegido, el de su nombre.
        assert_eq!(leida.grabado(&repo("tsuba")), por_nombre("Tsuba"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_ones_javier_made_read() {
        for (texto, g) in [
            (r#""estoico""#, Grabado::Estoico),
            (r#""hoplita""#, Grabado::Hoplita),
            (r#""oni""#, Grabado::Oni),
            (r#""ronin""#, Grabado::Ronin),
            (r#""kabuto""#, Grabado::Kabuto),
            (r#""taisho""#, Grabado::Taisho),
            (r#""cuernos""#, Grabado::Cuernos),
            (r#""katana""#, Grabado::Katana),
        ] {
            assert_eq!(serde_json::from_str::<Grabado>(texto).unwrap(), g);
        }
        // Un `proyectos.json` con uno de los nuevos lo trae elegido, no «Automático».
        let dir = scratch("grabado-nuevo");
        let con_hoplita = r#"{"version":1,"todos":[{"id":{"Repo":"/Users/ana/Sites/tsuba"},"nombre":"Tsuba",
            "origin":null,"lema":null,"cara":null,"usado":100,"mesa":null,"grabado":"hoplita"}]}"#;
        std::fs::write(dir.join(FILE), con_hoplita).unwrap();
        let leida = leer(&dir);
        assert_eq!(leida.todos.len(), 1);
        assert_eq!(leida.todos[0].grabado, Some(Grabado::Hoplita));
        assert_eq!(leida.grabado(&repo("tsuba")), Grabado::Hoplita);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn grabado_round_trips() {
        let dir = scratch("grabado");
        let mut lista = Proyectos::default();
        lista.tocar(&repo("tsuba"), None, 100);
        lista.cambiar(&repo("tsuba"), None, None, None, Some(Grabado::Menpo), None);
        assert_eq!(lista.grabado(&repo("tsuba")), Grabado::Menpo);
        let hecho = Guardador::start(&dir).terminar(lista.clone());
        hecho.recv_timeout(WITHIN).unwrap();
        let texto = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(texto.contains(r#""grabado":"menpo""#), "{texto}");
        assert!(texto.contains(r#""version":1"#), "{texto}");
        let leida = leer(&dir);
        assert_eq!(leida, lista);
        assert_eq!(leida.todos[0].grabado, Some(Grabado::Menpo));
        // «Automático» lo quita.
        lista.cambiar(&repo("tsuba"), None, None, None, None, None);
        assert_eq!(lista.todos[0].grabado, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn personal() -> LadoId {
        LadoId("personal".into())
    }

    #[test]
    fn a_project_without_lado_reads() {
        // Un `proyectos.json` de antes de «Lados»: sin `lado`, es el de por omisión.
        let dir = scratch("sin-lado");
        let antes = r#"{"version":1,"todos":[{"id":{"Repo":"/Users/ana/Sites/tsuba"},"nombre":"Tsuba","origin":null,
            "lema":null,"cara":null,"usado":100,"mesa":null,"grabado":"menpo"}]}"#;
        std::fs::write(dir.join(FILE), antes).unwrap();
        let leida = leer(&dir);
        assert_eq!(leida.todos.len(), 1);
        assert_eq!(leida.todos[0].lado, None);
        assert_eq!(leida.todos[0].grabado, Some(Grabado::Menpo));
        assert_eq!(leida.lado(&repo("tsuba")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_odd_lado_reads_as_default() {
        // Un `lado` que no es un texto se lee como el de por omisión, y el resto del archivo llega entero.
        let dir = scratch("lado-raro");
        let raro = r#"{"version":1,"todos":[{"id":{"Repo":"/Users/ana/Sites/tsuba"},"nombre":"Tsuba","origin":null,
            "lema":null,"cara":null,"usado":100,"mesa":null,"grabado":null,"lado":7},
            {"id":{"Repo":"/Users/ana/Sites/kiosko"},"nombre":null,"origin":null,"lema":null,"cara":null,"usado":20,
            "mesa":null,"lado":"personal"}]}"#;
        std::fs::write(dir.join(FILE), raro).unwrap();
        let leida = leer(&dir);
        assert_eq!(leida.todos.len(), 2);
        assert_eq!(leida.todos[0].lado, None);
        assert_eq!(leida.todos[0].nombre.as_deref(), Some("Tsuba"));
        assert_eq!(leida.todos[0].usado, 100);
        assert_eq!(leida.todos[1].lado, Some(personal()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lado_round_trips() {
        let dir = scratch("lado");
        let mut lista = Proyectos::default();
        lista.tocar(&repo("tsuba"), None, 100);
        lista.cambiar(&repo("tsuba"), None, None, None, None, Some(personal()));
        assert_eq!(lista.lado(&repo("tsuba")), Some(&personal()));
        let hecho = Guardador::start(&dir).terminar(lista.clone());
        hecho.recv_timeout(WITHIN).unwrap();
        let texto = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(texto.contains(r#""lado":"personal""#), "{texto}");
        let leida = leer(&dir);
        assert_eq!(leida, lista);
        assert_eq!(leida.lado(&repo("tsuba")), Some(&personal()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn going_back_to_default_clears_it() {
        let mut lista = Proyectos::default();
        lista.cambiar(&repo("tsuba"), None, None, None, None, Some(personal()));
        assert_eq!(lista.lado(&repo("tsuba")), Some(&personal()));
        lista.cambiar(&repo("tsuba"), None, None, None, None, None);
        assert_eq!(lista.lado(&repo("tsuba")), None);
    }

    #[test]
    fn removing_a_side_moves_its_projects() {
        let mut lista = Proyectos::default();
        let otro = LadoId("otro".into());
        lista.cambiar(&repo("a"), None, None, None, None, Some(personal()));
        lista.cambiar(&repo("b"), None, None, None, None, Some(personal()));
        lista.cambiar(&repo("c"), None, None, None, None, Some(otro.clone()));
        assert_eq!(lista.cuantos_en(&personal()), 2);
        lista.sacar_de(&personal());
        assert_eq!(lista.lado(&repo("a")), None);
        assert_eq!(lista.lado(&repo("b")), None);
        assert_eq!(lista.cuantos_en(&personal()), 0);
        // Los de otro lado no se mueven.
        assert_eq!(lista.lado(&repo("c")), Some(&otro));
        assert_eq!(lista.cuantos_en(&otro), 1);
    }

    #[test]
    fn sueltas_never_gets_a_side() {
        let mut lista = Proyectos::default();
        lista.cambiar(
            &ProyectoId::Sueltas,
            None,
            None,
            None,
            None,
            Some(personal()),
        );
        assert!(lista.todos.is_empty());
        assert_eq!(lista.lado(&ProyectoId::Sueltas), None);
        assert_eq!(lista.cuantos_en(&personal()), 0);
    }

    #[test]
    fn two_writers_never_leave_a_broken_list() {
        // Las dos instancias de la app escriben la misma lista, con tamaños distintos: quien lee siempre ve una de las
        // dos entera, nunca una mezcla, una vacía ni ninguna.
        let dir = scratch("dos");
        let path = dir.join(FILE);
        let mut corta = Proyectos::default();
        corta.tocar(&repo("a"), None, 1);
        let mut larga = corta.clone();
        for i in 0..200 {
            larga.tocar(&repo(&format!("proyecto-con-nombre-largo-{i}")), None, i);
        }
        escribir(&path, &corta).unwrap();
        // Un escritor que falla no entra en pánico: termina igual, y su error se ve al final.
        let escribiendo = AtomicU64::new(2);
        let errores = std::thread::scope(|s| {
            let escritores: Vec<_> = [&corta, &larga]
                .map(|lista| {
                    let (path, escribiendo) = (&path, &escribiendo);
                    s.spawn(move || {
                        let error = (0..100).find_map(|_| escribir(path, lista).err());
                        escribiendo.fetch_sub(1, Ordering::Relaxed);
                        error.map(|e| e.to_string())
                    })
                })
                .into();
            while escribiendo.load(Ordering::Relaxed) > 0 {
                let leida = leer(&dir);
                assert!(
                    leida == corta || leida == larga,
                    "{} proyectos",
                    leida.todos.len()
                );
            }
            escritores
                .into_iter()
                .filter_map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(errores.is_empty(), "{errores:?}");
        // Ningún temporal se queda atrás.
        let resto: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(resto, vec![FILE]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn touching_moves_to_the_front() {
        let mut lista = Proyectos::default();
        lista.tocar(&repo("a"), None, 100);
        lista.tocar(&repo("b"), None, 200);
        let ids = |l: &Proyectos| {
            l.recientes()
                .iter()
                .map(|p| p.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&lista), vec![repo("b"), repo("a")]);
        // Tocar «a» otra vez lo sube, sin repetirlo.
        lista.tocar(&repo("a"), None, 300);
        assert_eq!(ids(&lista), vec![repo("a"), repo("b")]);
        assert_eq!(lista.todos.len(), 2);
    }

    #[test]
    fn a_broken_list_is_empty() {
        let dir = scratch("rota");
        let file = dir.join(FILE);
        for garbage in [
            &b"\x00\xffno es json"[..],
            &br#"{"version":1,"todos":[{"id":"Otro","nombre":null}]}"#[..],
            &br#"{"version":2,"todos":[]}"#[..],
            &[b'['; 100_000][..],
        ] {
            std::fs::write(&file, garbage).unwrap();
            assert_eq!(leer(&dir), Proyectos::default());
        }
        assert_eq!(leer(&dir.join("no-hay")), Proyectos::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sueltas_is_never_saved() {
        let mut lista = Proyectos::default();
        lista.tocar(&ProyectoId::Sueltas, None, 100);
        lista.cambiar(
            &ProyectoId::Sueltas,
            Some("Mías".into()),
            None,
            None,
            None,
            None,
        );
        assert!(lista.todos.is_empty());
        assert_eq!(lista.nombre(&ProyectoId::Sueltas), "Sueltas");
        // Ni si un archivo editado a mano la trae.
        let dir = scratch("sueltas");
        let mut a_mano = Proyectos::default();
        a_mano.tocar(&repo("tsuba"), None, 100);
        a_mano.todos.push(Proyecto {
            id: ProyectoId::Sueltas,
            nombre: Some("Mías".into()),
            origin: None,
            lema: None,
            cara: None,
            usado: 200,
            mesa: None,
            grabado: None,
            lado: None,
        });
        std::fs::write(dir.join(FILE), serde_json::to_vec(&a_mano).unwrap()).unwrap();
        let leida = leer(&dir);
        assert_eq!(leida.todos.len(), 1);
        assert_eq!(leida.todos[0].id, repo("tsuba"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_chosen_name_wins() {
        let mut lista = Proyectos::default();
        let tsuba = repo("tsuba");
        // Nunca vista: el nombre de su carpeta.
        assert_eq!(lista.nombre(&tsuba), "tsuba");
        // Sin elección, su `origin`; un `origin` que no se pudo leer no lo borra.
        lista.tocar(&tsuba, Some("ana/tsuba".into()), 100);
        lista.tocar(&tsuba, None, 200);
        assert_eq!(lista.nombre(&tsuba), "ana/tsuba");
        lista.cambiar(&tsuba, Some("Tsuba".into()), None, None, None, None);
        assert_eq!(lista.nombre(&tsuba), "Tsuba");
        // Un nombre vacío vuelve al de por omisión.
        lista.cambiar(&tsuba, Some("  ".into()), None, None, None, None);
        assert_eq!(lista.nombre(&tsuba), "ana/tsuba");
    }

    #[test]
    fn both_apps_save_the_list() {
        let t = Fixture::new();
        // La app con sesión y una segunda Tsuba, a la que la sesión le dijo que ya hay otra.
        let busy = || {
            Err(tsuba_sesion::ConnectError::Busy(
                "Tsuba ya está abierta".into(),
            ))
        };
        for (name, connection) in [("con-sesion", Ok(t.session())), ("sin-sesion", busy())] {
            let dir = scratch(name);
            let mut guardada = Proyectos::default();
            guardada.tocar(&repo("kiosko"), Some("ana/kiosko".into()), 100);
            let mut app = app();
            app.proyectos_dir = Some(dir.clone());
            // Antes de leerla, un cambio no se escribe: pisaría la del disco.
            app.proyectos_changed = true;
            let _ = app.update(Message::BlinkTick);
            assert!(app.guardador.is_none());
            // La lista llega con el resultado de conectarse, haya sesión o no.
            let _ = app.update(Message::Connected(Connected::found(
                connection,
                None,
                Default::default(),
                Vec::new(),
                Some(guardada.clone()),
            )));
            assert_eq!(app.proyectos, guardada);
            // Un cambio se escribe en su hilo, un segundo después.
            app.proyectos.tocar(&repo("tsuba"), None, 200);
            app.proyectos_changed = true;
            let _ = app.update(Message::BlinkTick);
            assert!(eventually(|| leer(&dir) == app.proyectos), "{name}");
            // Al salir, lo último se escribe sin esperar el segundo: este cambio no se avisó.
            app.proyectos
                .cambiar(&repo("tsuba"), Some("Tsuba".into()), None, None, None, None);
            // `quit` espera a que quede escrita (hasta `SAVE_WAIT`): se ve en cuanto vuelve.
            let _ = app.quit();
            assert_eq!(leer(&dir).nombre(&repo("tsuba")), "Tsuba", "{name}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_change_before_loading_is_kept() {
        let dir = scratch("antes");
        let mut app = app();
        app.proyectos_dir = Some(dir.clone());
        // Antes de que llegue la lista: se toca «tsuba» (que el disco ya conoce, con nombre) y «nuevo».
        app.proyectos
            .tocar(&repo("tsuba"), Some("ana/tsuba".into()), 500);
        app.proyectos.tocar(&repo("nuevo"), None, 400);
        app.proyectos_changed = true;
        let _ = app.update(Message::BlinkTick);
        assert!(
            app.proyectos_changed,
            "sin `Guardador`, el cambio queda pendiente"
        );
        let mut guardada = Proyectos::default();
        guardada.tocar(&repo("tsuba"), None, 900);
        guardada.cambiar(
            &repo("tsuba"),
            Some("Tsuba".into()),
            None,
            Some(Cara::Kanji('鍔')),
            None,
            None,
        );
        guardada.tocar(&repo("kiosko"), None, 100);
        let busy = Err(tsuba_sesion::ConnectError::Busy(
            "Tsuba ya está abierta".into(),
        ));
        let _ = app.update(Message::Connected(Connected::found(
            busy,
            None,
            Default::default(),
            Vec::new(),
            Some(guardada),
        )));
        // Los tres están: lo del disco que memoria no tenía sigue, lo de memoria se suma, y `usado` es el mayor.
        let tsuba = app
            .proyectos
            .todos
            .iter()
            .find(|p| p.id == repo("tsuba"))
            .unwrap();
        assert_eq!(tsuba.nombre.as_deref(), Some("Tsuba"));
        assert_eq!(tsuba.cara, Some(Cara::Kanji('鍔')));
        assert_eq!(tsuba.origin.as_deref(), Some("ana/tsuba"));
        assert_eq!(tsuba.usado, 900);
        let ids: Vec<_> = app
            .proyectos
            .recientes()
            .iter()
            .map(|p| p.id.clone())
            .collect();
        assert_eq!(ids, vec![repo("tsuba"), repo("nuevo"), repo("kiosko")]);
        // Y se guarda sin otro aviso.
        assert!(eventually(|| leer(&dir) == app.proyectos));
        assert!(!app.proyectos_changed);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
