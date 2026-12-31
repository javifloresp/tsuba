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
| **Linux** con Hyprland | En uso con Ryoku; se [instala](#-instalar-en-linux) con un `.tar.gz` y le falta el explorador |
| **Windows** | Todavía no: las terminales dependen de sockets y procesos de Unix |

## // Instalar en la Mac

Para Macs con chip de Apple (M1 o posterior).

1. Baja `Tsuba-<versión>-mac-arm64-es.zip` de [Releases](../../releases/latest) y ábrelo. El que termina en `-en` es la
   app en inglés.
2. Arrastra `Tsuba.app` a Aplicaciones y ábrela. macOS va a decir que no pudo verificarla, porque todavía no lleva firma
   de Apple: elige «Listo», sin mandarla a la basura.
3. En Ajustes del Sistema → Privacidad y seguridad, baja hasta el aviso de Tsuba y elige «Abrir de todos modos». Se hace
   una vez por versión.

## // Instalar en Linux

Descarga `Tsuba-<versión>-linux-x86_64.tar.gz` de [Releases](../../releases/latest). Necesita glibc 2.35 o posterior (Ubuntu
22.04 en adelante) y un controlador gráfico con Vulkan u OpenGL. Se usa en Hyprland 0.57, con Ryoku; en otros escritorios no se ha probado.

```sh
tar -xzf Tsuba-*-linux-x86_64.tar.gz
Tsuba-*-linux-x86_64/instalar.sh            # en ~/.local, sin sudo; para actualizar, corre el de la versión nueva
```

- Deja los cinco binarios y `paneles` juntos en esa carpeta. Si copias `claude` a `~/.local/bin`, el de Tsuba puede tapar
  al tuyo también fuera de Tsuba.
- **Reglas de Hyprland.** Quitan el borde y hacen flotar los Ajustes y los avisos. Con la configuración en Lua (0.57),
  pega [`tsuba.lua`](scripts/linux/tsuba.lua) al final de `~/.config/hypr/user.lua`; con la de antes (0.56), usa
  [`tsuba.conf`](scripts/linux/tsuba.conf), que no trae las de los avisos.
- **Los agentes en tu barra.** Tsuba deja en un archivo qué hace cada agente, para que lo muestre una barra del escritorio.
  Ya lo hace Kizami, de [ryoku-bars](https://github.com/javifloresp/ryoku-bars); el formato está en
  [`docs/plugins.md`](docs/plugins.md).
- Abrir una carpeta con el selector necesita `zenity` o `kdialog`.

## // Comprobar una descarga

Desde la 0.4.0, GitHub compila cada versión desde este repo y la firma con [Sigstore](https://www.sigstore.dev), que es de
código abierto. Para comprobar que un archivo salió de aquí:

```sh
gh attestation verify Tsuba-*-linux-x86_64.tar.gz -R javifloresp/tsuba
```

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

No hay nada que copiar ni instalar. En los paneles de Tsuba, Claude Code (2.1.280 o posterior) carga el plugin `tsuba`
que viene dentro de la app, solo en esa sesión: los permisos y las preguntas se contestan en el panel del agente, la
tarjeta de un plan dice qué hacen sus agentes, y trae tres skills que Claude ofrece cuando vienen al caso:
`tsuba:avance` (dice en qué va un plan), `tsuba:taisho` (dirige varios planes y pasa el mando cuando le queda poco
contexto) y `tsuba:pagina` (abre un boceto en el explorador de la pestaña y lo revisa antes de avisarte). Con
`tsuba:pagina` ve lo que él abrió y lo de esta Mac (archivos y `localhost`), y deja de ver una página en cuanto escribes
en un sitio de fuera o vas a otro. Entrar sin teclear (un código QR, una llave de acceso) en un sitio que él abrió no se
nota. Lo explica [`docs/plugins.md`](docs/plugins.md).

En esos paneles, `claude` es uno mínimo de Tsuba que corre el tuyo con la línea de estado de Tsuba encima de la tuya:
ves la tuya igual y Tsuba lee de ahí el contexto, el costo y el consumo. Con zsh, la carpeta de Tsuba queda al frente del
`PATH` aunque tus archivos pongan otras delante; con otras shells, el `claude` de Tsuba gana solo si tus archivos no
ponen otro delante. Fuera de Tsuba nada cambia: Tsuba no escribe en la configuración global de Claude Code, salvo
«Quitar lo de antes» cuando lo pides.

- Llamar a `claude` con su ruta completa o con un alias se salta el mínimo: hay permisos y skills, y tu línea de estado
  se ve, pero no la de Tsuba: el pie no muestra contexto ni costo, y `--vigila` del taisho no avisa cuando queda poco
  contexto.
- En una zsh dentro de la del panel (`exec zsh`, tmux, screen), lo de Tsuba deja de ir al frente del `PATH`: si tus
  archivos ponen otro `claude` delante, pasa lo mismo.
- Lo que arrancas desde un panel hereda el entorno de Tsuba (un servidor de tmux, `code .`): un Claude Code abierto ahí
  puede cargar el plugin de Tsuba aunque esté fuera de Tsuba.
- Los paneles que ya estaban abiertos al actualizar Tsuba no tienen nada de esto: abre uno nuevo.
- Si instalaste una versión de antes (la línea de estado envuelta, los hooks, los skills `tsuba-*` o la copia de
  `tsuba-agentes` en `~/.local/bin`), Ajustes → Agentes lo muestra con «Quitar lo de antes»: lo deja en los respaldos de
  Tsuba, sin borrarlo. `tsuba-agentes desinstalar` hace lo mismo desde la terminal.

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
theme = "hueso"     # el de fábrica, otro de la app o uno tuyo
opacity = 0.86      # de 0.55 a 1

[cajon]
vim = false         # true: el cajón de proyectos abre en modo vista (j k g G l; i o / busca; Esc regresa)
pestanas = false    # true: bajo cada proyecto van sus pestañas, no sus worktrees

[avisos]
escritorio = false  # true, en Linux: los avisos de los agentes salen como notificaciones de tu escritorio
```

La app trae doce temas además de hueso. Los tuyos van en `~/.config/tsuba/themes`, un `.toml` por tema con los colores como
en Alacritty. Si cambia el archivo del tema puesto, Tsuba se recolorea sola: así puede seguir al fondo de pantalla.

Los plugins que arrancan van en `[plugins]`; sin esa sección, `tsuba-agentes` y `tsuba-github`.

## // Compilar

Hacen falta Rust y Zig 0.16.

```sh
scripts/vt.sh mac                           # o linux: compila libghostty-vt
cargo build --release --workspace           # la app y sus compañeros, en target/release/
target/release/tsuba

scripts/mac/instalar.sh es_MX.UTF-8         # la pone en /Applications
scripts/mac/empaquetar.sh es_MX.UTF-8       # el .zip para repartirla
scripts/linux/empaquetar.sh                 # el .tar.gz para repartirla
```

Los binarios tienen que salir de la misma compilación: si no, las terminales no se conservan al salir. Para Linux
desde la Mac: `scripts/vt.sh linux` y `cargo zigbuild --release --target x86_64-unknown-linux-gnu --workspace`.

| Crate | Qué hace |
|---|---|
| `tsuba` | La app: la ventana, las pestañas, los paneles y los atajos |
| `tsuba-term` | libghostty-vt y cada panel, en su propio hilo. No depende de Iced |
| `tsuba-sesion` | El proceso que guarda las terminales vivas ([cómo](docs/sesiones.md)) |
| `tsuba-plugin` | El protocolo de plugins: líneas JSON con versión ([cómo](docs/plugins.md)) |
| `tsuba-agentes` | El plugin de Claude Code y Codex |
| `tsuba-github` | El plugin de GitHub |

## // Arte y licencia

El código es [MIT](LICENSE). Siete grabados salen de obras de dominio público del Metropolitan Museum of Art y ocho de
imágenes propias, generadas con Gemini; [`FUENTES.md`](crates/tsuba/assets/arte/FUENTES.md) dice de dónde viene cada uno.
Las letras son Fraunces, Space Grotesk y Space Mono, con licencia OFL.

El aire de tinta y papel le debe mucho a [Ryoku](https://ryoku.dev).
