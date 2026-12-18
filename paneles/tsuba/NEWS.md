## 0.3.0

- Copying through OSC 52 is no longer silent: from the focused pane it shows a notice and ⌘Z undoes it; from another pane it asks for ⌘C.
- State through OSC 7501 only counts when an agent is in the pane's foreground: a `cat` or an `ssh` can't change it.
- The tab is tinted and breathes with the agent's state: working, waiting for you, or done.
- Themes ship inside the app; your own go in `~/.config/tsuba/themes`.

## 0.2.0

- Tsuba lives in its own panes: nothing in the global Claude Code settings.
