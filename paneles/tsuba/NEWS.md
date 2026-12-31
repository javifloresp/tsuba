## 0.4.0

- Terminals show images with the kitty protocol, only when sent in the sequence itself (`t=d`): paths are refused.
- The drawer can open in view mode with vim keys and list each project's tabs: `vim` and `pestanas` under `[cajon]` in `tsuba.toml`.
- The theme is read again when its file changes.
- On Linux, notices can show up as desktop notifications: `escritorio = true` under `[avisos]`.
- The agents' state is kept in `agentes/ahora.json`, in the state folder, so a bar can show it.

## 0.3.0

- Copying through OSC 52 is no longer silent: from the focused pane it shows a notice and ⌘Z undoes it; from another pane it asks for ⌘C.
- State through OSC 7501 only counts when an agent is in the pane's foreground: a `cat` or an `ssh` can't change it.
- The tab is tinted and breathes with the agent's state: working, waiting for you, or done.
- Themes ship inside the app; your own go in `~/.config/tsuba/themes`.

## 0.2.0

- Tsuba lives in its own panes: nothing in the global Claude Code settings.
