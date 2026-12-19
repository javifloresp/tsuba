# Sesiones de Tsuba · protocolo, versión 2

Las terminales de Tsuba no viven en la app sino en **`tsuba-sesion`**, un proceso aparte que es dueño de los PTY y de
cada `Vt`. La app es su cliente por un socket Unix: le pide abrir paneles, le manda lo que se teclea y recibe la
pantalla y los eventos de cada uno. Cerrar la ventana o salir de Tsuba no mata ninguna terminal; al volver a abrirla, la
app se reconecta y todo sigue como se dejó.

Los tipos y el códec están en el crate `tsuba-sesion` (`crates/tsuba-sesion/src/proto.rs`).

**Las versiones:**

- **1**: la primera.
- **2**: agrega `SetPalette`, para que las terminales abiertas cambien de color con el tema. Subió porque un
  `tsuba-sesion` de la 1 no conoce ese mensaje: lo descartaría y sus terminales seguirían con los colores de antes, sin
  que la app se entere. Las terminales de uno de la 1 no pasan a la 2: la app lo dice al abrir (abajo, «Si las versiones
  no coinciden»).

## El socket y el pid

- **La carpeta de estado** es `$XDG_STATE_HOME/tsuba`, o `~/.local/state/tsuba` si la variable no está (un
  `XDG_STATE_HOME` relativo se ignora). En las builds de desarrollo (perfil `debug`) es `tsuba-dev` en lugar de
  `tsuba`, así una build de prueba no toca las terminales de la Tsuba de diario. La que vale es la de la app: al
  lanzar `tsuba-sesion` se la pasa con `--estado` (abajo, «Ciclo de vida»), así un `tsuba-sesion` de otra build que
  la app encuentre en `PATH` no se va a la carpeta de esa build.
- **El socket** es `<estado>/sesion-v2.sock`, con modo 0600 en una carpeta 0700. Lleva la versión del protocolo en el
  nombre: dos versiones de `tsuba-sesion` pueden correr a la vez sin pisarse.
- **El pid** de `tsuba-sesion` está en `<estado>/sesion-v2.pid`, y su registro en `<estado>/sesion.log`. Mientras corre,
  `tsuba-sesion` tiene un candado (`flock`) sobre el archivo del pid: así dos lanzados a la vez no se pisan el socket
  (abajo, «Ciclo de vida»).
- **El id de un panel** lo propone la app (`PaneN`, su `PaneId`) y `tsuba-sesion` lo acepta tal cual: solo hay una app
  conectada a la vez, así que no chocan. El `TSUBA_PANE` que ve el programa del panel es `<pid de tsuba-sesion>-<n>` y
  dura lo que dura la sesión. Mientras vive un `tsuba-sesion`, ningún `n` se repite, tampoco entre arranques de la app:
  su `Welcome` trae `next_pane`, uno más que el id más alto que aceptó (aunque ese panel ya se haya cerrado), y la app
  no reparte ids por debajo de él ni de los paneles que trae.

## Formato

Cada mensaje va enmarcado:

| Bytes | Qué |
|---|---|
| 4 | El largo de lo que sigue (tipo y cuerpo), un `u32` little-endian |
| 1 | El tipo del mensaje |
| el resto | El cuerpo |

- **El cuerpo va en JSON** (UTF-8, un objeto), salvo la pantalla (`Frame`), que va en binario, y `Detach` y `KillAll`,
  que no llevan cuerpo. Los campos `Option` van como `null`; las rutas, como texto (una ruta que no es UTF-8 va con
  `�` en lo que no se lee). Los campos que sobran se ignoran.
- **Los tipos que vienen de `tsuba-term`** (`Cmd`, `Event`, `GridSize`, `Palette`) van como los escribe serde: una
  variante sin datos es su nombre (`"Activate"`, `"Bell"`); una con datos, un objeto con su nombre como única clave
  (`{"Title":"vim"}`).
- **Lo que no se puede leer** (un tipo que no existe, un cuerpo cortado, JSON roto, un campo que falta, banderas que no
  existen, bytes de más) es `Bad::Malformed`; nunca hace caer a ninguno de los dos lados. Como el largo ya se leyó,
  `read_msg` deja el socket al inicio del mensaje siguiente: quien lo recibe puede descartarlo y seguir.
- **Si la conexión se cierra** entre un mensaje y otro, la lectura da `Bad::Io` (el otro lado se fue); a media
  mensaje, `Bad::Malformed`.
- **Todo `Bad::Io` cierra la conexión**, y después del saludo el socket no usa plazos de lectura: un `read_msg` que se
  corta a media lectura ya no sabe dónde empieza el mensaje siguiente. El único plazo es el del `Hello` (5 s, abajo),
  y vencerlo también cierra la conexión. `tsuba-sesion` descarta un mensaje de la app que da
  `Bad::Malformed` (lo anota en su registro) y sigue; uno que da `Bad::TooLong` cierra la conexión.

## Topes

| Qué | Tope |
|---|---|
| Un mensaje | 16 MiB de tipo y cuerpo (`MAX_MSG`). El largo se lee primero: uno mayor da `Bad::TooLong` sin leer el cuerpo ni reservar memoria para él, y se cierra la conexión. `write_msg` no escribe un mensaje que pase del tope: quien lo iba a mandar lo salta, lo anota en su registro y sigue. `tsuba-sesion` parte en mitades un `Events` que no cabe y solo tira (y anota) un evento que solo no cabe, como un `Copied` enorme; un `Welcome` que no cabe sí cierra la conexión |
| Una pantalla (`Frame`) | Filas con `y` menor que 1 024 (no más de 1 024 filas) de hasta 1 024 celdas (`FRAME_ROWS_MAX`, `FRAME_COLS_MAX`). Una mayor es `Bad::Malformed`: en memoria una fila o una celda pesa más que en el cable, y sin este tope 16 MiB de filas vacías ocuparían 134 MB al leerse |
| Clientes | Uno a la vez. A un segundo, `tsuba-sesion` le contesta `Busy` y cierra. Cada conexión se atiende en su hilo, así una que no saluda no detiene a las demás |
| El saludo | 5 s para que llegue el `Hello` de una conexión nueva; si no llega, se cierra |

## El saludo y la versión

1. La app se conecta y manda `Hello` con su versión del protocolo (`2`).
2. `tsuba-sesion` contesta con `Welcome` (su versión, su pid, cuánto estuvo sin app y sus paneles) o con `Busy` si ya
   hay otra app conectada. Lo decide después de leer el `Hello`; si el primer mensaje no es un `Hello`, o no llega en
   5 s, cierra. Si `tsuba-sesion` está terminando, cierra sin contestar: la app lo vuelve a lanzar.
3. Después cada lado manda lo que quiera, en cualquier orden. Un segundo `Hello` en la misma conexión se descarta (de
   otra versión, se anota en el registro).

**Lo que no cambia nunca entre versiones**, para que una app y un `tsuba-sesion` de versiones distintas se reconozcan:

- el marco: el largo en `u32` little-endian, el byte de tipo y el cuerpo;
- `Hello`: tipo `0x01`, cuerpo `{"version":N}`;
- `Welcome`: tipo `0x81`, un objeto JSON que trae siempre las claves `version`, `sesion_pid` y `panes` (una lista, un
  elemento por panel; a una app de otra versión, solo por cada panel vivo, abajo); lo demás puede cambiar, también
  `away_secs` y `next_pane`;
- `Busy`: tipo `0x82`, cuerpo `{"reason":"…"}`.

**Si las versiones no coinciden:**

- Leer un `Hello` o un `Welcome` de otra versión da `Bad::Version(N)`: el códec solo lee su `version` y no intenta
  entender el resto. La revisión vive ahí, en `decode`, así ningún lado puede seguir sin darse cuenta.
- `tsuba-sesion` que recibe un `Hello` de otra versión contesta con su propio `Welcome` (o con `Busy`, si ya hay una
  app conectada) y cierra la conexión sin atender nada más. En ese `Welcome`, `panes` trae **solo los paneles vivos**:
  los que salieron esperan a una app de su versión que los cierre, y esa quizá ya no venga. Ese `Welcome` no cambia
  nada más: los paneles siguen con su `news` y sus avisos para la app que sí se conecte.
- **Si no le queda ningún panel vivo ni hay app, termina** justo después de contestarlo (como en «Fin»: borra el
  socket y el pid), aunque guarde paneles salidos: así uno viejo cuyas terminales ya terminaron no queda para siempre
  tras una actualización. No lo hace antes de que haya venido una app (uno recién lanzado espera a la que lo lanzó) ni
  con `--primer-plano`.
- Estas dos reglas tampoco cambian entre versiones: son lo que la hoja de otra versión (abajo) promete.
- La app que recibe un `Welcome` de otra versión no se conecta. De ese `Welcome` le sirven las claves que no cambian:
  la versión, el pid (para cerrarlo) y cuántos paneles tiene (para decir «Hay 5 terminales de una versión anterior de
  Tsuba»). Para leerlas, un tipo propio que implemente `Wire` y lea solo esas claves (`Answer` en `client.rs`).

Como el socket lleva la versión en el nombre, una app solo habla con un `tsuba-sesion` de otra versión cuando lo busca
a propósito.

**Al abrir, la app busca otras versiones** (`otras_versiones` en `client.rs`), en el mismo hilo en que se conecta y
después de conectarse; lo que encuentra no cambia a qué sesión se conecta:

- Mira en la carpeta de estado los `sesion-v<N>.sock` y `sesion-v<N>.pid` con `N` distinto de su versión, y a cada
  socket le manda el `Hello` de su versión, con 1 s de plazo. El otro contesta su `Welcome` y cierra sin tomarla por su
  app (arriba). De ahí salen la versión, el pid y las terminales: los elementos de `panes`, que a otra versión solo
  cuentan los paneles vivos (de cada elemento no hay claves que no cambien). Si hay un `sesion-v<N>.pid` y no dice el
  mismo pid, ese no se cuenta.
- **Lo que quedó sin nadie detrás se borra sin preguntar:** un socket donde nadie escucha y, si su proceso ya no existe,
  su archivo del pid. Antes toma el candado de ese pid (`flock`, como el demonio): si lo tiene alguien, un
  `tsuba-sesion` de esa versión está arrancando o terminando y no se toca nada. Un socket que contesta, aunque conteste
  otra cosa (`Busy`), nunca se borra. Los archivos de su propia versión son de su demonio: la app no los toca.
- Si alguno tiene al menos una terminal, la app lo dice en una hoja como la de ⌘Q: «Hay 5 terminales de una versión
  anterior de Tsuba» («más nueva» si su versión es mayor). Si son varios, del más viejo. **«Cerrarlas y empezar»** le
  vuelve a preguntar su pid por el socket y, si es el mismo, le manda `SIGTERM` (lo cierra como dice «Fin»).
  **«Abrir sin ellas»**, o Esc, cierra la hoja: el otro sigue hasta que sus terminales terminan. Entonces termina
  la próxima vez que una app de otra versión lo busca (la siguiente vez que se abra Tsuba), sin hoja.

## De la app a `tsuba-sesion`

**`Hello`** · tipo `0x01`. El primer mensaje de la app.

```json
{"version":2}
```

**`Spawn`** · tipo `0x02`. Abrir un panel con ese id, tamaño y paleta. `cwd` y `program` pueden ser `null` (la shell
del usuario en su carpeta de inicio); `program` es `[programa, [argumentos]]`. `env` se suma al entorno del panel, sin
cambiar las variables que pone el panel (`TERM`, `COLORTERM`, `TERM_PROGRAM`, `TERM_PROGRAM_VERSION` y `TSUBA_PANE`).
Si no se puede abrir, o ya hay un panel con ese id, vuelve `SpawnFailed`.

```json
{"pane":3,"size":{"cols":80,"rows":24,"cell_w":9,"cell_h":18},"palette":{"fg":[205,196,186],"bg":[0,0,0],"cursor":[206,94,50],"cursor_text":[0,0,0],"selection_bg":[31,29,27],"selection_fg":[205,196,186],"ansi":[[26,25,23],[196,85,58],[140,154,110],[201,164,92],[125,147,168],[168,131,143],[132,163,156],[205,196,186],[128,122,115],[206,94,50],[163,176,131],[217,184,114],[150,170,189],[189,154,165],[155,184,177],[232,225,216]]},"cwd":"/Users/ana/Sites/tsuba","program":["claude",["--resume"]],"env":[["TSUBA_STATE_DIR","/Users/ana/.local/state/tsuba"]]}
```

**`Cmd`** · tipo `0x03`. Un `tsuba_term::Cmd` para el panel: lo tecleado (`Input`, en bytes), `Resize`, `Activate`
(el panel se ve: manda una pantalla completa y luego lo que cambie), `Deactivate`, el ratón, la rueda, pegar, copiar…

```json
{"pane":3,"cmd":{"Input":[108,115,13]}}
```

**`Close`** · tipo `0x04`. Cerrar el panel y colgar su programa. No tiene respuesta. Un `Cmd` o un `Close` para un panel
que no existe se ignora. Es también como la app dice que ya vio el `Exited` de un panel: hasta entonces,
`tsuba-sesion` lo guarda.

```json
{"pane":3}
```

**`Detach`** · tipo `0x05`. Sin cuerpo. La app se va y deja todo corriendo.

**`KillAll`** · tipo `0x06`. Sin cuerpo. Cuelga todos los paneles; vuelve un `Exited` por cada uno, con `code` `null`
si su programa seguía corriendo (lo colgó `tsuba-sesion`).

**`SetPalette`** · tipo `0x07`. Los colores por omisión de todos los paneles abiertos, se vean o no. No tiene respuesta:
cada panel que se ve manda en un `Frame` las filas con sus colores nuevos, también las ya escritas; uno oculto los trae
cuando se activa. No cambian los colores en RGB directo ni los que puso el programa (OSC 4, 10, 11 y 12), y la vista, la
selección y la pantalla alterna siguen como estaban. Un panel que ya tiene esa paleta no manda nada.

La app lo manda **al conectarse, siempre y antes que todo lo demás** (los paneles vivos traen la paleta con la que se
quedaron, y el tema pudo cambiar mientras no había app), y cada vez que cambia el tema. `tsuba-sesion` no la guarda: un
panel nuevo nace con la de su `Spawn`, que es la del tema en ese momento, y los mensajes se atienden en orden.

```json
{"palette":{"fg":[205,196,186],"bg":[0,0,0],"cursor":[206,94,50],"cursor_text":[0,0,0],"selection_bg":[31,29,27],"selection_fg":[205,196,186],"ansi":[[26,25,23],[196,85,58],[140,154,110],[201,164,92],[125,147,168],[168,131,143],[132,163,156],[205,196,186],[128,122,115],[206,94,50],[163,176,131],[217,184,114],[150,170,189],[189,154,165],[155,184,177],[232,225,216]]}}
```

## De `tsuba-sesion` a la app

**`Welcome`** · tipo `0x81`. El saludo de `tsuba-sesion`: su versión, su pid y cuántos segundos estuvo sin app
(`away_secs`, `0` si nunca se fue una). Un elemento de `panes` por panel: su título, la carpeta que avisó (`pwd`,
OSC 7), el programa en primer plano (`program`, `null` si es la shell), la carpeta de la shell según el sistema
(`cwd`), la línea de comando del programa en primer plano (`command`, la última que se leyó; `null` si es la shell),
`exited` si su programa salió y la app no lo ha cerrado (con su código), `news` si escribió algo mientras no había app
y `status`, el último `ProgramStatus` (OSC 7501) de cada id mientras corre el comando que lo mandó. Lo que pasa sin app,
y cuándo se va un estado, lo cuenta «Sin app», abajo.
`next_pane` es uno más que el id más alto que aceptó en un `Spawn` (`0` si ninguno), aunque ese panel ya se haya
cerrado: la app no reparte ids por debajo. Un `Welcome` sin `next_pane` se lee como `0`, y un panel sin `command`, con
`null`.

```json
{"version":2,"sesion_pid":4127,"away_secs":2520,"next_pane":8,"panes":[{"pane":3,"title":"claude","pwd":"/Users/ana/Sites/kiosko-api","program":"claude","cwd":"/Users/ana/Sites/kiosko-api","command":["claude","--resume"],"exited":null,"news":true,"status":[{"ProgramStatus":{"id":"s1","app":"claude-code","state":"blocked","kind":"permission","progress":40,"title":"Bash","message":"cargo test"}}]}]}
```

**`Busy`** · tipo `0x82`. Ya hay otra app conectada; `tsuba-sesion` cierra después de mandarlo.

```json
{"reason":"Tsuba ya está abierta"}
```

**`Frame`** · tipo `0x83`. Las filas que cambiaron de un panel, en binario (abajo).

**`Events`** · tipo `0x84`. Lo que avisó el terminal del panel, en orden: título, OSC 7, campana, portapapeles, estado
del programa (OSC 7501), avisos (OSC 9 y 777) y fin de comando (OSC 133).

```json
{"pane":3,"events":[{"Title":"vim"},"Bell",{"CommandEnd":{"exit":0}}]}
```

**`Where`** · tipo `0x85`. Cambió el programa en primer plano del panel o la carpeta de su shell (la del sistema, como
`cwd` en `Welcome`). `tsuba-sesion` los revisa una vez por segundo y solo manda lo que cambió; `program` es `null`
cuando la shell volvió al primer plano.

`command` es la línea de comando del programa en primer plano, el programa y sus argumentos como se lanzó, para que la
app pueda relanzarlo; `null` con la shell. Se lee solo cuando cambia `program`; si cambia solo la carpeta, va la misma.
Una de más de 64 argumentos o de más de 4 KiB no se lee y va `null`. Llegó sin subir la versión: un `Where` sin
`command` se lee con `null`.

```json
{"pane":3,"program":"cargo","cwd":"/Users/ana/Sites/tsuba","command":["cargo","test"]}
```

**`Exited`** · tipo `0x86`. El programa del panel salió, con su código si lo hay. `tsuba-sesion` guarda el panel salido
hasta que la app lo cierra (`Close`) o manda `KillAll`: si el `Exited` no llegó (la app se cayó mientras se escribía),
el `Welcome` siguiente trae el panel con su `exited` y la app lo cierra al verlo.

```json
{"pane":3,"code":0}
```

**`SpawnFailed`** · tipo `0x87`. No se pudo abrir el panel de un `Spawn`.

```json
{"pane":4,"why":"no existe la carpeta"}
```

## Sin app

Cuando la app se va (`Detach` o se cae el socket), `tsuba-sesion` manda `Focus(false)` y `Deactivate` a todos los
paneles: un programa que pidió saber del foco (modo 1004) se entera de que ya nadie lo ve, y dejan de hacer pantallas,
pero su `Vt` sigue leyendo y contestándole al programa. La app que vuelve le devuelve el foco al panel con foco.
Mientras tanto guarda, por panel:

- si el programa escribió algo (`news`); las pantallas no se guardan;
- el título, el OSC 7 y el último `ProgramStatus` de cada id (`ProgramStatusClear` borra ese id y los que cuelgan de
  él, `id/…`), que se guardan también con app, hasta que acaba su comando (abajo);
- los avisos (`Notify`, OSC 9 y 777), hasta 64; si llegan más se tiran los más viejos;
- si su programa salió, con su código.

**Los estados se van con su comando**, aunque el agente haya muerto sin limpiarlos. `tsuba-sesion` sabe que acabó por
cualquiera de dos señales, porque ninguna basta sola: el OSC 133;D, que muchas shells no mandan, o la shell que vuelve
al primer plano (`program` pasa a `null`), que se revisa cada segundo. Pasar de un programa a otro no cuenta: un agente
puede abrir un editor.

- **Con app** se borran todos los del panel. Una que se está conectando cuenta desde que su `Welcome` se escribió
  completo: si se cae antes, no vio nada.
- **Sin app** se borran los que no son «terminó» (`done`). Ese se guarda, para que la app que vuelve diga «Listo ·
  mientras no estabas», y se va cuando una app ya lo recibió en su `Welcome` o cuando empieza otro comando en ese panel
  (`program` deja de ser `null`).
- La revisión del primer plano y lo que escribe el panel llegan por hilos distintos. Un estado que llega cuando ya se
  había visto la shell se guarda, y la revisión siguiente, si sigue la shell, le aplica la misma regla: un «terminó»
  atrasado no se pierde, y un «trabajando» atrasado no se queda. Uno que llega todavía más tarde (más de 1 s después de
  que volvió la shell) se queda, y va en cada `Welcome`, hasta que acabe otro comando.
- Un agente vivo puede perder su estado, hasta que avise otra vez, si `program` pasa a `null` sin que haya acabado: en
  una tubería (`x | claude`) cuando `x` termina, porque el grupo toma su nombre de `x`, o al suspenderlo con Ctrl+Z. Es
  lo mismo que hace el plugin de agentes con la app conectada.

Al llegar una app, el `Welcome` lo trae todo. Detrás de él, un `Events` por cada panel con avisos guardados. Los avisos,
los «terminó» de comandos que ya acabaron y `news` se dan por entregados solo si el `Welcome` y esos `Events` se
escribieron completos; si la escritura falla, la app siguiente los vuelve a recibir. Los paneles que salieron siguen en
el `Welcome` hasta que la app los cierra. Ningún panel se activa solo: la app manda `SetPalette` y luego `Activate` a
los que se ven, y cada uno contesta con su pantalla completa, ya con los colores del tema.

Un aviso que llega **con** app conectada va directo en un `Events` y no se guarda: si la app se cae justo mientras se le
escribe, ese aviso se pierde (el protocolo no tiene acuses de recibo). Un `Exited` no se pierde así: ver `Close`.

## El acomodo de la ventana

La app (no `tsuba-sesion`) guarda las pestañas, sus divisiones, el panel con foco de cada una y sus nombres en
`<estado>/ventana.json`, y al reconectarse lo rehace con los paneles vivos del `Welcome`
(`crates/tsuba/src/acomodo.rs`). Solo lo guarda una app con sesión.

Desde la versión 2 guarda también el proyecto (`proyecto`) y la rama de worktree (`rama`) de cada pestaña, y el
proyecto de la fila (`proyecto_activo`). Una `ventana.json` de la versión 1 se sigue leyendo: cada pestaña toma el
proyecto y la rama de la carpeta de su panel con foco, ubicada en el hilo de la conexión. Otra versión se ignora.

- Lo escribe un hilo propio (`Saver`), un segundo después del primer cambio que no se ha escrito: una ráfaga de cambios
  se escribe una vez. Escribe a un `.tmp`, lo baja al disco y lo renombra: nadie lee medio archivo.
- **Al salir** el último acomodo y la última lista de proyectos (abajo) van cada uno a su hilo para escribirse ya, y el
  hilo de la interfaz espera a que los dos queden escritos, en un mismo plazo de 200 ms (`SAVE_WAIT`), a la par de los
  200 ms del `bye` de los plugins: salir no tarda más que antes. **Es la única excepción aceptada a «el hilo de la
  interfaz no toca el disco»** (Ruling R41), y cubre los dos archivos: no escribe él, pero espera al disco, porque la
  ventana ya se va y sin esperar el último cambio se perdería. Si se vence, la app sale igual y al volver se rehacen
  el acomodo y la lista anteriores.

## La lista de proyectos

Los proyectos conocidos van en `<estado>/proyectos.json`, versión 1 (`crates/tsuba/src/proyectos.rs`): por cada uno,
su id (la ruta de su checkout principal), el nombre y el lema que se le pusieron, su cara, el último `origin` de
github.com que se leyó y cuándo se abrió una pestaña en él por última vez. «Sueltas» no se guarda. Un archivo roto o
de otra versión se ignora y la lista empieza vacía.

A diferencia de `ventana.json`, la escriben las dos instancias de la app, también la que no tiene sesión: si las dos
escriben, gana la última. Se lee junto con la conexión y se escribe en un hilo propio (`Guardador`) un segundo después
del primer cambio, como el acomodo, y al salir con la espera de arriba. Cada escritura usa su propio temporal (pid y
una cuenta), con permisos 0600; lo baja al disco y lo renombra: con un temporal compartido, una instancia truncaría el
que la otra está por renombrar.

Cada proyecto lleva también su **Mesa** (`mesa`, opcional: un archivo del plan 6a no la trae y se lee igual; la versión
sigue en 1), escrita por `crates/tsuba/src/mesa.rs`: hasta 12 pestañas, cada una con lo que decía su ficha, su nombre,
su rama y su árbol de divisiones (el mismo formato que `ventana.json`) con la carpeta, el programa en primer plano y el
comando de cada panel. Se guarda al dejar el proyecto y al salir: lo de las pestañas abiertas se pone al día en su
lugar, lo de las que se cerraron se queda y las nuevas se suman al final. «Guardar como está», en el panel del
proyecto, la cambia por las pestañas de ahora. «Abrir la mesa» (y elegir en «Todos» del cajón un proyecto sin
pestañas) abre las que ya no viven con su comando escrito y sin Enter: nada se ejecuta solo.

## La pantalla en binario

Un `Frame` completo de 200×60, con texto y fondo en cada celda, pesa unos 126 KB así; en JSON pesaría 1,1 MB. Todo
va en little-endian; los largos y las cuentas, en LEB128 (siete bits por byte; el bit alto dice si sigue otro byte). Un
bit de bandera que no está en esta tabla es un error.

| Campo | Bytes | Qué |
|---|---|---|
| `pane` | 8 | `u64` |
| banderas | 1 | `1`: es completo (`full`, la app tira lo que tenía); `2`: trae cursor; `4`: trae imágenes de kitty después de las filas |
| cursor | 6 | Solo si trae: `x` y `y` (`u16`), estilo (`0` barra, `1` bloque, `2` subrayado, `3` hueco) y banderas (`1` parpadea, `2` sobre la segunda columna de un carácter ancho) |
| barra | 24 | `total`, `offset` y `len` del historial, en filas (`u64`) |
| filas | LEB128 | Cuántas siguen |

Cada fila:

| Campo | Bytes | Qué |
|---|---|---|
| `y` | 2 | `u16` |
| celdas | LEB128 | Cuántas siguen: las columnas del panel |

Cada celda:

| Campo | Bytes | Qué |
|---|---|---|
| banderas | 1 | Bits 0-1: ancho (`0` normal, `1` ancho, `2` la segunda columna de uno ancho, sin texto); `4`: trae fondo; `8`: seleccionada |
| atributos | 1 | `Attrs`: `1` negrita, `2` cursiva, `4` tenue, `8` subrayado, `16` doble subrayado, `32` tachado |
| `fg` | 3 | RGB, ya resuelto (inverso incluido) |
| `bg` | 3 | Solo si trae fondo; sin él es el fondo por omisión |
| texto | LEB128 + n | El cluster en UTF-8; vacío en celdas sin texto |

Si trae imágenes, después de las filas va su lista (`Frame::imagenes`): reemplaza la que tenía la app, y vacía quiere
decir que ya no se ve ninguna. Son las colocaciones del protocolo de kitty que se ven, a lo más 256. La bandera `4` se
agregó sin cambiar la versión: un `tsuba-sesion` de antes nunca la pone y la app nueva lee igual sus pantallas.

| Campo | Bytes | Qué |
|---|---|---|
| imágenes | LEB128 | Cuántas siguen |

Cada una:

| Campo | Bytes | Qué |
|---|---|---|
| generación | 8 | `u64`: la identifica; cambia si la imagen se vuelve a transmitir |
| ancho, alto | 8 | `u32`: de la imagen, en sus píxeles |
| ancho y alto en pantalla | 8 | `u32`: en px físicos |
| pedazo | 16 | `u32` x, y, ancho y alto: lo que se dibuja de la imagen |
| columna, fila, z | 12 | `i32`: la celda de arriba a la izquierda en la vista (la fila puede ser negativa) y la z (negativa: debajo del texto) |
| píxeles | 1 + n | `0`: la app ya los tiene, de un cuadro anterior; `1` y ancho × alto × 4 bytes de RGBA8 en sRGB. Van la primera vez que la app ve esa generación y en cada cuadro completo |

## Ciclo de vida

`tsuba-sesion` acepta dos argumentos, en cualquier orden; otro sale con 2:

- `--estado <carpeta>`: la carpeta de estado. La app siempre lo lanza así, con la suya (Ruling R38). Sin él, la
  calcula como arriba según su propia build (así lo corre systemd, o alguien a mano).
- `--primer-plano`: no se desprende ni termina solo (abajo, «Con systemd»).

Lo lanza la app cuando nadie contesta en el socket; también se puede dejar a systemd (abajo).

### Arranque

1. Toma la carpeta de estado de `--estado` o la calcula (arriba), y la crea con modo 0700; si ya existía, le pone
   0700.
2. **Si alguien contesta en el socket, sale con 0 sin tocar nada**: ya hay uno.
3. Toma el candado del archivo del pid (`flock`, sin esperar). Si otro `tsuba-sesion` lo tiene (está arrancando o
   terminando), sale con 0 sin tocar nada.
4. **Se desprende** de quien lo lanzó: `fork`; el hijo hace `setsid` (sesión propia, sin terminal), manda stdin y
   stdout a `/dev/null` y stderr al final de `<estado>/sesion.log`, y se va a `/` para no ocupar la carpeta de quien
   lo lanzó (un panel sin `cwd` nace igual en la carpeta de inicio de la persona).
5. Con el candado tomado, un socket que ya estaba no es de nadie: lo borra. Escucha en el socket, le pone modo 0600 y
   escribe su pid (el del hijo) en el archivo del pid.
6. Le avisa al proceso que se lanzó, que sale con 0. Si el hijo no llegó a escuchar en 10 s, el que se lanzó sale con 1
   y lo que pasó está en `sesion.log`.

**Cómo lo lanza la app (plan 5, tarea 4).** Fuera del hilo de la interfaz (`Session::connect` en
`crates/tsuba-sesion/src/client.rs`), con un plazo de 2 s para todo: conectarse al socket; si nadie contesta, correr
`tsuba-sesion --estado <su carpeta>` (junto al binario de la app o en `PATH`) y volver a conectarse cada 10 ms mientras
el que se lanzó no sale (tarda lo que tarda en escuchar). Un 0 no garantiza que ya escuche *este*: pudo ser otro que
estaba arrancando o terminando (pasos 2 y 3). Por eso la app reintenta conectarse hasta su plazo, y si una conexión se
cierra antes del `Welcome` (el demonio estaba terminando) vuelve a lanzarlo, solo cuando el anterior ya salió con 0;
uno que sale con error no se relanza. **Si tres lanzados seguidos salen con 0 y nadie contesta en el socket, ya no
lanza otro** y solo reintenta conectarse hasta el plazo: uno que mira otra carpeta saldría con 0 cada vez, y sin tope
serían cientos de procesos. Una conexión que se cierra antes del `Welcome` vuelve a contar desde cero (alguien
escuchaba y estaba terminando). Si se vence el plazo con el lanzado todavía corriendo, lo espera un hilo: nada queda
como zombi, y el demonio ya no es hijo de la app. Sin sesión, o con `Busy`, la app sigue con paneles locales y lo dice
en el pie.

**El entorno de los paneles es el del `tsuba-sesion`**, que hereda el de la app que lo lanzó primero. Las apps que se
abren después no lo cambian: un panel nuevo nace con ese entorno más el `env` de su `Spawn` (como en tmux). Para que
un cambio del entorno (un `PATH` nuevo) llegue a los paneles nuevos hay que cerrarlas todas (⌘Q, «Cerrarlas
todas»): sin paneles ni app, ese `tsuba-sesion` termina y la próxima app lanza otro.

### Atender

Cada conexión se atiende en su propio hilo, así el socket sigue aceptando mientras hay una app: a una segunda le
contesta `Busy` y la cierra. Una conexión que no saluda en 5 s se cierra. Lo que pasa en cada conexión lo explican «El
saludo y la versión» y «Sin app».

Una conexión que se cierra sin saludar (lo que hace quien solo pregunta si hay alguien) no es un error y no se anota en
el registro.

### Fin

- **Termina solo** cuando no le quedan paneles (ni vivos ni salidos sin cerrar) y no hay app. Al arrancar espera a la
  primera app hasta 10 s: antes de eso, o antes de que la primera app venga y se vaya, no termina por estar vacío. Lo
  revisa cada 250 ms y lo decide con el estado tomado, así ninguna app entra entre la revisión y el cierre.
- **Con `SIGTERM` o `SIGINT`**: cuelga todos los paneles como `KillAll` (SIGHUP y, al que no le hace caso, SIGKILL; la
  app conectada recibe los `Exited`), espera hasta 2 s a que sus programas terminen y deja de recibir apps. A la app
  tampoco la espera más de esos 2 s: si está detenida con el socket lleno, sus `Exited` se pierden y el demonio
  termina igual. Las señales llegan por un self-pipe: el manejador solo escribe un byte.
- En los dos casos borra el socket (primero: quien llegue ya no lo encuentra) y el pid, y sale con 0. El candado se
  suelta al salir.
- Si muere de otro modo (`SIGKILL`), al cerrarse los PTY los programas reciben SIGHUP; el socket y el pid se quedan, y
  el siguiente `tsuba-sesion` los reemplaza (pasos 3 y 5).

### Con systemd (Linux, opcional)

`contrib/tsuba-sesion.service` es un servicio de usuario (`Type=simple`) que corre `tsuba-sesion --primer-plano`. Con
`--primer-plano` no se desprende (systemd espera que el proceso que lanzó sea el servicio), no cambia stdin, stdout ni
stderr (van al journal) y **no termina solo**: su vida la maneja systemd. `SIGTERM` (`systemctl --user stop`) lo
cierra como arriba. Si la app no lo encuentra corriendo, lanza el suyo como siempre.

```sh
cp target/release/tsuba-sesion ~/.local/bin/
mkdir -p ~/.config/systemd/user
cp contrib/tsuba-sesion.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now tsuba-sesion
```
