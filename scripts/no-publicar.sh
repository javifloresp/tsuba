#!/bin/sh
# Busca palabras que no se publican en lo que va a entrar al repo. La lista es de la persona y vive fuera del repo,
# una por línea (sin importar mayúsculas): ${XDG_CONFIG_HOME:-~/.config}/tsuba/no-publicar.txt. Sin lista, no revisa.
#
#     scripts/no-publicar.sh                 # lo preparado para el commit (lo usa scripts/hooks/pre-commit)
#     scripts/no-publicar.sh main..rama      # los cambios y los mensajes de un rango
set -eu
lista="${XDG_CONFIG_HOME:-$HOME/.config}/tsuba/no-publicar.txt"
[ -s "$lista" ] || exit 0
patrones=$(mktemp)
trap 'rm -f "$patrones"' EXIT
# Sin renglones vacíos ni comentarios: un patrón vacío lo encontraría todo.
grep -v -e '^[[:space:]]*$' -e '^#' "$lista" > "$patrones" || exit 0

if [ $# -eq 0 ]; then
    texto=$(git diff --cached -U0 --no-color | grep '^+' | grep -v '^+++' || true)
    donde="lo preparado para el commit"
else
    # Un rango que no existe no es un rango limpio.
    git rev-parse --quiet "$1" > /dev/null 2>&1 || { echo "no-publicar: no conozco el rango $1" >&2; exit 2; }
    texto=$( { git diff -U0 --no-color "$1" | grep '^+' | grep -v '^+++'; git log --format='%B' "$1"; } || true)
    donde="$1"
fi
hallado=$(printf '%s\n' "$texto" | grep -i -F -o -f "$patrones" | sort -u || true)
if [ -n "$hallado" ]; then
    echo "no-publicar: en $donde aparece lo que tu lista no deja publicar:" >&2
    printf '%s\n' "$hallado" | sed 's/^/  /' >&2
    exit 1
fi
