# Plugins de Tsuba · protocolo, versión 1

Un plugin es un **proceso aparte** que habla con Tsuba por líneas JSON. La app le cuenta lo que pasa en cada panel y
el plugin le contesta con el estado de las fichas, los campos del pie y capas descritas, que la app dibuja con sus
propias animaciones (spec 4.2 y 4.3).

Los tipos y el códec están en el crate `tsuba-plugin` (`crates/tsuba-plugin/src/lib.rs`). Un plugin en Rust lo usa
tal cual; uno en otro lenguaje solo tiene que leer y escribir las líneas de este documento.

## Qué puede y qué no puede hacer un plugin

Puede:
- mostrar una marca de estado en la ficha de cada panel y campos en el pie;
- mostrar capas con botones y recibir un mensaje cuando se pulsa uno;
- pedirle a la app que abra una URL, la vista previa de un archivo o una pestaña nueva, que puede traer un texto
  escrito, sin Enter;
- llenar secciones del panel del proyecto, marcar sus worktrees y decirle a la app cómo relanzar el programa de un
  panel;
- llenar su sección de la ventana de ajustes y poner un texto en el portapapeles.

**No puede escribir en un panel que ya está abierto ni lanzar comandos en ninguno.** El protocolo no tiene ningún mensaje
para eso. `open_tab` solo deja un texto escrito en la pestaña nueva que abre, sin Enter y sin caracteres de control: si se
ejecuta o no, lo decide la persona. `relaunch` tampoco ejecuta nada, solo dice qué texto escribir, sin Enter, si la persona
relanza ese panel.

## Transporte

- La app arranca el plugin como proceso hijo, con stdin y stdout en tubos, en su propio grupo de procesos: al apagarlo
  se terminan también los procesos que abrió.
  - La app escribe en el **stdin** del plugin; el plugin escribe en su **stdout**. Si su stdin se cierra, la app se
    fue: el plugin debe salir.
  - El **stderr** del plugin va a su registro, `plugins/<nombre>.log` en la carpeta de estado de Tsuba (abajo, «La
    carpeta de estado»). El registro se vacía en cada arranque de la app; ahí también anota la app lo que descarta de
    ese plugin y sus mensajes `log`.
- **Un mensaje es una línea:** un objeto JSON en UTF-8 terminado en `\n` (también se acepta `\r\n`). Los saltos de
  línea dentro de un texto van escapados, como siempre en JSON.
- **El tipo del mensaje va en `"t"`.** Todos los nombres van en `snake_case`: los de `"t"` y los valores de
  `RunState`, `BlockedKind`, `Anchor`, `Tone`, `Slot` y `Load`.
- **Una línea que no se entiende se descarta**, se anota en el registro del plugin y la conversación sigue: JSON roto,
  un `"t"` que no existe o un campo que falta. Los campos que sobran se ignoran, y un `Tone` que la app no conoce se
  lee como `ink` (abajo, «Valores»).
- **Del otro lado, igual:** un plugin que recibe un `"t"` que no conoce debe ignorar la línea. La versión 1 crece con
  mensajes nuevos sin cambiar de número, y un plugin de antes no los conoce. `tsuba-agentes` ya lo hace.
- Un campo `Option` se puede mandar como `null`. Las rutas van como texto.

## Saludo y versión

1. La app manda primero `hello`, con la versión del protocolo (`1`), la carpeta de estado de Tsuba (abajo) y su idioma
   (`lang`). El plugin guarda ahí lo suyo, en una carpeta con su nombre: el plugin «agentes» usa `agentes/`.
2. El plugin contesta con su propio `hello`: la versión que habla, su nombre y los atajos que atiende.
3. **Si la versión no coincide, la app apaga el plugin** y lo avisa en el pie.
4. Si el plugin se reinició, tras su `hello` la app le vuelve a mandar un `pane_opened` por cada panel abierto y el
   `focus` del que tiene el foco. Un plugin puede recibir así un `pane_opened` de un panel que ya conocía.

## La carpeta de estado

Es `$XDG_STATE_HOME/tsuba`, o `~/.local/state/tsuba` si la variable no está o no es una ruta absoluta. En una build de
desarrollo de la app (perfil `debug`) es `tsuba-dev` en lugar de `tsuba`, así una build de prueba no toca lo de la
Tsuba de diario. Es la misma en el `hello`, en el socket de `tsuba-sesion` (`docs/sesiones.md`) y en el entorno de
cada panel:

- **`TSUBA_STATE_DIR`** la lleva cada panel. Un programa que corre en un panel y guarda algo para el plugin debe
  preferirla a calcular la carpeta: es la única forma de saber si el panel es de una build de desarrollo.
  `tsuba-agentes linea`, `pide`, `pregunta`, `contestada`, `dentro`, `inicio`, `avance`, `taisho` y `pagina` la usan si
  es una ruta absoluta.
- **Sin `TSUBA_STATE_DIR`** (fuera de un panel de Tsuba), `tsuba-agentes` calcula la carpeta con la regla de arriba y
  siempre `tsuba`, nunca `tsuba-dev`: es el binario que va dentro de la app, el de la Tsuba de diario. Como plugin, usa
  la del `hello`.
- **`TSUBA_AVISOS_ESPERAR`** también la lleva cada panel: el `[avisos] esperar` que usa la app, en segundos. Los hooks
  `pide` y `pregunta` esperan eso y 10 s más; sin ella, leen el de `tsuba.toml`.
- **Lo de Tsuba en cada panel.** La app calcula al arrancar dónde está `tsuba-agentes` y la carpeta `paneles/` de su
  build (`Tsuba.app/Contents/Resources/paneles`, o `paneles/` del repo para una build de `cargo` en `target/`), y le
  pone a cada panel `TSUBA_AGENTES` (la ruta de `tsuba-agentes`), `TSUBA_BIN` (su carpeta, con el `claude` mínimo) al
  frente del `PATH`, `TSUBA_PLUGIN` (el plugin `tsuba` de Claude Code) y ese plugin al frente de
  `CLAUDE_CODE_PLUGIN_DIRS`, sin quitar los que ya traía. Con zsh, además `ZDOTDIR` en `paneles/zsh`, cuyo `.zshenv`
  carga los archivos de la persona tal cual y vuelve a poner lo de Tsuba al frente antes de cada prompt. Sin `paneles/`,
  el panel solo lleva `TSUBA_AGENTES`, `TSUBA_BIN` y el `PATH`. Nada de esto se escribe fuera del entorno del panel.

## Qué plugins arrancan

Sin configuración, arrancan `tsuba-agentes` (el plugin «agentes») y `tsuba-github` (el plugin «github»): cada uno se
busca junto al binario de la app y luego en `PATH`. Si no está, la app sigue sin él, sin aviso en el pie; solo lo dice
en su log.

La lista se cambia en `~/.config/tsuba/tsuba.toml`. Un `command` sin `/` se busca igual que el de fábrica; si un plugin
de la lista no está, la app lo avisa en el pie. Una lista vacía no arranca ninguno. El nombre va en la ruta de su
registro: solo letras, números, `-` y `_`.

```toml
[plugins]
list = [
  { name = "agentes", command = "tsuba-agentes" },
  { name = "github", command = "/usr/local/bin/tsuba-github", args = ["--quiet"] },
]
```

## Topes

| Qué | Tope |
|---|---|
| Una línea | 1 MiB (`MAX_LINE`), sin contar el fin de línea. Una más larga se descarta |
| La cola de mensajes hacia un plugin | 1 024. Si se llena porque el plugin no lee, los nuevos se descartan y se anota en su registro |
| Reinicios | Un plugin que muere se reinicia hasta 3 veces por minuto; después queda apagado, con un aviso en el pie |
| Textos de OSC 7501, 9 y 777 | `title`, `message` y `body` llegan cortados a 256 caracteres, sin controles ni caracteres invisibles o de dirección |
| Al cerrar | La app manda `bye`, espera a lo más 200 ms y termina los que no salieron |

La app nunca espera a un plugin: lo que manda va a una cola y lo que recibe llega por un canal.

## Paneles, capas y botones

- **Un panel** se nombra con su `TSUBA_PANE` (`PaneRef`), la misma variable que encuentra en su entorno cualquier
  programa que corre en él. Es texto opaco que no se repite entre paneles. Hoy es `<pid>-<n>`:
  - con `tsuba-sesion` (`docs/sesiones.md`), `<pid de tsuba-sesion>-<n>`. Dura lo que la sesión: si la app se cierra y
    se vuelve a abrir, el mismo panel tiene el mismo `TSUBA_PANE`, y el plugin (que arranca de nuevo con la app)
    recibe un `pane_opened` con él. Mientras vive ese `tsuba-sesion`, un panel nuevo nunca recibe el `n` de uno que
    ya se cerró, tampoco en otro arranque de la app;
  - sin sesión, `<pid de la app>-<n>`. Si la conexión con `tsuba-sesion` se cae, los paneles que se abren después en la
    app siguen con el pid de la sesión: `n` sigue contando, así ningún id se repite.

  Entre un `tsuba-sesion` y el siguiente (o entre dos arranques sin sesión) el `<pid>` cambia, pero el sistema puede
  repetir un pid que ya se usó: un id de una sesión que ya terminó puede volver. No sirve como llave para siempre.
- **Lo que un panel dejó en disco antes de que arrancara el plugin no se lee.** `tsuba-agentes` ignora las capturas de
  la línea de estado de Claude Code escritas antes de su propio arranque: pudieron ser de un panel de otro arranque con
  el mismo id. Un Claude Code vivo vuelve a escribir la suya en segundos, así que su panel recupera el pie solo. Lo
  único que se toma de ellas es la sesión, para el `relaunch`, su `plan_card` y su `taisho_card`: al abrirse un panel (también los que la app vuelve a avisar al
  arrancar), la captura más nueva que trae ese id dice cómo retomar su conversación, porque un Claude Code quieto no
  escribe otra. El id lleva el pid de la sesión: salvo que el sistema repita un pid, solo coincide con capturas de la
  misma, y la app solo lo usa si en el panel corre Claude Code.
- **Una capa** se nombra con un id que elige el plugin (`LayerId`). Mandar otra `layer` con el mismo id la reemplaza.
- **Un botón** se nombra con un id que elige el plugin (`ButtonId`). Su clic vuelve en `clicked`, con la capa y el
  botón.
- **El id de capa `"footer"` está reservado.** Es el del pie: un clic en un campo `event` del pie llega como
  `clicked` con `layer: "footer"`. Un plugin no debe usar `"footer"` como id de sus capas.
- **Los ids que empiezan con `settings:` también.** Son los de las secciones de la ventana de ajustes: un clic en un
  botón del dossier de la sección `github` llega como `clicked` con `layer: "settings:github"`.
- **El id de capa `"taisho"` también.** Es el del tablero del taisho (`taisho_card`), que dibuja la app: elegir a quién se le
  pasa el mando llega como `clicked` con `layer: "taisho"` y el botón `relevo:<id del mando>:<a quién>`. A quién es `nuevo`,
  un agente nuevo, o el `id` de uno de `choices`.
- **El id de capa `"avisos"` también** (`AVISOS`). Es el de los avisos flotantes (`avisos`), que dibuja la app: un botón
  de un aviso llega como `clicked` con `layer: "avisos"` y el `id` de ese botón.
- **El id de capa `"vistazo"` también.** Es el de los vistazos del pie (`vistazos`), que dibuja la app: un renglón de un
  vistazo del plugin llega como `clicked` con `layer: "vistazo"` y el `button` de ese renglón.

## De la app al plugin

**`hello`.** El primer mensaje. `lang` es el idioma de la app, `"es"` o `"en"`: el plugin escribe sus textos en él.
Una app de antes de `lang` no lo manda, y entonces es `"es"`.

```json
{"t":"hello","version":1,"state_dir":"/Users/ana/.local/state/tsuba","lang":"es"}
```

**`pane_opened`.** Se abrió un panel. `cwd` puede ser `null`.

```json
{"t":"pane_opened","pane":"4127-3","cwd":"/Users/ana/Sites/tsuba"}
```

**`pane_closed`.** Se cerró un panel. Lo que el plugin mostraba de él se borra solo.

```json
{"t":"pane_closed","pane":"4127-3"}
```

**`cwd`.** Cambió la carpeta del panel.

```json
{"t":"cwd","pane":"4127-3","cwd":"/Users/ana/Sites/tsuba/docs"}
```

**`foreground`.** Cambió el programa en primer plano: el nombre corto del proceso que da el sistema (`proc_name` en la
Mac, `/proc/<pid>/comm` en Linux), que no siempre es el comando que se escribió. Claude Code, con su instalador
nativo, aparece como su versión: `~/.local/bin/claude` apunta a `~/.local/share/claude/versions/2.1.341` y el nombre es
`2.1.341` (verificado en la Mac con `ps -axo ucomm,comm` el 2026-12-10). `program` es `null` cuando la shell del panel
volvió al primer plano. Mientras haya un plugin encendido, la app lo revisa en cada panel una vez por segundo, fuera
del hilo de la interfaz, y cuando el panel avisa algo (título, OSC 7, 7501, 9 o 777, fin de un comando); solo lo manda
si cambió. Tras reiniciar un plugin, la app le vuelve a mandar el de cada panel que tenga uno.

```json
{"t":"foreground","pane":"4127-3","program":"codex"}
```

**`focus`.** Otro panel tomó el foco. Se repite con el mismo panel cuando la ventana lo recupera, y cuando su agente
termina con la persona viéndolo.

```json
{"t":"focus","pane":"4127-3"}
```

**`program_status`.** Un programa del panel avisó su estado por OSC 7501. Solo llega si hay un agente (Claude, Codex,
Antigravity, Gemini u OpenCode) en primer plano del panel y su `app` no nombra a otro agente. `app` es quién dice
mandarlo, como `"claude-code"`, y puede venir vacío; `id` es jerárquico, como `"build/test"`; `state` es un `RunState`,
`kind` un `BlockedKind`, y `progress` va de 0 a 100 o es `null`.

```json
{"t":"program_status","pane":"4127-3","id":"s1","app":"claude-code","state":"blocked","kind":"permission","progress":null,"title":"Bash","message":"cargo test"}
```

**`program_status_clear`.** El programa borró ese estado y los que cuelgan de él. Un `id` vacío los borra todos.

```json
{"t":"program_status_clear","pane":"4127-3","id":"s1"}
```

**`notify`.** Un aviso por OSC 9 (sin título) u OSC 777.

```json
{"t":"notify","pane":"4127-3","title":"Claude Code","body":"Listo"}
```

**`command_end`.** Terminó un comando (OSC 133;D). `exit` es `null` si el shell no mandó el código.

```json
{"t":"command_end","pane":"4127-3","exit":2}
```

**`shortcut`.** Se pulsó un atajo de la app: `"agent-panel"` (⌘J; `Ctrl+Shift+J` en Linux), `"usage"` (⌘⇧U;
`Ctrl+Shift+U` en Linux), `"github-prs"` (`Ctrl+Cmd+P`; `Ctrl+Alt+P` en Linux) o `"github-issues"` (`Ctrl+Cmd+I`;
`Ctrl+Alt+I` en Linux). Llega solo a los plugins que lo pusieron en los `shortcuts` de su `hello`.

```json
{"t":"shortcut","name":"agent-panel"}
```

**`clicked`.** Se pulsó un botón de una capa del plugin, un campo `event` del pie (`layer: "footer"`) o un botón del
dossier de una sección de ajustes que mandó el plugin (`layer: "settings:<id>"`), se eligió a alguien en el tablero del
taisho (`layer: "taisho"`), se pulsó un botón de un aviso (`layer: "avisos"`) o un renglón de un vistazo del plugin
(`layer: "vistazo"`).

```json
{"t":"clicked","layer":"agente","button":"si"}
{"t":"clicked","layer":"footer","button":"ev-1"}
{"t":"clicked","layer":"settings:github","button":"copiar"}
{"t":"clicked","layer":"taisho","button":"relevo:2026-12-12-kiosko:nuevo"}
{"t":"clicked","layer":"taisho","button":"relevo:2026-12-12-kiosko:00000000-0000-4000-8000-000000000002"}
{"t":"clicked","layer":"avisos","button":"permiso:si:7"}
```

**`layer_closed`.** La capa del plugin dejó de estar abierta sin que el plugin lo pidiera: la persona la cerró con Esc
o con un clic fuera, o se abrió otra capa encima (la paleta, una vista previa, la de otro plugin). Llega una vez por
cierre. No llega cuando la cierra un mensaje del mismo plugin: un `close_layer`, un `layer` que la reemplaza o un
`layer` con otro id que abre otra capa suya encima.

```json
{"t":"layer_closed","layer":"agente"}
```

**`project_opened`.** Se abrió el panel del proyecto de `root`. `dirs` son las carpetas donde vive: la raíz y sus
worktrees vivos. Es el momento de mandar sus `project_section`. `pinned` dice si el panel está fijado (un clic en la
cara o ⌘⇧G) y no solo asomado: mientras sigue fijado, la app vuelve a mandar `project_opened` cada 30 s con
`pinned: true`. Así un plugin puede ponerse al día más seguido mientras alguien lo mira, y volver a su ritmo cuando
deja de llegar. Se puede omitir: falta en una app de antes y vale `false`.

```json
{"t":"project_opened","root":"/Users/ana/Sites/tsuba","dirs":["/Users/ana/Sites/tsuba","/Users/ana/Sites/tsuba-panel"],"pinned":true}
```

**`settings_opened`.** La ventana de ajustes muestra la sección `id`: al abrirse la ventana, al elegir otra sección y,
con la ventana abierta, a un plugin que acaba de arrancar. Si la sección es `"agentes"`, también cada vez que la ventana
recibe el foco. Llega a todos los plugins; el de esa sección contesta con su `settings_section` fresca.

```json
{"t":"settings_opened","id":"github"}
```

**`typed`.** Lo que la persona escribió en el campo `field` de la capa `layer`, como el token de «Usar un token». Llega
solo al confirmarlo con Enter, nunca letra por letra, y solo al plugin de esa capa. En los ajustes, el botón con id
`"token"` de un dossier abre ese campo (además de llegar como `clicked`), y lo escrito llega con `field: "token"`.

```json
{"t":"typed","layer":"settings:github","field":"token","text":"ghp_ejemplo"}
```

**`vistazo`.** Se abrió el vistazo `id` del plugin, el que abre una pieza del pie de `pane` (ver `vistazos`). Llega
solo a ese plugin, cada vez que se abre. `dirs` son las carpetas del proyecto de la pestaña, como en `project_opened`
(la raíz y sus worktrees vivos), o ninguna. Es el momento de leer lo que cuesta leer y mandar sus `vistazos` frescos.

```json
{"t":"vistazo","pane":"4127-3","id":"gasto","dirs":["/Users/ana/Sites/kiosko-api","/Users/ana/Sites/kiosko-api-caja"]}
```

**`bye`.** La app se cierra. El plugin debe salir.

```json
{"t":"bye"}
```

## Del plugin a la app

**`hello`.** La respuesta al saludo. `shortcuts` son los atajos que el plugin atiende.

```json
{"t":"hello","version":1,"name":"agentes","shortcuts":["agent-panel","usage"]}
```

**`badge`.** La marca de la ficha del panel: un `RunState`, o `null` para dejar la ranura vacía.

```json
{"t":"badge","pane":"4127-3","state":"working"}
```

**`status`.** Los campos del pie cuando ese panel tiene el foco. Una lista vacía quita los del plugin que la manda.
Si dos plugins mandan campos para el mismo panel, el pie lleva los de los dos: primero los que no son `event`, por el
nombre del plugin, y al final los `event`, en el mismo orden. Cada campo lleva su propio `"t"`:
- `meter`: etiqueta (`label`) y texto, con `ratio` de 0 a 1. `bar` dice si lleva su barrita en medio; sin él, sí;
- `text`: un texto en un `Tone`. `pill: true` lo pone en una pastilla, como el modelo de un agente, e `icon` (o `null`)
  es el ícono que va antes, por su nombre (la lista está en `layer`): con él, el tono es el del ícono;
- `ring`: un anillo con `ratio` de 0 a 1, con texto antes (`before`) y después (`after`);
- `event`: el punto de estado, el texto y la hora (`time`). Es un botón: su clic llega como `clicked` con
  `layer: "footer"`, al plugin que lo mandó. `agent` es el agente del que habla (`"claude"`, `"codex"`) y va vacío si
  no es de un agente. `since` es cuándo empezó, en segundos desde la época (UTC), o `null` si no se sabe: con él, la
  app dice cuánto lleva con su propio reloj, sin que el plugin reenvíe el pie cada minuto; sin él, la app pone `time`.
  `kind` es qué espera en `blocked`, como en `program_status`: solo `"permission"` lleva fondo. Su texto debe ser corto,
  solo el estado: el del agente nunca se corta.

Con un `event` que lleva `agent`, el pie es de ese agente: solo se ven los campos del plugin que lo mandó, y tampoco el
reloj.

Un `meter`, un `text` o un `ring` lleva `keep`, cuánto se queda cuando falta lugar: se va antes el menor. La carpeta, que
es de la app, cuenta como 5. Estos son los de los plugins que trae Tsuba:

| `keep` | Campo |
|---|---|
| 7 | «Raccoon también pregunta» |
| 6 | el contexto |
| 4 | el modelo y la CI |
| 3 | el límite de 5 h |
| 2 | el límite de la semana, o el único del plan |
| 1 | el costo |

Un `meter` o un `ring` lleva también `tip`, lo que se ve al pasar el puntero: cuándo se reinicia un límite. Salvo si el
campo abre un vistazo (`vistazos`): ahí lo dice el vistazo, y el `tip` no se ve.

Se pueden omitir `bar`, `pill`, `icon`, `tip`, `keep`, `agent`, `since` y `kind`, así que un plugin de antes se lee igual.
Sin `keep` es 0: el campo es el primero en irse.

Cada `ratio` tiene que ser un número finito: JSON no tiene NaN ni infinito (serde_json los escribe como `null`), y una
línea con `null` donde va un número se descarta entera.

```json
{"t":"status","pane":"4127-3","fields":[{"t":"meter","label":"CTX","ratio":0.47,"text":"47 %","bar":true,"tip":"","keep":6},{"t":"text","text":"Opus 5.5","tone":"ink","pill":true,"icon":null,"keep":4},{"t":"meter","label":"5 h","ratio":0.77,"text":"77 %","bar":false,"tip":"se reinicia a las 18:40","keep":3},{"t":"ring","ratio":0.57,"before":"7 d","after":"57 %","tip":"se reinicia el lunes","keep":2},{"t":"text","text":"$17.54","tone":"ink","pill":false,"icon":null,"keep":1},{"t":"text","text":"Raccoon también pregunta","tone":"dim","pill":false,"icon":null,"keep":7},{"t":"event","state":"blocked","text":"Pide permiso","time":"18:01","button":"agent-panel","agent":"claude","since":1797037260,"kind":"permission"}]}
{"t":"status","pane":"4127-3","fields":[{"t":"text","text":"CI pasa","tone":"green","pill":false,"icon":"check-circle","keep":4},{"t":"event","state":"blocked","text":"PR #318 espera tu revisión","time":"17:00","button":"github-prs","agent":"","since":1797033600,"kind":"none"}]}
```

**`layer`.** Abre una capa, o reemplaza la que tiene ese id. `anchor` dice dónde va:
- `"footer"`: sube desde el pie, a todo lo ancho;
- `{"pane":"<TSUBA_PANE>"}`: dentro del panel, abajo. Si el panel no está a la vista (otra pestaña), no se dibuja;
- `"center"`: al centro, como la paleta.

La capa (`sheet`) tiene:
- un encabezado: `label` (en `dim`), `title`, `ticks` (la línea de tiempo) y `chips` (los filtros);
- `rows`: los renglones;
- `max_h`: el alto máximo en px. Al pie, la app nunca pasa de 390;
- `card` (opcional): la ficha del agente, que dice en grande lo que el pie dice en chico. Lleva `kanji` (un carácter o
  `null`), `label` («言 · Agente»), `title` (el agente: «claude»), `sub` (su proyecto y su modelo), `big` (el dato
  grande: `label`, `value` y `note`, o `null`), `section` (el nombre de la sección de `rows`), `rows` (cada renglón
  `[nombre, valor, tono]`), `since` (la hora del primer paso que se ve: el extremo izquierdo de la línea de tiempo) y
  `art` (el nombre de un grabado de la app en minúsculas, como `"estoico"`, o `null`; uno que no existe no dibuja
  nada). Una hoja sin `card` se lee como sin ficha.
- `ledger` (opcional): el registro del consumo. Con él, la app dibuja la hoja alta, con totales y gráficas arriba, y
  `rows` se desplaza debajo con su primera fila (un `cells`) fija. Lleva `kanji` (va antes de `label` en la cabeza, o
  `null`), `hint` (el atajo, «⌘⇧U»), `dates` («15 nov – 14 dic»), `totals` (cada uno `label`, `value`, `change` como
  «+21 %» y `note` como «vs. mes previo»; el primero va grande y la app dibuja hasta 4), `axis` («日 · Por día»),
  `average` («prom. $8.22 al día»), `columns`, `projects_label` y `projects` (hasta 4, con botón), `rest`,
  `sides_label` y `sides` (la app los dibuja solo si son 2 o más), `rows_label` («録 · Sesiones»), `selected` (el
  lugar en `projects` del proyecto elegido, o `null`), `art` (un grabado de la app, como `"taisho"`, o `null`) y
  `table` (cómo va cada columna de `rows`, en orden: `"wide"` toma el ancho que sobra y se corta con «…» si no cabe,
  `"number"` va a la derecha y `"text"` a la izquierda; las que no diga, `"text"`).
  - Una columna lleva `label` (bajo el eje; vacío, nada), `when` y `value` (lo que dice al pasar: «jue 3 dic»,
    «$19.80» o «sin uso»), `height` (de 0 a 1, contra la más alta), `parts` (las fracciones de la columna, una por
    proyecto de `projects` y al final el resto), `mark` (solo en el pico: «pico · jue 3 dic · $19.80») y `future`
    (aún no llega: una raya de 1 px, sin valor).
  - Un proyecto o un lado lleva `name`, `value`, `pct`, `ratio` (de 0 a 1, su parte de la barra) y `button` (o
    `null`). `rest` junta los que no caben: `text` («+2 más»), `names` («notas, cartas»), `value` y `pct`, o `null`.
  - Como en `card`, todo se puede omitir y va vacío: un registro incompleto no tira la capa. Una hoja sin `ledger` se
    lee como sin registro.
  - `height`, `parts` y `ratio` tienen que ser finitos: un `null` descarta la capa entera.

Una capa con `card` es la del agente, partida: la ficha a la izquierda y, a la derecha, los filtros, la línea de tiempo
y los renglones.
- **Alto.** Al pie mide 380 px (o lo que mida el cuerpo de la ventana, si es menos) e ignora `max_h`.
- **Ancho.** Si la capa mide menos de 640 px, la ficha no se dibuja y los renglones ocupan todo.
- **Campos opcionales.** Todos los de `card` se pueden omitir, y también los de `big`: un texto que falta va vacío,
  `rows` sin renglones y `kanji`, `big` y `art` como `null`. Una ficha incompleta no tira la capa. De `rows` se ven los
  primeros 4: los que caben con el dato grande.
- **El permiso fijo.** Si el último renglón es un `ask` sin contestar, va fijo abajo, fuera de la lista, siempre a la
  vista mientras la lista se desplaza arriba de él. Solo el último, y solo si cabe dejando arriba al menos un renglón
  de la lista; si no, va en la lista con la regla de siempre (abajo, **Permisos**).
- **Botones.** Los ids de los botones no se repiten dentro de una capa: la app reconoce por su id a qué permiso va un
  clic, y con dos iguales podría contestar el que no se ve.

`ticks`, `chips` y `rows` se pueden omitir si van vacíos. Cada texto va en una sola línea: lo que no cabe se corta.
Un `diff` muestra hasta 60 líneas y dice cuántas faltan; de la línea de tiempo se ven los últimos ticks que caben.

- **Ancho.** Al centro, una capa mide lo que la paleta (520 px). Si trae renglones `cells`, mide lo que piden sus
  columnas, sus notas y su encabezado, sin bajar de 520 ni pasar del cuerpo de la ventana menos 24 px de cada lado; lo
  que aun así no cabe se corta.
- **Cortes.** Una línea de un `diff` o de lo que aprueba un `ask` (`detail`) que no cabe en el ancho termina en «…»:
  nunca se recorta en silencio en el borde.
- **Desplazamiento.** Una capa al pie se abre al fondo y lo sigue cuando el plugin la reemplaza con más renglones,
  mientras la persona no suba; si subió, se queda donde la dejó. Un clic en un botón que no es de un `ask` también la
  deja donde está. Las demás se abren arriba.
- **Permisos.** Los botones de un `ask` solo responden si su fila se ve entera en la capa y ninguna línea de `detail` se
  cortó. Si no, se ven apagados y la fila dice «Desplaza para verlo entero» o, si no cabe (una línea cortada o la
  fila más alta que la capa), «No cabe entero: contesta en la terminal». Nada se aprueba sin verse entero.

Un tick lleva `width` en px, `tone`, `hollow` (contorno en vez de relleno) y `button` (o `null`). Un chip lleva
`text`, `pressed` y `button`. Cada renglón lleva su propio `"t"`:
- `turn`: un turno de la persona (`who`, `text`, `meta`);
- `step`: un paso del agente: la marca en su tono, qué hizo, el archivo con su botón (o `null`), una nota, la hora, su
  botón y `marked` para resaltarlo;
- `ask`: un permiso con sus botones, cada uno `[texto, botón]`, y `detail`: lo que se aprueba, un renglón por línea,
  que la app dibuja tal cual en la letra de la terminal, entre la pregunta y los botones (se puede omitir si va vacío).
  Con `done` ya se contestó: se muestra ese texto y no lleva botones;
- `diff`: líneas `[marca, texto]`, con la marca `"+"`, `"-"` o `" "`;
- `cells`: una fila de tabla, con celdas `[texto, tono]`;
- `note`: un texto en un `Tone`;
- `metric`: un número (`value`, en su `tone`) y su etiqueta (`label`), en su renglón. `button` (se puede omitir o mandar
  `null`) solo cuenta en el panel del proyecto (abajo, `project_section`): con él, el renglón entero responde al clic;
- `item`: un renglón con su ícono (`icon`, uno de los de la lista de abajo), su texto (`text`, siempre en tinta) y, a la
  derecha, su nota (`note`). `tone` es el de la nota, no el del texto. Con `button` (se puede omitir o mandar `null`),
  el renglón entero responde al clic.

**La capa partida.** Con `split`, la app dibuja otra capa y deja de lado `ticks`, `chips`, `rows` y `card`. Se puede
omitir o mandar `null`. La capa partida ocupa el área de la terminal, venga con el `anchor` y el `max_h` que venga, y
mientras está arriba las teclas no van al panel: Tab le da el foco a las pestañas, las flechas pasan a la de al lado
y Enter o espacio la eligen (su clic llega como `clicked`). `split` lleva:
- el encabezado: `face` (su kanji; con `null`, la app pone el del proyecto del panel con foco), `owner` y `name` del
  proyecto, y `conn`, el punto y la frase de cuándo se
  leyó (`text`, `tone`, `hollow`), como «sin red · lo de hace 12 min». `since` (se puede omitir) es la época en
  segundos (UTC) de la última lectura: con él, la app agrega a `text` «· hace N s» con su propio reloj («en vivo» →
  «en vivo · hace 4 s»), y el plugin no reenvía la capa solo porque pasó el tiempo;
- `tabs`: las pestañas, cada una con `id`, `icon`, `text`, `count`, `active` y su `button`;
- `list` y `detail`, las dos mitades. Cada una lleva su `state` (un `Load`). La lista usa `filters` (chips, como los
  de arriba) e `items`; el detalle, `top`, `blocks`, que se desplazan si no caben, `foot`, más bloques fijos sobre los
  botones, y `buttons`. Las listas vacías se pueden omitir;
- `art`: el fondo, con `kanji` (con `null`, el del proyecto, como `face`), `ring` y `image`, el nombre de un grabado
  de la app en minúsculas (`"crisipo"`, `"casco"`) o `null`. Un nombre que la app no trae no dibuja grabado.

Cuando llega una capa con la misma `id` y otra pestaña `active`, la lista y el detalle viejos salen y los nuevos
entran deslizándose (lo que está a la derecha entra por la derecha); la barra y el arte se quedan.

Cuándo la app dibuja esqueleto y error, por mitad (spec 5.1, «La carga»):
- **`"loading"`: el esqueleto.** Es para lo que el plugin todavía no tiene guardado. La app dibuja la misma estructura
  con lo que no depende de GitHub (los `filters`, los `buttons`, estos apagados, y los bloques que traiga, como «Al
  empezar» en el `foot`, con «———» por valor) y, en lugar de los datos, «#———» y rayas finas que laten despacio. Mientras tanto, `conn` dice «pidiendo issues…» o «pidiendo PR…» con el punto hueco.
  Al pasar a `"ready"`, el esqueleto y el contenido se cruzan en 220 ms.
- **`{"failed":{"retry":"<botón>"}}`: el error.** GitHub no contestó y no hay nada guardado. El esqueleto se detiene,
  atenuado, y la lista ofrece «GitHub no contestó.» con «Reintentar», cuyo clic llega como `clicked` con ese `retry`.
- **`"ready"`:** lo que trae. Lo que el plugin ya tiene guardado se manda así de entrada, aunque se esté poniendo al
  día; si es viejo, lo dice `conn` («sin red · lo de hace 12 min»).

Un renglón de la lista (`items`) lleva `number`, `title`, `meta`, `badge` (`[texto, tono]` o `null`), `selected` y su
`button`. El encabezado del detalle (`top`) lleva `meta` y `chips` (textos), `number` y `title`. Cada bloque del
detalle lleva su propio `"t"`:
- `section`: un título de sección;
- `row`: texto a la izquierda (`left`) y a la derecha (`right`, en su `tone`); `mono` lo pone en la letra de la
  terminal;
- `say`: un párrafo;
- `data`: una etiqueta y su valor;
- `md`: Markdown (`text`), a todo lo ancho y debajo de las columnas. La app dibuja hasta 64 KiB de cada uno; si corta
  ahí, o porque trae más de 32 citas o listas una dentro de otra, termina con «Sigue en GitHub.». `repo`
  (`"dueño/nombre"`; se puede omitir) hace de cada `#123` un enlace a su issue. Los enlaces abren solo `http` y `https`,
  y las imágenes salen como su texto alternativo. Uno vacío no se dibuja, ni la `section` que lo anuncia.
  De un detalle se dibujan los primeros 32, hasta 128 KiB entre todos, contando `blocks` y `foot`; los que pasen, no.

`blocks` va en dos columnas si empieza con una `section` y trae al menos dos sin `md`. Con algo que leer en `md` o en
`foot`, y mientras carga, el detalle se dibuja sin el `art`: detrás, no dejaría leerlo.

Un botón (`buttons`) lleva `text`, `icon`, su `button`, `primary`, `off` (por qué está apagado, o `null` si responde) y
`menu`: si trae opciones, su clic las abre y no llega al plugin. Cada opción lleva `text`, su `button`, `checked`
(`true`, `false` o `null` si no se marca) y `danger`. `menu` se puede omitir si va vacío. Un clic en una opción llega
como `clicked` y el menú sigue abierto: la capa que mande el plugin lo pone al día (si su botón ya no trae menú, o se
apagó, se cierra). Esc o un clic fuera del menú lo cierran. `icon` es el nombre de un ícono de Phosphor que trae la
app (`git-pull-request`, `record`, `git-merge`, `check`, `git-branch`, `terminal-window`, `arrow-square-out`,
`folder`, `play`, `check-circle`, `x-circle`, `copy`, `plus`); otro deja su lugar vacío.

```json
{"t":"layer","id":"agente","anchor":"footer","sheet":{"label":"AGENTE","title":"tsuba · claude","ticks":[{"width":12.0,"tone":"dim","hollow":false,"button":"p-1"},{"width":4.0,"tone":"accent","hollow":false,"button":"p-2"}],"chips":[{"text":"Todo","pressed":true,"button":"c-todo"}],"rows":[{"t":"turn","who":"TÚ","text":"corre las pruebas","meta":"14:01"},{"t":"step","mark":"✓","tone":"green","what":"Editó","file":["src/lib.rs","f-1"],"note":"+12 −3","when":"14:01","button":"p-1","marked":false},{"t":"step","mark":"·","tone":"accent","what":"Corre","file":null,"note":"cargo check","when":"14:02","button":"p-2","marked":false},{"t":"ask","text":"¿Correr cargo test?","buttons":[["Sí","si"],["Siempre","siempre"],["No","no"]],"done":null,"detail":["cargo test"]},{"t":"diff","lines":[["-","let a = 1;"],["+","let a = 2;"],[" ","}"]]},{"t":"cells","cells":[["Opus","ink"],["1.2 M","dim"]]},{"t":"note","text":"Sin sesiones","tone":"dim"}],"max_h":390.0}}
{"t":"layer","id":"aviso","anchor":{"pane":"4127-3"},"sheet":{"label":"AGENTE","title":"Sin sesión","max_h":120}}
{"t":"layer","id":"agente","anchor":"footer","sheet":{"label":"AGENTE","title":"claude · notas","rows":[{"t":"turn","who":"TÚ","text":"la × no tiene espacio para cerrarla","meta":"17:50 · 5 pasos"}],"max_h":390.0,"card":{"kanji":"言","label":"言 · Agente","title":"claude","sub":"notas · Opus 5.5","big":{"label":"Trabajando","value":"2 min","note":"5 pasos · desde las 17:50"},"section":"Contexto","rows":[["usado","55 %","dim"],["5 horas","30 %","dim"],["7 días","62 %","dim"],["costo","$9.90","dim"]],"since":"17:50","art":"estoico"}}}
{"t":"layer","id":"consumo","anchor":"center","sheet":{"label":"CONSUMO","title":"Mes","rows":[{"t":"cells","cells":[["Sesión","dim"],["Costo","dim"]]},{"t":"cells","cells":[["kandy · el corte","ink"],["$19.80","ink"]]}],"max_h":560,"ledger":{"kanji":"費","hint":"⌘⇧U","dates":"15 nov – 14 dic","totals":[{"label":"Mes","value":"$246.70","change":"+21 %","note":"vs. mes previo"},{"label":"Hoy","value":"$4.10","change":"","note":"3 sesiones"}],"axis":"日 · Por día","average":"prom. $8.22 al día","columns":[{"label":"3","when":"jue 3 dic","value":"$19.80","height":1.0,"parts":[0.6,0.3,0.1],"mark":"pico · jue 3 dic · $19.80","future":false},{"label":"","when":"vie 4 dic","value":"sin uso","height":0.0,"parts":[],"mark":"","future":false},{"label":"","when":"sáb 5 dic","value":"","height":0.0,"parts":[],"mark":"","future":true}],"projects_label":"陣 · Por proyecto","projects":[{"name":"kandy","value":"$120.40","pct":"49 %","ratio":0.49,"button":"p:kandy"},{"name":"kiosko-api","value":"$80.10","pct":"32 %","ratio":0.32,"button":"p:kiosko-api"}],"rest":{"text":"+2 más","names":"notas, cartas","value":"$46.20","pct":"19 %"},"sides_label":"側 · Por lado","sides":[{"name":"casa","value":"$150.00","pct":"61 %","ratio":0.61,"button":null},{"name":"trabajo","value":"$96.70","pct":"39 %","ratio":0.39,"button":null}],"rows_label":"録 · Sesiones","selected":1,"art":"taisho"}}}
{"t":"layer","id":"github","anchor":"center","sheet":{"label":"GITHUB","title":"ana/tsuba","max_h":560,"split":{"face":"柱","owner":"ana","name":"tsuba","conn":{"text":"en vivo","tone":"green","hollow":false,"since":1765450800},"tabs":[{"id":"prs","icon":"git-pull-request","text":"PR","count":3,"active":true,"button":"tab:prs"},{"id":"issues","icon":"record","text":"Issues","count":12,"active":false,"button":"tab:issues"}],"list":{"state":"ready","filters":[{"text":"Esperan tu revisión","pressed":true,"button":"f:revision"}],"items":[{"number":"#321","title":"El pie sin red","meta":"ana · hace 2 h","badge":["CI pasa","green"],"selected":true,"button":"pr:321"}],"top":null},"detail":{"state":"ready","top":{"meta":["ana","hace 2 h"],"chips":["bug"],"number":"#321","title":"El pie sin red"},"blocks":[{"t":"section","title":"Revisión"},{"t":"row","left":"CI","right":"pasa","tone":"green","mono":false},{"t":"say","text":"Arregla el pie cuando no hay red."},{"t":"md","text":"## Qué cambia\n\n- El pie lo dice (#318).","repo":"ana/tsuba"}],"foot":[{"t":"data","label":"Rama","value":"pie-sin-red"}],"buttons":[{"text":"Aprobar","icon":"check","button":"approve","primary":false,"off":null},{"text":"Fusionar","icon":"git-merge","button":"merge","primary":true,"off":"La CI no pasó","menu":[{"text":"Squash","button":"merge:squash","checked":true,"danger":false}]}]},"art":{"kanji":"柱","ring":true,"image":"crisipo"}}}}
{"t":"layer","id":"github","anchor":"center","sheet":{"label":"GITHUB","title":"ana/tsuba","max_h":560,"split":{"face":null,"owner":"ana","name":"tsuba","conn":{"text":"pidiendo PR…","tone":"dim","hollow":true},"tabs":[],"list":{"state":"loading","top":null},"detail":{"state":{"failed":{"retry":"retry"}},"top":null},"art":{"kanji":null,"ring":false,"image":null}}}}
```

**`close_layer`.** Cierra la capa. La app no contesta con `layer_closed`.

```json
{"t":"close_layer","id":"agente"}
```

**`preview`.** Abre la vista previa de un archivo, en la línea `line` si no es `null`.

```json
{"t":"preview","path":"/Users/ana/Sites/tsuba/src/lib.rs","line":12}
```

**`open_url`.** Abre una URL en el navegador. Solo `http` y `https`; las demás se ignoran.

```json
{"t":"open_url","url":"https://docs.anthropic.com"}
```

**`open_tab`.** Abre una pestaña nueva, en `cwd` si no es `null`. Si la ventana de ajustes tiene el foco, trae la
principal al frente, salvo con el campo del token abierto: ahí la pestaña se abre detrás, para no quitarle el foco a lo
que se escribe. Si `cwd` ya no existe, nace en la casa.

`text`, que se puede omitir, queda escrito en la terminal de esa pestaña cuando su shell ya mostró el prompt, sin Enter: la
app no ejecuta nada. Uno con caracteres de control (un salto de línea, un tabulador, un escape) o que cambian la dirección del
texto no se escribe, y la pestaña se abre igual.

```json
{"t":"open_tab","cwd":"/Users/ana/Sites/tsuba"}
{"t":"open_tab","cwd":"/Users/ana/Sites/kiosko-api","text":"claude 'Toma el mando 2026-12-12-kiosko con el skill tsuba:taisho. Traspaso: /Users/ana/.local/state/tsuba/taisho/2026-12-12-kiosko.md'"}
```

**`log`.** Una línea para el registro del plugin, el mismo archivo que su stderr.

```json
{"t":"log","text":"leí 3 sesiones"}
```

**`project_section`.** Una sección del panel del proyecto de `root`, la misma raíz de `project_opened`. El panel es
de la app (encabezado, Worktrees, Mesa y Comandos); el plugin llena sus secciones:
- `id` lo elige el plugin. Otra `project_section` del mismo plugin, con la misma `root` y el mismo `id`, la reemplaza;
- `slot` dice dónde va: `"middle"`, tras Worktrees; `"bottom"`, tras las de en medio y antes de la Mesa;
- `title` es su título;
- `summary` es su renglón en el resumen: `text`, `note` (a la derecha) y `tone`, del que ahí solo se pintan los que
  avisan (`rust`, `amber` y `green`); con los demás, el texto sale en tinta. Se puede omitir o mandar `null`;
- `rows` son sus renglones, los mismos de una capa; se ven los primeros 40. Un `item`, un `step` o una `metric` es un
  renglón con su nota a la derecha; una `note`, un párrafo; las `cells`, una tabla a todo lo ancho, con la primera
  columna a la izquierda y las demás a la derecha. Si la sección empieza con una fila de `cells`, esa es el encabezado
  de la tabla y va en lugar del título. Se puede omitir si va vacía. Con el panel fijo, el clic en un `step`, una
  `metric` o un `item` con `button` llega al plugin como `clicked`, con `layer` igual al `id` de la sección (en el
  resumen que se asoma no hay clics). Así, el de GitHub abre la capa en el PR o el issue del renglón;
- `action` es lo que se puede hacer con la sección entera, `[texto, botón]`, en la línea de su título. Su clic llega
  igual que el de un renglón. El de GitHub dice «Ver todos», que abre la capa, o «Reintentar», sin conexión o si GitHub
  no contestó. Se puede omitir o mandar `null`.

Una `root` que la app todavía no conoce como proyecto se guarda igual. Si el plugin se apaga o se reinicia, sus
secciones se borran.

```json
{"t":"project_section","root":"/Users/ana/Sites/tsuba","id":"hoy","slot":"bottom","title":"Uso","summary":{"text":"Hoy","note":"$4.10 · 600.0 k tokens","tone":"dim"},"rows":[{"t":"cells","cells":[["Uso","dim"],["Hoy","dim"],["Semana","dim"]]},{"t":"cells","cells":[["Costo","dim"],["$4.10","ink"],["$61.20","dim"]]}]}
{"t":"project_section","root":"/Users/ana/Sites/tsuba","id":"github","slot":"middle","title":"GitHub"}
{"t":"project_section","root":"/Users/ana/Sites/tsuba","id":"pruebas","slot":"middle","title":"Pruebas","rows":[{"t":"metric","value":"1 328","label":"pasan","tone":"green"},{"t":"note","text":"La última corrida fue hace 12 min.","tone":"dim"}]}
{"t":"project_section","root":"/Users/ana/Sites/tsuba","id":"github","slot":"middle","title":"GitHub","rows":[{"t":"item","icon":"git-pull-request","text":"#2151 El catálogo lleva las portadas","note":"CI falla","tone":"rust","button":"ver:ana/tsuba:f:prs:2151"},{"t":"item","icon":"record","text":"#2148 El mostrador muestra la fecha de regreso real","note":"tuyo","tone":"dim","button":"ver:ana/tsuba:f:asignados:2148"}],"action":["Ver todos","ver:todos"]}
```

**`relaunch`.** Cómo se relanza el programa del panel, como `claude --resume <id>` para retomar su conversación; `null`
borra el que había. La app lo guarda para la Mesa del proyecto: si la persona relanza ese panel, escribe este texto en
una pestaña nueva, sin Enter. Se ignora si el panel no es de esta app o ya se cerró. Se borra cuando el panel se
cierra, y cuando el plugin que lo mandó se apaga o se reinicia.

```json
{"t":"relaunch","pane":"4127-3","command":"claude --resume s-1"}
{"t":"relaunch","pane":"4127-3","command":null}
```

**`copy`.** Pone `text` en el portapapeles.

```json
{"t":"copy","text":"WDJB-MJHT"}
```

**`settings_section`.** La sección `id` de la ventana de ajustes: una de las de su columna (`"github"`, `"claude"`,
`"codex"`, `"agentes"`). `"temas"`, `"fuente"` y `"atajos"` son de la app: no se llenan así ni mandan `settings_opened`.
Otra con el mismo `id` la reemplaza. `ghost` es la palabra grande del fondo, `kanji` el de su encabezado y `title` su
título. La app la guarda y la dibuja en la ventana de ajustes cuando esa sección se ve; una sección que ningún plugin
mandó dice «Llega más adelante». Si el plugin se apaga, su sección se quita. El `dossier` lleva:
- `label`, `status` y `sub`: la etiqueta, el estado en grande y la línea de abajo;
- `live`: el punto en vivo, `[texto, tono]`, o `null`. En `dim` el punto va hueco; en `green`, el texto va en tinta;
- `data`: las cifras, cada una `[etiqueta, valor grande, nota]`;
- `buttons`: los botones, como los del detalle de una capa partida, salvo que aquí `menu` no se abre: un botón del
  dossier siempre manda su clic;
- `rows`: renglones `[etiqueta, valor]`. Uno con el valor vacío es un título, con su raya; uno con la etiqueta vacía
  lleva solo el valor, a la derecha;
- `wave`: la fracción que queda, de 0 a 1, o `null`. Va después de los renglones o, si hay títulos, antes del primero;
- `barcode`, `pulse` e `image` (el nombre de un grabado de la app): texto o `null`;
- `still`: con `true`, el `pulse` es una línea plana que no late. Se puede omitir, y entonces late;
- `code`: las líneas de una caja de código, cada una `[texto, tono]`, entre los botones y los renglones. La que empieza
  con `"- "` va tachada y sin ese principio; la que no cabe sigue abajo, partida por letra;
- `hint`: la nota a la derecha de los botones; si no cabe, va abajo. Es de una línea: lo que pasa de unas 53 letras se
  corta con «…»;
- `notes`: notas de los renglones, cada una `[lugar, texto, tono]`. `lugar` cuenta desde 0 en `rows`; el texto va debajo
  de ese renglón y el tono tiñe también su valor. Con el texto vacío, solo lo tiñe, y un lugar que no existe no hace
  nada. Hay una nota por renglón (de dos con el mismo lugar vale la primera) y, como `hint`, es de una línea;
- `abreast`: con `true`, las cifras de `data` van lado a lado, sin sus líneas al grabado.

Los cuatro últimos se pueden omitir, y entonces no cambian nada.

```json
{"t":"settings_section","id":"github","ghost":"GITHUB","kanji":"柱","title":"GitHub","dossier":{"label":"GITHUB","status":"Vinculado","sub":"como ana","live":["en vivo","green"],"data":[["Límite","4 812","de 5 000"]],"buttons":[{"text":"Desvincular","icon":"sign-out","button":"unlink","primary":false,"off":null}],"rows":[["Permisos","repo read:org"]],"wave":0.4,"barcode":"ABCD-1234","pulse":"hace 4 s","image":"casco"}}
```

**`worktree_badges`.** Una marca por worktree en el panel del proyecto de `root`, cada una `[carpeta, texto, tono]`:
el PR y la CI de ese worktree, como «PR #321 · CI pasa». `carpeta` es una de las `dirs` de `project_opened`. La app la
dibuja a la derecha del renglón de su worktree, tras sus cambios; el tono pinta solo el último tramo « · » del texto
(`ink` y `dim` lo dejan apagado, como el resto del texto).
Otra `worktree_badges` con la misma `root` reemplaza a la anterior entera: un worktree que ya no viene se queda sin
marca, y una lista vacía las quita todas. Si el plugin se apaga o se reinicia, sus marcas se borran.

```json
{"t":"worktree_badges","root":"/Users/ana/Sites/tsuba","badges":[["/Users/ana/Sites/tsuba-panel","PR #321 · CI pasa","green"]]}
```

**`plan_card`.** El plan que lleva el agente de un panel: su tarjeta arriba a la derecha y su pastilla en el pie. Las
terminales y los demás agentes de la carpeta no la tienen. `null` lo quita. Se ignora si el panel no es de esta app o ya
se cerró, y se borra cuando el panel se cierra o el plugin se apaga o se reinicia. Las horas van en segundos desde la
época (UTC): la app dice cuánto hace con su propio reloj. La `card` lleva:
- `id`: el mismo en todos los paneles donde sale el plan. Esconderlo o cerrarlo en una pestaña es para todas;
- `number`: «7» o «6c», o `null`; `name` y `branch`;
- `started` (o `null`), cuándo empezó, y `updated`, cuándo cambió por última vez;
- `total`: cuántas tareas tiene. Las hechas son las de `finished` sin `failed`;
- `current`: la que corre, `{n, title, started}`, o `null`;
- `finished`: las hechas, cada una con lo que tardó en segundos (`secs`, o `null`), y las que volvieron a arreglarse
  mientras corre otra, con `failed: true`;
- `pending`: las demás, las que faltan, como `current` y en el orden del plan. Una que corre a la vez que `current`
  también va aquí;
- `agent`: el panel del agente que lo corre, a donde va el clic en la tarea, o `null`, y `working`, si trabaja;
- `stuck`: por qué está parado, o `null`: `waiting`, si su agente espera algo de la persona (`kind` es un `BlockedKind`),
  o `note`, con lo que dice la tarea detenida;
- `agents`: los agentes que lo trabajan por dentro. Cada uno con `id`, el `agent_id` del subagente o la sesión; `kind`,
  `subagent` (se lanzó con `Agent`: lo lanza el taisho o, en un plan sin mando, la sesión del plan) o `session` (una
  sesión de Claude que corre el plan);
  `role`, su papel («construye», «revisa», «sesión»); `task`, la tarea que trabaja, o `null`; `doing`, lo que hace ahora
  en una línea («corre cargo test --workspace», «terminó: aprobado»); `stalled`, lo que dice si queda quieto con una
  herramienta abierta («espera cargo test»); `started` y `last`, cuándo empezó y su última actividad; `finished`, cuándo
  terminó, o `null`; `tokens`, los que lleva, o `null`; `pane`, solo en las sesiones, el panel a donde va su clic, o
  `null`; y `brief` y `report`, el encargo y el informe de un subagente, hasta 1 KB cada uno. Uno sin `finished` que pasa
  `QUIETO` (300 s) sin actividad nueva está quieto: lo cuenta la app con su reloj;
- `thread`: el hilo, lo que se encarga a los agentes y lo que contestan, del más viejo al más nuevo. Cada mensaje con
  `id`, estable (`"<sesión>:<n>"`); `at`, cuándo; `way`, `to_agent` (`→ construye`) o `from_agent` (`← construye`);
  `who`, el papel del agente; y `text`, hasta `MAX_MSG` (4096) bytes, cortado con «…».

Se pueden omitir `number`, `started`, `current`, `finished`, `pending`, `agent`, `working`, `stuck`, `agents` y `thread`;
de un agente, todo menos `id`, `role`, `started` y `last` (`kind` es `subagent`), y de un mensaje, `way` (`to_agent`).

```json
{"t":"plan_card","pane":"4127-3","card":{"id":"tsuba:2026-12-11-github/GitHub, nativo","number":"7","name":"GitHub, nativo","branch":"plan-7-github","started":1796994255,"updated":1797001200,"total":11,"current":{"n":8,"title":"La ventana de ajustes","started":1797001200},"finished":[{"title":"El protocolo crece","secs":624,"failed":false}],"pending":[{"n":9,"title":"El cierre","started":null}],"agent":"4127-3","working":false,"stuck":{"t":"waiting","kind":"permission","since":1797001380},"agents":[{"id":"a6f1c2d3e4b5a6f7","kind":"subagent","role":"construye","task":8,"doing":"corre cargo test --workspace","stalled":"espera cargo test","started":1797001200,"last":1797001350,"finished":null,"tokens":150000,"pane":null,"brief":"plan: 2026-12-11-github · tarea: 8\nLa ventana de ajustes…","report":""}],"thread":[{"id":"00000000-0000-4000-8000-000000000001:1","at":1797001200,"way":"to_agent","who":"construye","text":"plan: 2026-12-11-github · tarea: 8\nLa ventana de ajustes…"}]}}
{"t":"plan_card","pane":"4127-3","card":null}
```

**`taisho_card`.** El tablero del taisho: los planes que dirige el agente de un panel y, si ofrece el mando, quién más
puede tomarlo. Va solo al panel de quien manda; al pasar el mando, `null` lo quita de ese y sale en el otro. Las horas,
como en `plan_card`. La `card` lleva:
- `id`, el del mando, que no cambia con quien manda, y `title`;
- `started`, cuándo empezó, y `taken`, cuándo lo tomó quien manda si lo recibió de otro, o `null`;
- `ctx`: el contexto que ha usado quien manda, de 0 a 1, o `null` si todavía no se sabe;
- `stuck`: qué espera quien manda, como en `plan_card`, o `null`;
- `plans`: sus planes, en el orden del mando. Cada uno con `id`, estable mientras sea el mismo plan (el `id` de su
  `plan_card`, si la tiene); `name`; `done` y `total`, cuántas tareas están hechas y cuántas
  tiene (`total` en 0: de ese plan no hay avisos); `current`, la que corre, como en `plan_card`, o `null`; `stage`, qué le hacen
  (`building`, `reviewing` o `fixing`), o `null` si está detenida; `next`, el nombre de la primera que falta, o `null`;
  `last`, la última que terminó, como en `finished` de `plan_card`, o `null`; `updated`, cuándo cambió o, si ya
  acabó, cuándo terminó;
  `agent`, el panel de su agente, a donde va el clic, o `null`; `stuck`, como en `plan_card`; y `agents` y `thread`,
  sus agentes por dentro y su hilo, como en `plan_card`. Lo que espera quien manda va solo en el `stuck` de la `card`,
  no en los planes que corre él mismo;
- `relief`: solo mientras se ofrece el mando; si no, `null`. `choices` son los agentes abiertos que pueden tomarlo, en el
  orden en que se ofrecen: `id` (su sesión), `name`, `free` (el contexto que le queda, de 0 a 1) y `busy`, si trabaja,
  espera algo, dirige otra cosa o se acaba de elegir para otro mando. `chosen` es el nombre del elegido mientras no toma el
  mando, vacío si es un agente nuevo, o `null` si no hay o si ya pasaron 10 minutos sin que lo tome. Que lo tome un agente
  nuevo siempre se puede, y no viene en `choices`.

Se pueden omitir `taken`, `ctx`, `relief`, `current`, `stage`, `next`, `last`, `agent`, `busy`, `chosen`, los dos `stuck`
y, de un plan, `id`, `agents` y `thread`, como en `plan_card`.

```json
{"t":"taisho_card","pane":"4127-3","card":{"id":"2026-12-12-kiosko","title":"Kiosko, la caja","started":1797100000,"taken":1797110000,"ctx":0.82,"stuck":{"t":"waiting","kind":"permission","since":1797112200},"plans":[{"id":"tsuba:2026-12-12-corte/Corte de caja","name":"Corte de caja","done":3,"total":8,"current":{"n":4,"title":"Contar el efectivo","started":1797111000},"stage":"building","next":"El cierre del día","last":{"title":"La pantalla","secs":624,"failed":false},"updated":1797112000,"agent":"4127-5","stuck":{"t":"waiting","kind":"question","since":1797112100},"agents":[{"id":"00000000-0000-4000-8000-000000000003","kind":"session","role":"sesión","task":4,"doing":"escribe src/caja/corte.rs","stalled":"","started":1797111000,"last":1797112000,"finished":null,"tokens":210000,"pane":"4127-5","brief":"","report":""},{"id":"a6f1c2d3e4b5a6f7","kind":"subagent","role":"revisa","task":3,"doing":"terminó: aprobado","stalled":"","started":1797110000,"last":1797110900,"finished":1797110900,"tokens":90000,"pane":null,"brief":"plan: 2026-12-12-corte · tarea: 3\nRevisa la pantalla…","report":"Aprobado: sin hallazgos."}],"thread":[{"id":"00000000-0000-4000-8000-000000000001:1","at":1797110000,"way":"to_agent","who":"revisa","text":"plan: 2026-12-12-corte · tarea: 3\nRevisa la pantalla…"},{"id":"00000000-0000-4000-8000-000000000001:2","at":1797110900,"way":"from_agent","who":"revisa","text":"Aprobado: sin hallazgos."}]},{"name":"2026-12-12-recibos","done":0,"total":0,"current":null,"stage":null,"next":null,"last":null,"updated":0,"agent":null,"stuck":null}],"relief":{"choices":[{"id":"00000000-0000-4000-8000-000000000002","name":"recibos","free":0.88,"busy":false}],"chosen":null}}}
{"t":"taisho_card","pane":"4127-3","card":null}
```

**`avisos`.** La lista entera de avisos flotantes del plugin: un agente que pide permiso, que pregunta o que terminó.
Otra `avisos` reemplaza a la anterior entera: un aviso que ya no viene se va, y una lista vacía los quita todos. La app
decide cuáles se ven y cuándo. La app guarda una sola lista, y hoy solo la manda el plugin `agentes`: si otro plugin
mandara `avisos`, la suya reemplazaría a la de `agentes` entera, y los clics irían a él. Cada aviso lleva:
- `id`: el mismo mientras sea el mismo aviso, `"<pane>:<clase>:<desde>"`; el de un permiso o una pregunta que espera
  una respuesta le suma el número de su pregunta, `"<pane>:<clase>:<desde>:<n>"`, y así otra pregunta en el mismo
  segundo es otro aviso;
- `pane`, el panel del agente, y `clase`, de qué es (`Clase`: `permiso`, `pregunta` o `termino`);
- `titulo`, y `detalle`: lo que «Sí» aprueba, entero, un renglón por elemento;
- `cambio`: las líneas que agrega y las que quita, `[14,3]` para «+14 −3», o `null`;
- `nota`: en un `termino`, lo último que dijo el agente, o `null`;
- `agente`: `"claude"` o `"codex"`, y `desde`, desde cuándo, en segundos desde la época (UTC);
- `botones`: cada uno con `texto`, `id`, `aprueba` (aprueba lo que dice `detalle`: la app lo quita si el detalle no cabe
  entero) y `relleno` (el único con relleno: «Sí», «Aprobar» o la opción recomendada);
- `soltar`: el id que suelta la pregunta a la terminal, o `null`. La app lo manda como `clicked` con `layer: "avisos"`
  cuando se pulsa «Ir ›» (o «Ir al panel», con `[avisos] escritorio`), cuando la persona se pone a ver ese panel (la ventana y el panel con el foco) y cuando no puede
  mostrar los avisos (apagados en `tsuba.toml`, en Linux o sin la ventana flotante). El plugin entonces deja que la
  pregunta vuelva a la terminal;
- `vence`: el id que la suelta a la terminal si no se contesta desde el aviso, o `null`. La app lo manda igual cuando
  el aviso lleva `[avisos] esperar` segundos en su lista (60 de fábrica, de 10 a 300 en `tsuba.toml`), lo vea o no, y
  cuando se esconde con «–». Cada aviso se suelta una vez, por `soltar` o por `vence`, y desde ahí la app ya no muestra
  sus botones y lo cierra con «×». Un aviso soltado puede seguir en la lista, sin botones, `soltar` ni `vence`, como
  recordatorio hasta que se contesta en la terminal: `tsuba-agentes` lo retira con su hook `contestada` (un
  `PostToolUse`), o cuando Claude Code sale de `blocked` o termina el turno.

El clic en un botón llega como `clicked` con `layer: "avisos"` y solo el `id` del botón: ese `id`, solo, le dice al plugin
de qué aviso es. Los de `tsuba-agentes` llevan el número de su pregunta (`<n>`): `permiso:si:<n>`,
`permiso:siempre:<n>`, `permiso:no:<n>` y, de `vence`, `permiso:soltar:<n>` en un permiso (sin `soltar`: mientras
espera, su tarjeta del panel del agente también lo contesta); `pregunta:<i>:<n>` (la opción `i`),
`pregunta:aprobar:<n>`, `pregunta:seguir:<n>` y, de `soltar` y `vence`, `pregunta:soltar:<n>` en una pregunta. Se
pueden omitir `detalle`, `cambio`, `nota`, `agente`, `botones`, `soltar`, `vence`, `aprueba` y `relleno`.

```json
{"t":"avisos","avisos":[{"id":"4127-3:permiso:1797001380:7","pane":"4127-3","clase":"permiso","titulo":"Editar un archivo","detalle":["/Users/ana/Sites/kiosko-api/src/caja.rs"],"cambio":[14,3],"nota":null,"agente":"claude","desde":1797001380,"botones":[{"texto":"Sí","id":"permiso:si:7","aprueba":true,"relleno":true},{"texto":"Siempre","id":"permiso:siempre:7","aprueba":true,"relleno":false},{"texto":"No","id":"permiso:no:7","aprueba":false,"relleno":false}],"soltar":null,"vence":"permiso:soltar:7"},{"id":"4127-5:pregunta:1797001400:8","pane":"4127-5","clase":"pregunta","titulo":"¿Qué base usa el corte de caja?","detalle":[],"cambio":null,"nota":null,"agente":"codex","desde":1797001400,"botones":[{"texto":"SQLite","id":"pregunta:0:8","aprueba":false,"relleno":true},{"texto":"Postgres","id":"pregunta:1:8","aprueba":false,"relleno":false}],"soltar":"pregunta:soltar:8","vence":"pregunta:soltar:8"},{"id":"4127-7:termino:1797001500","pane":"4127-7","clase":"termino","titulo":"Terminó","detalle":[],"cambio":null,"nota":"Las pruebas de kiosko-api pasan.","agente":"claude","desde":1797001500,"botones":[],"soltar":null,"vence":null}]}
{"t":"avisos","avisos":[]}
```

**`vistazos`.** Lo que abren las piezas del pie de ese panel: tocar una abre encima su vistazo. Otra `vistazos` del
mismo plugin para el mismo panel reemplaza a la anterior entera, y una lista vacía quita las suyas; las de otro plugin
se quedan. Pueden llegar antes que su `status`. Cada vistazo lleva:
- `id`: el que vuelve en `vistazo` al abrirlo. De dos con el mismo `id`, cuenta el primero;
- `campos`: qué campos lo abren, por su índice en los `fields` del último `status` del mismo plugin para el mismo panel
  (el orden en que los mandó, no el del pie). Uno que no existe se ignora;
- `rotulo`, `titulo` y `sub`;
- `medidor`: de 0 a 1, o `null`;
- `cifras`: cada una con `nombre` y `valor`;
- `renglones`: cada uno con `texto`, `der` (lo que va a su derecha) y `button` (o `null`). Con botón, tocarlo llega
  como `clicked` con `layer: "vistazo"`;
- `pista`, y `avance`: con él, la app pone debajo el plan o el tablero de la pestaña.

Se pueden omitir `campos`, `sub`, `medidor`, `cifras`, `renglones`, `pista`, `avance`, `der` y `button`.

```json
{"t":"vistazos","pane":"4127-3","vistazos":[{"id":"ctx","campos":[0],"rotulo":"Contexto","titulo":"47 % usado","sub":"kiosko-api · claude","medidor":0.47,"cifras":[{"nombre":"libre","valor":"106 k"}],"renglones":[{"texto":"Abrir el panel del agente","der":"⌘J","button":"agent-panel"}],"pista":"","avance":true},{"id":"modelo","campos":[1],"rotulo":"Modelo","titulo":"Opus 5.5","pista":"Una sesión de Claude Code en la terminal."}]}
{"t":"vistazos","pane":"4127-3","vistazos":[]}
```

## Valores

| Tipo | Valores |
|---|---|
| `RunState` | `"idle"`, `"working"`, `"done"`, `"blocked"`, `"error"` |
| `BlockedKind` | `"none"`, `"permission"`, `"question"`, `"auth"` |
| `Clase` | `"permiso"`, `"pregunta"`, `"termino"`: de qué es un aviso |
| `Anchor` | `"footer"`, `{"pane":"<TSUBA_PANE>"}`, `"center"` |
| `Tone` | `"ink"`, `"dim"`, `"accent"`, `"rust"`, `"amber"`, `"green"`: los colores de la app (abajo) |
| `Slot` | `"middle"` (tras Worktrees), `"bottom"` (antes de la Mesa): dónde va una sección del panel del proyecto |
| `Load` | `"ready"`, `"loading"`, `{"failed":{"retry":"<botón>"}}`: si una mitad de la capa partida tiene qué mostrar |

**Los tonos.** Un `Tone` dice qué significa el texto; el color lo pone el tema de la app:

| Tono | Para qué |
|---|---|
| `ink` | el texto normal, en tinta |
| `dim` | lo secundario: etiquetas, notas, lo que todavía no dice nada |
| `accent` | el acento de texto: el paso o la tarea en curso. Una CI que corre va en `dim`, como la manda tsuba-github |
| `rust` | peligro: lo que falló |
| `amber` | lo que espera o pide atención; también el paso de un agente que falló |
| `green` | lo que salió bien |

`accent` y `rust` pueden verse iguales, según el tema: se elige por lo que significa, no por cómo se ve. Un tono que
la app no conoce se lee como `ink`, y el resto del mensaje se dibuja igual. Una app anterior a `accent` no hace eso:
descarta la línea entera que lo traiga, con toda su capa. La versión sigue siendo 1.

En la ficha, `working` es un punto relleno en el acento del tema (o en su rojo brillante, si el acento se confunde con
el verde), `blocked` un contorno ámbar, `done` un punto verde, `error` un contorno en el color de peligro e `idle` no
dibuja nada.

## Lo que deja tsuba-agentes para otros

**Los límites de Claude por cuenta.** `tsuba-agentes linea`, la línea de estado que el `claude` de los paneles le pone a
Claude Code encima de la de la persona, anota los límites de 5 h y 7 d de la cuenta con la que Claude Code tiene sesión
(`oauthAccount.accountUuid` de su `.claude.json`: `$CLAUDE_CONFIG_DIR/.claude.json`, o `~/.claude.json`). Lo hace en
cada corrida, antes de correr la línea original, así que sirve aunque la app esté cerrada. Lo lee Kandy, junto con el
`claude-limits-<accountUuid>.json` de Raccoon, y se queda con lo más nuevo de cada cuenta. **La ruta y la forma son un
contrato con Kandy: no cambian sin avisarle.**

- **Ruta:** `<carpeta de estado>/agentes/cuentas/<accountUuid>.json`. La carpeta de estado es la del panel donde corre
  Claude Code: `TSUBA_STATE_DIR` si es una ruta absoluta; si no, `$XDG_STATE_HOME/tsuba` si esa variable es una ruta
  absoluta; si no, `~/.local/state/tsuba`. Una sesión de Claude Code en un panel de una build de desarrollo escribe en
  `…/tsuba-dev/agentes/cuentas/`. El archivo es 0600 y la carpeta 0700. Se escribe entero o nada (un temporal y
  `rename`).
- **Forma:** la del archivo de Raccoon, con el nombre de la cuenta. `at` es la hora de la captura en segundos desde
  1970, con decimales; `limits` va ordenado por `minutes` (300 y 10080); `resets` es la hora de reinicio en segundos y
  falta si Claude Code no la dijo; `used` va de 0 a 100, sin recortar: si Claude Code dice más de 100, pasa de 100. Ni
  el correo ni otra clave de `oauthAccount`.

  ```json
  {"at":1795035639.377048,"name":"Ana","limits":[{"minutes":300,"resets":1795050000,"used":12.3},{"minutes":10080,"resets":1795330800,"used":69.0}]}
  ```

- **Cuándo cambia:** solo si una ventana que dice la captura cambia lo guardado, o si cambió el nombre (entonces con
  el `at` que tenía), y solo con una lectura igual o más nueva que la guardada. Si nada de eso pasa, el archivo no se toca y `at` no se mueve. Nunca se
  escribe con `limits` vacío. Cada sesión dice los límites de su última respuesta, así que cada ventana se junta con la
  guardada así:
  - una ventana ya reiniciada (`resets` ≤ ahora) no se escribe; si estaba guardada, se quita con la próxima escritura
    (quitarla no basta para escribir);
  - con el mismo `resets`, o sin él en alguna de las dos, queda el `used` más alto, salvo que la sesión acabe de
    responder (su transcripción se escribió menos de 120 s antes de la captura): entonces lo que dice es lo que hay,
    aunque sea menos;
  - con otro `resets` (todavía por llegar), la dicha toma su lugar;
  - una ventana que la captura no trae se queda como estaba.
- **Qué se descarta** tras un `/login`, porque una sesión dice los límites de su última respuesta: todo lo de una sesión
  cuya transcripción se escribió antes del login, y la ventana cuya hora de reinicio es la de esa misma ventana de la
  cuenta de antes. Para saberlo, `agentes/cuentas/logins.json` guarda por cada `.claude.json` su cuenta, desde cuándo
  (`profileFetchedAt`) y la de antes: `{"<ruta del .claude.json>": {"account": "<uuid>", "since": <s>, "outgoing":
  "<uuid>" | null}}`. Ese archivo es de `tsuba-agentes`, no del contrato.

**El avance de un plan.** `tsuba-agentes avance` guarda en qué va el plan que corre un agente, y el plugin lo vuelve la
tarjeta de `plan_card`. El skill `tsuba:avance` del plugin (`paneles/tsuba/skills/avance`) le dice a un agente cuándo
usarlo. Con el plan entero por el stdin, lo guarda o lo reemplaza:

```sh
tsuba-agentes avance --plan 2026-12-11-github <<'FIN'
{"title": "GitHub", "plans": [{"name": "GitHub, nativo", "plan": "docs/plans/2026-12-11-v1-7-github.md",
  "worktree": "/Users/ana/Sites/tsuba-barra", "branch": "plan-7-github", "tasks": [
    {"n": 1, "title": "El protocolo crece", "state": "pending"},
    {"n": 2, "title": "El cliente HTTP", "state": "pending"}]}]}
FIN
```

Con `--n` y `--state`, cambia una tarea:

```sh
tsuba-agentes avance --plan 2026-12-11-github --n 1 --state approved --sha e280bd3
tsuba-agentes avance --plan 2026-12-11-github --n 2 --state blocked --note "¿ureq o reqwest?"
```

- **Ruta:** `<carpeta de estado>/avance/<id>.json`, con la carpeta de estado de arriba. El id lleva solo letras, números,
  «-» y «_», hasta 128. El archivo es 0600 y la carpeta 0700. Se escribe entero o nada, y dos avisos a la vez van uno
  tras otro.
- **Forma:** la del contrato de Raccoon (`docs/avance-contrato.md` en su repo): `title`, `updated`, `session` y `plans`,
  cada uno con `name`, `plan`, `worktree`, `branch` y `tasks` (`n`, `title`, `state`, `started`, `finished`, `sha` y
  `note`). Lo que Tsuba no conoce se guarda y no se lee. Se leen hasta 1 MiB, 16 planes por archivo y 64 tareas por plan.
- **Lo que pone el comando:** `updated`; `session`, si corre en una sesión de Claude Code; y de cada tarea, su `started`
  cuando deja `pending` y su `finished` al pasar a `approved`. Las horas que trae el contrato se respetan; las que no
  trae, y el `sha`, son las que esa tarea ya tenía. Lo que no se sabe no se inventa: una tarea que se aprueba sin haber
  empezado no dice cuánto tardó. Al cambiar una tarea, la `note` que no se repite se quita.
- **En qué panel sale:** solo en el del agente que lleva el plan. Es el de la `session`, que el plugin conoce por la
  línea de estado de Tsuba (la que pone el `claude` de los paneles); si no la conoce o ya no está abierta, el primero
  que corra un agente en la carpeta `worktree`. Al pasar un mando, sus planes son de la sesión que lo tomó, aunque el
  archivo diga la de antes.
- **Al instante:** después de escribir, el comando se conecta a `agentes/avance.sock` (0600) y el plugin relee la
  carpeta. Por el socket no viaja nada. Si nadie contesta en 200 ms, sigue: el plugin también revisa cada 2 s.
- **Los de Raccoon:** el plugin lee además `~/.local/state/raccoon/progress/` y su `archivo/`, y nunca escribe ahí.
- **Salida:** 2 si no entiende los argumentos; si no, 0 aunque no haya podido, y lo dice en los errores. Cambiar una tarea
  de un archivo con varios planes no se puede: va el contrato entero.
- **Cuánto se ve:** hasta 24 h después de su último cambio. En el tablero de un mando, mientras se vea el tablero.

**El mando.** `tsuba-agentes taisho` guarda quién dirige unos planes y cómo le pasa el mando a otro agente, y el plugin lo
vuelve el tablero de `taisho_card`. El skill `tsuba:taisho` del plugin le dice a un agente cuándo usar cada
forma. Corre en una sesión de Claude Code; con el contrato por el stdin, crea el mando o le cambia el título y los planes:

```sh
tsuba-agentes taisho --mando 2026-12-12-kiosko <<'FIN'
{"title": "Kiosko, la caja", "plans": ["2026-12-12-corte", "2026-12-12-recibos"]}
FIN
```

- **Ruta:** `<carpeta de estado>/taisho/<id>.json`, con las reglas de `avance` para el id, los permisos y la escritura. El
  traspaso que escribe quien se va queda junto, en `<id>.md`.
- **Forma:** las horas van en segundos desde la época. `root` es la carpeta del proyecto; `session`, la sesión que manda, y
  `antes`, las que mandaron antes; `plans`, hasta 16 ids de `avance`, en su orden y sin repetir; `tomado`, cuándo lo tomó
  la que manda, o `null` si lo creó ella; y `relevo`, solo mientras se ofrece: el `traspaso`, `desde` cuándo y si ya está
  `vencido`.

  ```json
  {"title":"Kiosko, la caja","root":"/Users/ana/Sites/kiosko-api","session":"00000000-0000-4000-8000-000000000001","antes":[],"plans":["2026-12-12-corte","2026-12-12-recibos"],"started":1797100000,"updated":1797112000,"tomado":null,"relevo":{"traspaso":"/Users/ana/.local/state/tsuba/taisho/2026-12-12-kiosko.md","desde":1797112000,"vencido":false}}
  ```

- **A quién se eligió:** va aparte, en `taisho/eleccion/<id>.json`: `desde`, el del relevo que contesta (con otro no cuenta),
  `at`, cuándo se eligió, y `a`: `{"t":"nuevo"}`, `{"t":"agente","session":…,"name":…,"dir":…}` o `{"t":"nadie"}`. La guarda
  el plugin con el primer clic del tablero que valga: los que siguen no cuentan, salvo después de `nadie` o si pasan 10
  minutos sin que el elegido tome el mando. Con `nuevo` abre además una pestaña en `root` (`open_tab`) con el comando
  escrito, que espera el Enter de la persona.
- **Si nadie elige:** a los 10 minutos el relevo queda `vencido` y el plugin que tiene el panel de quien manda elige al
  agente libre con más contexto, si le queda al menos la mitad; si no hay, a `nadie`. Sin ese panel no elige, y a los 10
  segundos `--relevo` contesta `nadie`. Después de `nadie`, `--relevo` no termina: ofrece el mando otra vez, con otro
  `desde` y otros 10 minutos, y el tablero sigue ofreciendo.
- **Si el elegido no lo toma:** a los 10 minutos el tablero vuelve a ofrecer. Por esa misma oferta el plugin no elige otra
  vez: solo la persona, o un `--relevo` nuevo.
- **En qué panel sale:** en el de la `session`, que el plugin conoce por la línea de estado de Tsuba; sin ella, en ninguno.
  Si una sesión lleva varios mandos, sale el que ofrece el relevo, para que la oferta se vea; si no, el que cambió después
  de los que llevan planes; uno sin planes sale solo si no hay otro.
- **Sin la línea de estado de Tsuba** (Claude Code abierto fuera de un panel, o con la ruta completa de `claude` o un
  alias): `--vigila` tampoco puede avisar que queda poco contexto. Al crear el mando o tomarlo, el comando lo dice en la
  salida; se arregla abriendo Claude Code con `claude` en un panel de Tsuba.
- **Tomar lo que no se ofrece:** `--tomar` sale con 1. `--tomar --sin-relevo` va solo si la persona lo pide porque quien
  mandaba ya no está.
- **Cuánto se ve:** hasta 24 h después del último cambio del mando o de alguno de sus planes. Mientras tanto salen todos,
  también los que terminaron hace más.
- **A quién se ofrece:** a las sesiones de Claude Code abiertas en Tsuba que dicen su contexto y trabajan en el mismo
  repositorio que `root`, worktrees incluidos; si `root` no está en uno, en esa carpeta o adentro. Primero las libres, de la
  que tiene más contexto a la que menos. Va como ocupada la que trabaja o espera algo; la que dirige otro mando con algún
  plan sin terminar o sin avisos; la que dirige un plan sin terminar que cambió en las últimas 24 h y que no entregó; y la
  que se eligió para otro mando, hasta que pasan 10 minutos o se retira esa oferta. Si lo toma, sigue ocupada, porque ya lo
  dirige. Su nombre sale de `sessions/*.json`, en la carpeta de Claude Code; sin él, es el de su carpeta.

**Lo que hacen los agentes, por dentro.** `tsuba-agentes dentro` es un hook de Claude Code: guarda qué hace cada
sesión y cada uno de sus subagentes, lo que les encarga y lo que le contestan. El plugin lo vuelve los `agents` y el
`thread` de `plan_card` y `taisho_card`. Lo pone el plugin `tsuba` (`paneles/tsuba/hooks/hooks.json`) en `PreToolUse`,
`PostToolUse`, `SubagentStart` y `SubagentStop`, sin matcher, en segundo plano (`"async": true`, `"timeout": 10`: no
detiene a Claude Code) y con una guarda, para que sin `TSUBA_AGENTES` (que solo traen los paneles) no arranque nada:

```sh
if [ -n "${TSUBA_AGENTES-}" ]; then exec "$TSUBA_AGENTES" dentro --plugin; else cat >/dev/null; fi
```

Con `--plugin`, mientras quede una instalación de antes con el mismo hook de Tsuba en el `settings.json` de la carpeta
de Claude, este se hace a un lado y lo guarda el de antes: nada se guarda dos veces. Lo mismo hacen `pide`, `pregunta` y
`contestada` del plugin.

- **Salida:** siempre 0, sin escribir nada y callando sus pánicos. Sin `TSUBA_PANE`, o vacía, tampoco guarda nada.
- **Ruta:** `<carpeta de estado>/agentes/dentro/<session_id>.json`, uno por sesión, con la carpeta de estado de arriba.
  El archivo es 0600 y la carpeta 0700. Los hooks llegan a la vez, cada uno en su proceso: con la carpeta bloqueada van
  uno tras otro, y cada uno escribe el archivo entero o nada (un temporal y `rename`).
- **Qué guarda:** de la sesión, su panel, su carpeta, su transcript y cuánto medía al verla (los tokens se cuentan desde
  ahí), cuándo empezó y su última actividad. De ella y de cada subagente, lo que hace ahora: un verbo (`corre`, `lee`,
  `escribe`, `busca`, `encarga`, `manda`, `entrega` o `usa`), el `tool_use_id` de esa herramienta y su argumento en una
  línea de hasta 120 caracteres. El argumento es, según la herramienta: de `Bash`, el primer renglón del comando, tal
  como viene; una ruta (relativa a su carpeta si está dentro); el patrón de `Grep` o `Glob`; la consulta de `WebSearch`;
  de `WebFetch`, solo el host; la descripción de `Agent`; el destino de `SendMessage`; el nombre del skill; y de las
  demás, el nombre de la herramienta (de una MCP, sin su servidor). De cada subagente, además, su tipo, su nombre y su
  descripción, de hasta 120 bytes; su etiqueta; su carpeta; sus horas; su transcript; el `tool_use_id` de su `Agent` y
  si corre en segundo plano; y su encargo y su informe, de hasta 1 KB cada uno. Aparte del hilo, los `encargos`: de
  cada `Agent` que lanza la sesión, su `tool_use_id`, su tipo, su nombre y su descripción (hasta 120 bytes) y su
  `prompt` (hasta `MAX_MSG`). El hilo: los encargos (`Agent.prompt`), los mensajes (`SendMessage.message`) y los
  informes (`SubagentHandback.message`, el `last_assistant_message` del `SubagentStop` o el resultado de `Agent`), cada
  uno de hasta `MAX_MSG` (4096) bytes, con quién lo manda y a quién (hasta 120 bytes). Y los `tool_use_id` de las
  herramientas que ya terminaron. Los topes incluyen el «…» del corte.
- **Qué no guarda:** nada más de las herramientas. Ni lo que se escribe (`content`, `new_string`, `old_string`…), ni sus
  respuestas (de la de `Agent`, solo el informe, el subagente y si quedó en segundo plano), ni los renglones de un
  comando después del primero, ni el usuario, la contraseña, el puerto, la ruta o la consulta de una dirección, ni los
  argumentos de un skill o de una herramienta MCP. Tampoco caracteres de control, salvo los saltos de línea y los
  tabuladores.
- **Topes:** hasta 40 mensajes en el hilo, los últimos; 48 subagentes, y al pasar se van primero los terminados más
  viejos; 16 encargos; 128 `tool_use_id` de herramientas que terminaron. Una sesión que pasaría de 1 MiB no se escribe:
  se queda la de antes. Del stdin se leen hasta 16 MiB, y un evento más grande se descarta.
- **Al instante:** después de intentar guardar, el hook se conecta a `agentes/avance.sock`, como `avance`, y el plugin
  relee. Si nadie contesta en 200 ms, sigue.
- **Cuánto se ve:** el plugin lee las sesiones que cambiaron en las últimas 24 h. Al empezar a leer borra las que llevan
  más de 7 días sin cambios, también los temporales que dejó un hook que murió a media escritura.
- **A qué plan va cada agente:** una sesión, a los planes que dirige (su `session` en `avance`). Un subagente, al plan
  de su etiqueta: la línea `plan: <id> · tarea: <n>` de su encargo, con el id de `tsuba-agentes avance --plan` y su
  tarea. El skill `tsuba:taisho` la pide en el primer renglón; se lee en cualquiera. Es solo etiqueta: lo que
  hace sale de los hooks. Si el archivo lleva varios planes, va al único que tiene la tarea `<n>`; una etiqueta que no
  da con un plan no lo pone en ninguno. Sin etiqueta, va al único plan vivo (le falta algo y cambió en las últimas
  24 h) que dirige su sesión, y si dirige varios, a ninguno: no se adivina.

  ```text
  plan: 2026-12-12-corte · tarea: 4
  Cuenta el efectivo al cerrar la caja…
  ```

**Los agentes de ahora.** El plugin deja en qué anda cada agente para lo que se dibuja fuera de Tsuba, como una barra del
escritorio (la lee el módulo de Tsuba de Kizami). **La ruta y la forma son un contrato con ella.**

- **Ruta:** `<carpeta de estado>/agentes/ahora.json`, 0600, escrito entero o nada y solo si algo cambió. Con dos Tsubas
  abiertas en la misma carpeta, lo escribe la primera. Al cerrarse Tsuba queda con `agentes` vacío; si se cae, queda como
  estaba hasta que se vuelva a abrir.
- **Forma:** `comando` es el `tsuba-agentes` de esa app, o `null`. Cada agente trae su `pane`; `nombre`, el de su
  carpeta; `agente`, `"claude"` o `"codex"`; `estado` y `desde` cuándo, en segundos desde la época; `dice`, en un renglón
  de hasta 200 bytes, lo que espera, lo que hace o lo último que dijo; `contexto`, de 0 a 100 o `null`; y el `plan` que
  lleva, o `null`.

  ```json
  {"comando":"/home/ana/.local/lib/tsuba/tsuba-agentes","agentes":[{"pane":"4127-3","nombre":"kiosko","agente":"claude","estado":"trabaja","desde":1797001381,"dice":"corre cargo test","contexto":34,"plan":{"nombre":"Corte de caja","hechas":2,"total":7}}]}
  ```

- **`estado`:** `espera` (pide permiso o pregunta), `error`, `trabaja`, `listo` (terminó y la persona no lo ha visto) o
  `reposo`. `listo` y `error` pasan a `reposo` cuando la persona ve ese panel.
- **Ir a uno:** `tsuba-agentes ir <pane>` trae Tsuba al frente en ese panel, por `pagina.sock`. Es para el clic de la
  persona: a diferencia de `pagina`, sí cambia de pestaña. Sale con 1 si Tsuba no está abierta o el panel ya se cerró.

**Una página.** `tsuba-agentes pagina` abre algo en el explorador de la pestaña del agente y le enseña cómo quedó. El skill
`tsuba:pagina` del plugin le dice cuándo usarlo. No da clics ni escribe en la página.

```sh
tsuba-agentes pagina bocetos/caja.html      # o https://…, o localhost:3000
tsuba-agentes pagina captura --a caja.png   # sin --a, imprime la ruta de la que guardó la app
tsuba-agentes pagina texto
tsuba-agentes pagina consola
```

- **No pasa por el plugin:** le habla a la app por `<carpeta de estado>/pagina.sock`, con permisos 0600 y la carpeta en 0700.
  Así, ningún plugin puede pedir lo que hay en una página. Va un pedido por conexión, en una línea JSON, y una respuesta
  (`tsuba_plugin::pagina`). Siempre contesta, a lo más en 10 s.
- **En qué pestaña:** la del panel que dice `TSUBA_PANE`. Es una variable: evita errores, no es un muro. Lo que cuida a la
  persona es lo que sigue, que no depende de ella.
- **Qué abre:** una página, desde la carpeta donde corre el comando, o una dirección entera, `http` o `https`; las de esta
  Mac (`localhost:3000`) van sin esquema. Ningún otro archivo, ni `javascript:`, `data:`, `file:` u otras apps. Una página
  es un archivo cuyo nombre termina en `.html` o `.htm`, mirado una sola vez: si es un enlace simbólico, el del archivo al
  que lleva, que se abre sin seguir otro enlace; y con un solo nombre en el disco, porque un enlace duro puede llamarse como
  quiera. Solo se mira el nombre, no lo que dice. Hasta ahí llega:
  - Un boceto suelto (el que está en la carpeta de la casa, que la página no puede leer) lo lee la app del mismo archivo
    que revisó.
  - Uno con carpeta lo vuelve a leer WebKit por su ruta, y la página lee su carpeta entera: lo que cargue de ahí no se
    revisa. Un enlace duro ahí dentro a un archivo de fuera se puede ver, y cambiar el archivo justo después de revisarlo
    tampoco se impide: un boceto con carpeta es tan seguro como lo que hay en ella.
- **No interrumpe:** no cambia de pestaña, y la página no le quita las teclas a la terminal: ni al abrirse ni con
  `autofocus` o `focus()`. Solo las toma con un clic de la persona en ella, o si Tsuba se las da. Si la persona tiene el
  foco en esa página, escribe en su dirección o lee en ella un sitio que abrió ella, contesta que está ocupada y no abre
  nada nuevo; tener el foco no impide `captura`, `texto` ni `consola`. Si la escondió con ⌘⇧B, solo algo distinto la trae
  de vuelta.
- **Qué puede ver:** lo que abrió un agente en esa pestaña (el mismo sitio, o aquel al que llevó esa carga, si fue ella la
  que llegó) y lo de esta Mac: archivos y `localhost`, que siempre cuenta como de aquí, aunque la persona haya entrado ahí
  a algo. Deja de ver la página entera, también lo de esta Mac, en cuanto la persona:
  - llega en ella a un sitio que no abrió el agente, por un enlace o porque la página fue sola;
  - abre desde la dirección o con ⌘+clic cualquier sitio de fuera de esta Mac, aunque sea uno que abrió el agente (un
    archivo que elige, no);
  - escribe, pega o suelta algo en un sitio de fuera, aunque sea en un marco. Lo nota la vista de la página, no solo los
    guiones de cada marco: cuenta también en un marco sin guiones (`sandbox` sin `allow-scripts`). Un marco `about:blank`
    cuenta como el sitio que lo creó, y en una página de esta Mac, un marco de otro origen sin guiones cuenta como de
    fuera. Recorrerla (flechas, avance de página, inicio y fin, Tab, Esc) y los atajos con ⌘ no son escribir; borrar,
    también con ⌘, sí. Una tecla de función en un campo cuenta como escribir.

  Un clic dentro del mismo sitio no cambia de dueño. Lo que no se nota: entrar a una cuenta sin teclear ni ir a otro sitio
  (un código QR, una llave de acceso) en un sitio que abrió el agente; y, en una página de esta Mac, escribir en un marco
  sin guiones que está dentro de un marco de otro sitio, o en uno de otro sitio que se quedó sin guiones sin decirlo en su
  atributo (porque se lo pide su servidor, o porque la página se lo quitó después de cargarlo). Las páginas de esta Mac
  las hace el agente y no llevan cookies de nadie. Para volver a ver algo, hay que abrirlo otra vez:
  nace una página nueva.
- **Sin cookies de nadie:** un sitio de fuera siempre se abre en una página nueva, con la memoria vacía.
- **Las capturas** quedan en `<carpeta de estado>/paginas/`, solo para su dueño; se guardan las últimas 20. La copia de `--a`
  la hace el comando, con sus permisos.
- **La consola** va desde la primera línea de la página y se vacía al navegar, también al volver con Atrás a una página que
  guardó la caché: hasta 1 000 líneas y 200 errores del marco principal, de hasta 2 000 caracteres cada una. Lo que escribe
  se convierte sin llamar a su `toJSON` ni a sus getters, hasta 3 niveles y 50 llaves; pasado el tope de líneas, ya no se
  mira. Una página solo lo notaría leyendo `console.log.toString()` o escribiendo un `Proxy`, que nota que se le mira.
- **En Linux** no hay explorador: abre el navegador del sistema, y lo demás dice que ahí no se puede.
