<div align="center">

<img src="docs/media/portada.png" alt="Tsuba. La guarda entre tu mano y el filo. Un samurái con casco de cuernos y máscara, grabado en hueso sobre negro" width="100%" />

<br />

[English](README.md) &middot; **Español**

**鍔** &middot; La *tsuba* es la guarda de la katana: separa la mano del filo.<br />
Esta es una terminal para trabajar con agentes sin perderlos de vista.

<kbd>[Instalar](#-instalar-en-la-mac)</kbd> &middot; <kbd>[Atajos](#-atajos)</kbd> &middot; <kbd>[Claude Code](#-claude-code)</kbd> &middot; <kbd>[Compilar](#-compilar)</kbd> &middot; <kbd>[Plugins](docs/plugins.md)</kbd>

</div>

<table>
  <tr>
    <td width="33%" valign="top"><img src="docs/media/proyecto.png" alt="El panel de un proyecto: los agentes que corren, sus worktrees, el uso del día y sus comandos" width="100%" /><br /><sub><b>El proyecto.</b> Sus agentes, sus worktrees, el uso de hoy y los comandos del repo.</sub></td>
    <td width="33%" valign="top"><img src="docs/media/cajon.png" alt="El cajón: los proyectos y sus worktrees, con un campo para buscar" width="100%" /><br /><sub><b>El cajón.</b> De un proyecto a otro, o a un worktree, sin soltar el teclado.</sub></td>
    <td width="33%" valign="top"><img src="docs/media/plan.png" alt="La tarjeta del plan: la tarea que corre, las hechas y cuánto tardó cada una" width="100%" /><br /><sub><b>El plan del agente.</b> En qué tarea va, cuáles ya hizo y si te está esperando.</sub></td>
  </tr>
</table>

<div align="center"><sub>Imágenes dibujadas por la propia app, con datos de ejemplo.</sub></div>

## // Qué es

Tsuba es negro, hueso y óxido. La terminal ocupa casi todo, y lo demás aparece cuando lo pides: un proyecto, un
permiso, un pull request. Cada proyecto tiene su kanji en el riel, su lema y su grabado.

Debajo hay una terminal completa, hecha en Rust sobre Iced y libghostty.

- **Los agentes, a la vista.** Cada pestaña dice si Claude Code o Codex trabaja, terminó o te espera. Los permisos de
  Claude Code se contestan desde su panel.
- **Las terminales siguen vivas.** Corren en un proceso aparte: cierra Tsuba, vuelve a abrirla y todo sigue como lo
  dejaste.
- **GitHub, sin abrir el navegador.** Los pull requests y los issues del proyecto, con su CI y sus revisiones.
- **Español e inglés.** La app para Mac viene en los dos; compilada por ti, sigue el idioma del sistema. Algunos textos
  todavía salen solo en español.

| | Estado |
|---|---|
| **Mac** con chip de Apple | En uso diario |
| **Linux** con Hyprland | Compila; falta probarla en una máquina de verdad |

## // Instalar en la Mac

Para Macs con chip de Apple (M1 o posterior).

1. Baja `Tsuba-<versión>-mac-arm64-es.zip` de [Releases](../../releases/latest) y ábrelo. El que termina en `-en` es la
   app en inglés.
2. Arrastra `Tsuba.app` a Aplicaciones y ábrela. macOS va a decir que no pudo verificarla, porque todavía no lleva firma
   de Apple: elige «Listo», sin mandarla a la basura.
3. En Ajustes del Sistema → Privacidad y seguridad, baja hasta el aviso de Tsuba y elige «Abrir de todos modos». Se hace
   una vez por versión.

## // Atajos

| | Mac | Linux |
|---|---|---|
| Buscar cualquier cosa | `⌘K` | `Ctrl+Shift+P` |
| Ir a un proyecto o worktree | `⌘P` | `Ctrl+Shift+O` |
| Panel del proyecto | `⌘⇧G` | `Ctrl+Shift+G` |
| Panel del agente | `⌘J` | `Ctrl+Shift+J` |
| Plan del agente | `⌘⇧E` | `Ctrl+Shift+E` |
| Explorador junto a la terminal | `⌘⇧B` | — |
| Consumo de los agentes | `⌘⇧U` | `Ctrl+Shift+U` |
| Pull requests · issues | `⌃⌘P` · `⌃⌘I` | `Ctrl+Alt+P` · `Ctrl+Alt+I` |
| Mover la pestaña | `⌘⇧←` · `⌘⇧→` | `Ctrl+Shift+RePág` · `Ctrl+Shift+AvPág` |
| Pestaña nueva · cerrar panel | `⌘T` · `⌘W` | `Ctrl+Shift+T` · `Ctrl+Shift+W` |
| Dividir a la derecha · abajo | `⌥↩` · `⌥⇧↩` | `Alt+Enter` · `Alt+Shift+Enter` |
| Mover el foco | `⌥H J K L` | `Alt+H J K L` |
| Ajustes | `⌘,` | `Ctrl+,` |
| Todos los atajos | `⌘/` | `Ctrl+/` |

## // Claude Code

`tsuba-agentes` conecta dos cosas de Claude Code con Tsuba: su línea de estado, de donde sale el uso, y sus permisos, que
se contestan en el panel del agente. El comando muestra el cambio en `settings.json` y pregunta antes de escribirlo:

```sh
mkdir -p ~/.local/bin
cp /Applications/Tsuba.app/Contents/MacOS/tsuba-agentes ~/.local/bin/
~/.local/bin/tsuba-agentes instalar      # «desinstalar» lo deshace
```

Para que un agente diga en qué va su plan, copia el skill:
`mkdir -p ~/.claude/skills && cp -R skills/tsuba-avance ~/.claude/skills/`. Lo explica [`docs/plugins.md`](docs/plugins.md),
en «El avance de un plan». Para que uno dirija varios planes y le pase el mando a otro cuando le quede poco contexto, copia
también el taisho: `cp -R skills/tsuba-taisho ~/.claude/skills/`. Y para que te enseñe un boceto en el explorador y lo
revise antes de avisarte, `cp -R skills/tsuba-pagina ~/.claude/skills/`: ve lo que él abrió y lo de esta Mac (archivos y
`localhost`), y deja de ver una página en cuanto escribes en un sitio de fuera o vas a otro. Entrar sin teclear (un
código QR, una llave de acceso) en un sitio que él abrió no se nota. Si ya tenías `tsuba-agentes` en `~/.local/bin`,
cópialo otra vez: el de antes no trae `taisho` ni `pagina`.

## // GitHub

En Ajustes → GitHub. Si ya entraste con `gh` (2.81 o posterior), elige tu cuenta en «Usar la sesión de gh»; si no, pega un
token. Se guarda en el llavero del sistema (en Linux, con `secret-tool`), y «Desvincular» lo borra de ahí.

- Un token clásico necesita `repo` y `read:org`.
- Uno fine-grained necesita, en los repos que quieras ver: Pull requests y Contents (de lectura y escritura), Issues,
  Checks y Metadata (de lectura).

«Copiar y abrir GitHub» sale apagado mientras Tsuba no esté registrada como app en GitHub. El proyecto se reconoce por su
`origin` de `github.com`, por SSH o HTTPS; un alias de `~/.ssh/config` no se reconoce.

## // Configuración

Casi todo se cambia en Ajustes (`⌘,`). Se guarda en `~/.config/tsuba/tsuba.toml`:

```toml
[font]
family = "JetBrains Mono"
size = 13.5         # de 6 a 72

[look]
theme = "hueso"     # el de fábrica, o uno de ~/.config/raccoon/themes
opacity = 0.86      # de 0.55 a 1
```

Los plugins que arrancan van en `[plugins]`; sin esa sección, `tsuba-agentes` y `tsuba-github`.

## // Compilar

Hacen falta Rust y Zig 0.16.

```sh
scripts/vt.sh mac                           # o linux: compila libghostty-vt
cargo build --release --workspace           # la app y sus tres compañeros, en target/release/
target/release/tsuba

scripts/mac/instalar.sh es_MX.UTF-8         # la pone en /Applications
scripts/mac/empaquetar.sh es_MX.UTF-8       # el .zip para repartirla
```

Los cuatro binarios tienen que salir de la misma compilación: si no, las terminales no se conservan al salir. Para Linux
desde la Mac: `scripts/vt.sh linux` y `cargo zigbuild --release --target x86_64-unknown-linux-gnu --workspace`. Las reglas
para Hyprland están en [`scripts/linux/tsuba.conf`](scripts/linux/tsuba.conf).

| Crate | Qué hace |
|---|---|
| `tsuba` | La app: la ventana, las pestañas, los paneles y los atajos |
| `tsuba-term` | libghostty-vt y cada panel, en su propio hilo. No depende de Iced |
| `tsuba-sesion` | El proceso que guarda las terminales vivas ([cómo](docs/sesiones.md)) |
| `tsuba-plugin` | El protocolo de plugins: líneas JSON con versión ([cómo](docs/plugins.md)) |
| `tsuba-agentes` | El plugin de Claude Code y Codex |
| `tsuba-github` | El plugin de GitHub |

## // Arte y licencia

El código es [MIT](LICENSE). Siete grabados salen de obras de dominio público del Metropolitan Museum of Art y seis de
imágenes propias, generadas con Gemini; [`FUENTES.md`](crates/tsuba/assets/arte/FUENTES.md) dice de dónde viene cada uno.
Las letras son Fraunces, Space Grotesk y Space Mono, con licencia OFL.

El aire de tinta y papel le debe mucho a [Ryoku](https://ryoku.dev).
