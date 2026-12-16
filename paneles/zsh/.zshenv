# Tsuba: con qué arranca zsh en sus paneles.
#
# Por qué existe: en un panel, el `claude` de Tsuba (en `$TSUBA_BIN`) tiene que ganarle a cualquier otro `claude` del
# PATH, y su plugin (`$TSUBA_PLUGIN`) tiene que estar en `CLAUDE_CODE_PLUGIN_DIRS`. La app ya los pone delante en el
# entorno del panel, pero zsh los pierde por el camino: `path_helper` (en `/etc/zprofile`) y los archivos de la persona
# ponen sus carpetas delante. Este archivo los vuelve a poner delante sin tocar nada más de la shell de la persona. La
# idea de entrar por un `ZDOTDIR` propio, solo en los paneles, es la de la integración de zsh de Ghostty.
#
# Cómo:
# - La app pone `ZDOTDIR` en esta carpeta, y en `TSUBA_ZDOTDIR` el que traía, si traía uno. Lo primero es dejar
#   `ZDOTDIR` como lo habría visto zsh fuera de Tsuba: zsh lo vuelve a mirar antes de cada archivo de arranque, así que
#   `.zprofile`, `.zshrc` y `.zlogin` salen de la carpeta de siempre, y también el historial y el `.zcompdump` de
#   compinit u oh-my-zsh. El `.zshenv` de la persona, que zsh ya no va a buscar, se lee aquí, al final.
# - En una shell interactiva, `_tsuba_al_frente` corre antes de cada comando (para el primero) y es el último hook antes
#   de cada prompt (para que un hook de la persona que pone sus carpetas delante, como mise o direnv, no le gane). Se
#   pone antes de leer su `.zshenv`: si ese archivo se corta con un error (un `${X?…}`), zsh no sigue con nada más de
#   este, ni con su `.zprofile` o su `.zshrc` (igual que fuera de Tsuba), y el hook ya está.
# - Aquí no se escribe nada.
#
# Límites conocidos:
# - Solo la shell con que nace el panel. Una zsh dentro de ella (`exec zsh`, `omz reload`, tmux, screen) ya no pasa por
#   aquí: hereda el PATH, pero si sus archivos ponen otras carpetas delante, lo de Tsuba queda detrás.
# - Un `/etc/zshenv` que pone `ZDOTDIR` hace que zsh no llegue a este archivo: el panel queda como fuera de Tsuba.
# - Una carpeta de Tsuba con «:» no se puede escribir en el PATH ni en `CLAUDE_CODE_PLUGIN_DIRS`: no se pone, como hace
#   la app.
# - En el primer prompt, un hook de la persona que corre después del de Tsuba todavía se ve en el prompt; el comando
#   que escriba ya ve lo de Tsuba delante.
# - Dentro del `.zshenv` de la persona, `$0` es la ruta de ese archivo y no la de la shell, porque aquí se lee con
#   `source`. Solo en esa primera capa: lo que él carga (`${0:A:h}` de un plugin) y sus funciones ven lo de siempre.
#
# zsh lo lee con los alias que ya haya (de `/etc/zshenv`): las órdenes van con `builtin` y entre comillas.

# El ZDOTDIR de la persona, antes que nada suyo.
if (( ${+TSUBA_ZDOTDIR} )); then
  'builtin' 'export' ZDOTDIR=$TSUBA_ZDOTDIR
else
  'builtin' 'unset' ZDOTDIR
fi
'builtin' 'unset' TSUBA_ZDOTDIR

# Lo de Tsuba delante, en la shell interactiva.
if [[ -o interactive && -n ${TSUBA_BIN-}${TSUBA_PLUGIN-} ]]; then
  _tsuba_al_frente() {
    'builtin' 'emulate' -L zsh
    if [[ -n ${TSUBA_BIN-} && $TSUBA_BIN != *:* && ${path[1]} != "$TSUBA_BIN" ]]; then
      path=("$TSUBA_BIN" "${(@)path:#$TSUBA_BIN}")
    fi
    if [[ -n ${TSUBA_PLUGIN-} && $TSUBA_PLUGIN != *:* ]]; then
      # La de Tsuba y luego las de la persona, sin repetir ni vacías (`tsuba_plugin::plugin_dirs`), y sin el plugin de
      # otra Tsuba (`…/paneles/tsuba`, de una shell que lo trae de antes): serían dos plugins `tsuba`.
      'builtin' 'local' -a dirs
      dirs=("$TSUBA_PLUGIN" ${${(s.:.)CLAUDE_CODE_PLUGIN_DIRS-}:#*/paneles/tsuba(|/)})
      'builtin' 'export' CLAUDE_CODE_PLUGIN_DIRS="${(j.:.)${(@u)dirs}}"
    fi
    # zsh no vuelve a llamar en la misma vuelta a un hook que se movió: cuenta desde el siguiente prompt.
    if [[ ${precmd_functions[-1]} != _tsuba_al_frente ]]; then
      precmd_functions=("${(@)precmd_functions:#_tsuba_al_frente}" _tsuba_al_frente)
    fi
  }
  'builtin' 'typeset' -ga precmd_functions preexec_functions
  precmd_functions+=(_tsuba_al_frente)
  preexec_functions+=(_tsuba_al_frente)
fi

# Su `.zshenv`, de su carpeta (sin `ZDOTDIR`, la casa) y si zsh lo leería; nunca este mismo. Lo último, y sin variables
# de Tsuba: si se corta con un error, no queda nada a medias.
if () { [[ -r $1 && ! -d $1 && $1:A != $2:A ]] } "${ZDOTDIR-$HOME}/.zshenv" "${(%):-%x}"; then
  'builtin' 'source' -- "${ZDOTDIR-$HOME}/.zshenv"
fi
