<div align="center">

<img src="docs/media/cover.png" alt="Tsuba. The guard between your hand and the blade. A samurai in a horned helmet and mask, engraved in bone on black" width="100%" />

<br />

**English** &middot; [Español](README.es.md)

**鍔** &middot; The *tsuba* is the guard of a katana: it keeps the hand off the blade.<br />
This one is a terminal for working with agents without losing sight of them.

<kbd>[Install](#-install-on-a-mac)</kbd> &middot; <kbd>[Shortcuts](#-shortcuts)</kbd> &middot; <kbd>[Claude Code](#-claude-code)</kbd> &middot; <kbd>[Build](#-build)</kbd> &middot; <kbd>[Plugins](docs/plugins.md)</kbd>

</div>

<table>
  <tr>
    <td width="33%" valign="top"><img src="docs/media/proyecto.png" alt="A project's panel: its running agents, its worktrees, today's usage and its commands" width="100%" /><br /><sub><b>The project.</b> Its agents, its worktrees, today's usage and the repo's commands.</sub></td>
    <td width="33%" valign="top"><img src="docs/media/cajon.png" alt="The drawer: projects and their worktrees, with a search field" width="100%" /><br /><sub><b>The drawer.</b> From one project to another, or to a worktree, without leaving the keyboard.</sub></td>
    <td width="33%" valign="top"><img src="docs/media/plan.png" alt="The plan card: the task in progress, the finished ones and how long each took" width="100%" /><br /><sub><b>The agent's plan.</b> Which task it is on, what is done, and whether it is waiting for you.</sub></td>
  </tr>
</table>

<div align="center"><sub>Drawn by the app itself, in Spanish and with sample data.</sub></div>

## // What it is

Tsuba is black, bone and rust. The terminal takes up almost everything, and the rest shows up when you ask for it: a
project, a permission, a pull request. Each project has its kanji on the rail, its motto and its engraving.

Underneath is a full terminal, written in Rust on Iced and libghostty.

- **Agents in sight.** Each tab says whether Claude Code or Codex is working, done or waiting for you. Claude Code's
  permissions are answered from its panel.
- **Terminals stay alive.** They run in a separate process: close Tsuba, open it again, and everything is where you left
  it.
- **GitHub without the browser.** The project's pull requests and issues, with their CI and reviews.
- **English and Spanish.** The Mac app comes in both; built from source, it follows the system language. Parts of the
  interface are still only in Spanish.

| | Status |
|---|---|
| **Mac** with Apple silicon | In daily use |
| **Linux** with Hyprland | In use with Ryoku; [installed](#-install-on-linux) from a `.tar.gz`, and the browser is missing |
| **Windows** | Not yet: terminals rely on Unix sockets and processes |

## // Install on a Mac

For Macs with Apple silicon (M1 or later).

1. Download `Tsuba-<version>-mac-arm64-en.zip` from [Releases](../../releases/latest) and open it. The one ending in
   `-es` is the app in Spanish.
2. Drag `Tsuba.app` to Applications and open it. macOS will say it could not verify it, because it is not signed with an
   Apple certificate yet: choose “Done”, not “Move to Trash”.
3. In System Settings → Privacy & Security, scroll down to the notice about Tsuba and choose “Open Anyway”. You do this
   once per version.

## // Install on Linux

Download `Tsuba-<version>-linux-x86_64.tar.gz` from [Releases](../../releases/latest). It needs glibc 2.35 or later (Ubuntu
22.04 on) and a graphics driver with Vulkan or OpenGL. It is used on Hyprland 0.57, with Ryoku; other desktops are untested.

```sh
tar -xzf Tsuba-*-linux-x86_64.tar.gz
Tsuba-*-linux-x86_64/instalar.sh            # into ~/.local, without sudo; run the new one to update
```

- Keep the five binaries and `paneles` together in that folder. If you copy `claude` to `~/.local/bin`, Tsuba's can shadow
  yours outside Tsuba too.
- **Hyprland rules.** They remove the border and make Settings and the notices float. With the Lua config (0.57), paste
  [`tsuba.lua`](scripts/linux/tsuba.lua) at the end of `~/.config/hypr/user.lua`; with the older one (0.56), use
  [`tsuba.conf`](scripts/linux/tsuba.conf), which does not include the ones for notices.
- **Your agents in your bar.** Tsuba keeps a file with what each agent is doing, for a desktop bar to show. Kizami, from
  [ryoku-bars](https://github.com/javifloresp/ryoku-bars), already does; the format is in
  [`docs/plugins.md`](docs/plugins.md) (in Spanish).
- Opening a folder with the picker needs `zenity` or `kdialog`.

## // Check a download

From 0.4.0 on, GitHub builds each version from this repo and signs it with [Sigstore](https://www.sigstore.dev), which is
open source. To check that a file came from here:

```sh
gh attestation verify Tsuba-*-linux-x86_64.tar.gz -R javifloresp/tsuba
```

## // Shortcuts

| | Mac | Linux |
|---|---|---|
| Find anything | `⌘K` | `Ctrl+Shift+P` |
| Go to a project or worktree | `⌘P` | `Ctrl+Shift+O` |
| Project panel | `⌘⇧G` | `Ctrl+Shift+G` |
| Agent panel | `⌘J` | `Ctrl+Shift+J` |
| Agent plan | `⌘⇧E` | `Ctrl+Shift+E` |
| Browser beside the terminal | `⌘⇧B` | — |
| Agent usage | `⌘⇧U` | `Ctrl+Shift+U` |
| Pull requests · issues | `⌃⌘P` · `⌃⌘I` | `Ctrl+Alt+P` · `Ctrl+Alt+I` |
| Move the tab | `⌘⇧←` · `⌘⇧→` | `Ctrl+Shift+PgUp` · `Ctrl+Shift+PgDn` |
| New tab · close pane | `⌘T` · `⌘W` | `Ctrl+Shift+T` · `Ctrl+Shift+W` |
| Split right · down | `⌥↩` · `⌥⇧↩` | `Alt+Enter` · `Alt+Shift+Enter` |
| Move focus | `⌥H J K L` | `Alt+H J K L` |
| Settings | `⌘,` | `Ctrl+,` |
| All shortcuts | `⌘/` | `Ctrl+/` |

## // Claude Code

There is nothing to copy or install. In Tsuba's panes, Claude Code (2.1.280 or later) loads the `tsuba` plugin that
ships inside the app, for that session only: permissions and questions are answered in the agent panel, a plan's card
shows what its agents are doing, and it brings three skills Claude offers when they fit: `tsuba:avance` (reports where a
plan stands), `tsuba:taisho` (leads several plans and hands over when it runs low on context) and `tsuba:pagina` (opens
a mockup in the tab's browser and checks it before telling you). With `tsuba:pagina` it sees what it opened and what is
on this Mac (files and `localhost`), and stops seeing a page once you type in a site from outside or go to another one.
Signing in without typing (a QR code, a passkey) on a site it opened is not noticed. See
[`docs/plugins.md`](docs/plugins.md) (in Spanish).

In those panes, `claude` is a minimal one from Tsuba that runs yours with Tsuba's status line on top of your own: you
still see yours, and Tsuba reads context, cost and usage from it. With zsh, Tsuba's folder stays at the front of `PATH`
even if your files put others ahead; with other shells, Tsuba's `claude` wins only if your files don't put another one
ahead. Outside Tsuba nothing changes: Tsuba does not write to Claude Code's global settings, except “Remove the old
setup” when you ask for it.

- Calling `claude` by its full path or through an alias skips the minimal one: permissions and skills still work and
  you see your own status line, but not Tsuba's: the footer shows no context or cost, and the taisho's `--vigila` does
  not warn when context runs low.
- In a zsh inside the pane's one (`exec zsh`, tmux, screen), Tsuba's folder no longer stays at the front of `PATH`: if
  your files put another `claude` ahead, the same happens.
- What you start from a pane inherits Tsuba's environment (a tmux server, `code .`): a Claude Code opened there can load
  Tsuba's plugin even though it is outside Tsuba.
- Panes that were already open when you updated Tsuba have none of this: open a new one.
- If you installed an earlier version (the wrapped status line, the hooks, the `tsuba-*` skills or the copy of
  `tsuba-agentes` in `~/.local/bin`), Settings → Agents shows it under “Remove the old setup”: it goes to Tsuba's
  backups, nothing is deleted. `tsuba-agentes desinstalar` does the same from the terminal.

## // GitHub

In Settings → GitHub. If you are already signed in with `gh` (2.81 or later), pick your account there; otherwise, paste a
token. It is kept in the system keychain (on Linux, with `secret-tool`), and unlinking removes it from there.

- A classic token needs `repo` and `read:org`.
- A fine-grained one needs, on the repos you want to see: Pull requests and Contents (read and write), Issues, Checks and
  Metadata (read).

Signing in through the browser is off until Tsuba is registered as a GitHub app. A project is recognized by its
`github.com` `origin`, over SSH or HTTPS; an alias from `~/.ssh/config` is not.

## // Settings

Almost everything can be changed in Settings (`⌘,`). It is saved in `~/.config/tsuba/tsuba.toml`:

```toml
[font]
family = "JetBrains Mono"
size = 13.5         # 6 to 72

[look]
theme = "hueso"     # the built-in one, another from the app or one of yours
opacity = 0.86      # 0.55 to 1

[cajon]
vim = false         # true: the project drawer opens in normal mode (j k g G l; i or / searches; Esc goes back)
pestanas = false    # true: each project lists its tabs instead of its worktrees

[avisos]
escritorio = false  # true, on Linux: agent notices show up as your desktop's own notifications
```

The app ships twelve themes besides hueso. Yours go in `~/.config/tsuba/themes`, one `.toml` per theme with the colors
laid out as in Alacritty. If the active theme's file changes, Tsuba recolors itself, so it can follow your wallpaper.

Plugins to start go in `[plugins]`; without that section, `tsuba-agentes` and `tsuba-github`.

## // Build

You need Rust and Zig 0.16.

```sh
scripts/vt.sh mac                           # or linux: builds libghostty-vt
cargo build --release --workspace           # the app and its companions, in target/release/
target/release/tsuba

scripts/mac/instalar.sh en_US.UTF-8         # puts it in /Applications
scripts/mac/empaquetar.sh en_US.UTF-8       # the .zip to hand out
scripts/linux/empaquetar.sh                 # the .tar.gz to hand out
```

All binaries have to come from the same build: otherwise terminals are not kept when you quit. For Linux from a Mac:
`scripts/vt.sh linux` and `cargo zigbuild --release --target x86_64-unknown-linux-gnu --workspace`.

| Crate | What it does |
|---|---|
| `tsuba` | The app: the window, tabs, panes and shortcuts |
| `tsuba-term` | libghostty-vt and each pane, on its own thread. Does not depend on Iced |
| `tsuba-sesion` | The process that keeps terminals alive ([how](docs/sesiones.md)) |
| `tsuba-plugin` | The plugin protocol: versioned JSON lines ([how](docs/plugins.md)) |
| `tsuba-agentes` | The Claude Code and Codex plugin |
| `tsuba-github` | The GitHub plugin |

The code's comments and the two guides in `docs/` are in Spanish.

## // Art and license

The code is [MIT](LICENSE). Seven engravings come from public domain works at the Metropolitan Museum of Art, and eight from
our own images, generated with Gemini; [`FUENTES.md`](crates/tsuba/assets/arte/FUENTES.md) lists where each one comes from.
The typefaces are Fraunces, Space Grotesk and Space Mono, under the OFL.

The ink-and-paper feel owes a lot to [Ryoku](https://ryoku.dev).
