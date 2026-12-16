# Tsuba: el arranque de zsh en sus paneles. Carga lo de la persona tal cual y, antes de cada prompt, deja lo de Tsuba
# al frente.
#
# La app pone `ZDOTDIR` en esta carpeta solo en sus paneles y solo con zsh (el mismo enfoque que la integración de zsh
# de Ghostty). Lo primero es devolver `ZDOTDIR` a como lo traía la app (`TSUBA_ZDOTDIR`) o quitarlo si no lo traía, antes
# de cargar nada de la persona: así zsh lee después sus `.zprofile`, `.zshrc` y `.zlogin` de siempre, y su historial,
# compinit (`.zcompdump`) y oh-my-zsh ven lo mismo que fuera de Tsuba. Aquí no se escribe nada.
#
# Con la shell interactiva, antes de cada prompt y de cada comando, `$TSUBA_BIN` (donde está el `claude` de Tsuba) va
# al frente del `path` y `$TSUBA_PLUGIN` en `CLAUDE_CODE_PLUGIN_DIRS`, delante de las de la persona: sus archivos (o
# `path_helper` en `/etc/zprofile`) suelen poner sus carpetas delante. Una carpeta con «:» no se puede escribir ahí:
# entonces no se pone, como hace la app.
#
# Se carga con los alias que ya haya (de `/etc/zshenv` o del `.zshenv` de la persona): por eso las órdenes van entre
# comillas y con `builtin`.

if [[ -n ${TSUBA_ZDOTDIR+x} ]]; then
  'builtin' 'export' ZDOTDIR="$TSUBA_ZDOTDIR"
  'builtin' 'unset' TSUBA_ZDOTDIR
else
  'builtin' 'unset' ZDOTDIR
fi

{
  # El `.zshenv` de la persona, de donde lo leería zsh (sin `ZDOTDIR`, la casa). Si no se puede leer, zsh lo salta y
  # aquí también. Nunca este mismo archivo.
  'builtin' 'typeset' _tsuba_zshenv="${ZDOTDIR-$HOME}/.zshenv"
  if [[ -r $_tsuba_zshenv && ! -d $_tsuba_zshenv && ${_tsuba_zshenv:A} != ${${(%):-%x}:A} ]]; then
    'builtin' 'source' -- "$_tsuba_zshenv"
  fi
} always {
  'builtin' 'unset' _tsuba_zshenv

  if [[ -o interactive && -n ${TSUBA_BIN-}${TSUBA_PLUGIN-} ]]; then
    _tsuba_al_frente() {
      'builtin' 'emulate' -L zsh
      if [[ -n ${TSUBA_BIN-} && $TSUBA_BIN != *:* && ${path[1]} != "$TSUBA_BIN" ]]; then
        path=("$TSUBA_BIN" "${(@)path:#$TSUBA_BIN}")
      fi
      if [[ -n ${TSUBA_PLUGIN-} && $TSUBA_PLUGIN != *:* ]]; then
        # La de Tsuba y luego las de la persona, sin repetir ni vacías (`tsuba_plugin::plugin_dirs`).
        'builtin' 'local' -a _tsuba_dirs
        _tsuba_dirs=("$TSUBA_PLUGIN" ${(s.:.)CLAUDE_CODE_PLUGIN_DIRS-})
        'builtin' 'export' CLAUDE_CODE_PLUGIN_DIRS="${(j.:.)${(@u)_tsuba_dirs}}"
      fi
      # El último antes del prompt, para que no le gane un hook que pone sus carpetas delante (mise, direnv). Desde el
      # siguiente prompt: para este, el de antes de cada comando.
      if [[ ${precmd_functions[-1]} != _tsuba_al_frente ]]; then
        precmd_functions=("${(@)precmd_functions:#_tsuba_al_frente}" _tsuba_al_frente)
      fi
    }
    'builtin' 'typeset' -ga precmd_functions preexec_functions
    precmd_functions+=(_tsuba_al_frente)
    preexec_functions+=(_tsuba_al_frente)
  fi
}
