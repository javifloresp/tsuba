#!/bin/sh
# Busca palabras que no se publican en lo que va a entrar al repo. La lista es de la persona y vive fuera del repo,
# una por línea (sin importar mayúsculas, también fuera de ASCII): ${XDG_CONFIG_HOME:-~/.config}/tsuba/no-publicar.txt.
# Los renglones vacíos y los que empiezan con # no cuentan. Sin lista, no revisa; una lista que no se lee es un error.
#
#     scripts/no-publicar.sh                     # lo preparado para el commit (lo usa scripts/hooks/pre-commit)
#     scripts/no-publicar.sh --mensaje archivo   # el mensaje del commit (lo usa scripts/hooks/commit-msg)
#     scripts/no-publicar.sh main..rama          # cada commit de un rango: cambios, nombres, autores y mensajes
set -eu
lista="${XDG_CONFIG_HOME:-$HOME/.config}/tsuba/no-publicar.txt"
[ -e "$lista" ] || [ -L "$lista" ] || exit 0
trabajo=$(mktemp -d)
trap 'rm -rf "$trabajo"' EXIT
patrones="$trabajo/patrones"
texto="$trabajo/texto"

# Sin el CR de Windows ni espacios al final: «Secreto » no encontraría «Secreto.». Byte a byte (C), para que sed no
# tropiece con lo que no sea UTF-8.
# Una carpeta tampoco es una lista: el sed de macOS la lee vacía sin quejarse.
if [ ! -f "$lista" ] || ! LC_ALL=C sed 's/\r$//; s/[[:space:]]*$//' "$lista" > "$trabajo/lista" 2> /dev/null; then
    echo "no-publicar: no puedo leer $lista; no se revisó nada" >&2
    exit 2
fi
# Sin renglones vacíos ni comentarios: un patrón vacío lo encontraría todo.
LC_ALL=C grep -v -e '^$' -e '^#' "$trabajo/lista" > "$patrones" || exit 0

# Lo que entra con un diff: los renglones nuevos, y con ellos los nombres de archivo de `+++` y lo que empieza con
# `++`. `--text` muestra también los binarios y los marcados `-diff`; sin diff externo ni textconv, que lo esconderían;
# sin renombres, para que el nombre nuevo salga entero; quotePath apagado, para que «peña» no salga en octal.
renglones_nuevos() {
    LC_ALL=C grep -a '^+' "$trabajo/diff" >> "$texto" || true
}
if [ $# -eq 0 ]; then
    git -c core.quotePath=false diff --cached -U0 --no-color --no-ext-diff --no-textconv --text --no-renames \
        > "$trabajo/diff"
    renglones_nuevos
    # Un archivo nuevo vacío no trae `+++`: su nombre sale de aquí. Los que se borran no publican nada.
    git -c core.quotePath=false diff --cached --name-only --no-renames --diff-filter=d >> "$texto"
    donde="lo preparado para el commit"
elif [ "$1" = --mensaje ]; then
    [ $# -eq 2 ] || { echo "no-publicar: --mensaje lleva el archivo del mensaje" >&2; exit 2; }
    # Lo que git quita al guardar el mensaje no se publica: los comentarios (con los nombres de lo que se borra) y lo
    # que va bajo las tijeras de `commit -v` (con los renglones que se quitan).
    LC_ALL=C sed -e '/^# -* >8 -*$/,$d' -e '/^#/d' "$2" > "$texto" ||
        { echo "no-publicar: no puedo leer el mensaje $2" >&2; exit 2; }
    donde="el mensaje del commit"
else
    # Un rango que no existe no es un rango limpio.
    git rev-parse --quiet "$1" > /dev/null 2>&1 || { echo "no-publicar: no conozco el rango $1" >&2; exit 2; }
    # Cada commit y no solo los extremos: lo que uno añade y otro quita también se publica.
    git -c core.quotePath=false log -p -U0 --no-color --no-ext-diff --no-textconv --text --no-renames --format= "$1" \
        > "$trabajo/diff"
    renglones_nuevos
    git -c core.quotePath=false log --name-only --no-renames --diff-filter=d --format= "$1" >> "$texto"
    git log --no-color --format='%an %ae%n%cn %ce%n%B' "$1" >> "$texto"
    donde="$1"
fi

# Dos pasadas. En C, byte a byte: no se pierde un renglón con bytes que no son UTF-8 (un binario). En UTF-8, para que
# -i junte «PEÑA» y «Peña» aunque la terminal esté en C: si la actual no es UTF-8, se busca una que exista.
es_utf8() {
    case $(LC_ALL=$1 locale charmap 2> /dev/null) in
        UTF-8 | utf-8 | UTF8 | utf8) return 0 ;;
        *) return 1 ;;
    esac
}
utf8=
case $(locale charmap 2> /dev/null) in
    UTF-8 | utf-8 | UTF8 | utf8) utf8=actual ;;
    *)
        for l in C.UTF-8 en_US.UTF-8 C.utf8 en_US.utf8; do
            if es_utf8 "$l"; then
                utf8=$l
                break
            fi
        done
        ;;
esac
# grep en UTF-8 no ve lo que comparte renglón con un NUL o con bytes que no son UTF-8: esa pasada corta en los NUL y
# va sin esos bytes.
LC_ALL=C tr '\000' '\n' < "$texto" > "$trabajo/texto8"
if command -v iconv > /dev/null 2>&1; then
    iconv -c -f UTF-8 -t UTF-8 < "$trabajo/texto8" > "$trabajo/texto8.limpio" 2> /dev/null || true
    mv "$trabajo/texto8.limpio" "$trabajo/texto8"
fi
{
    LC_ALL=C grep -a -i -F -o -f "$patrones" "$texto" || true
    case $utf8 in
        '') ;;
        actual) grep -a -i -F -o -f "$patrones" "$trabajo/texto8" || true ;;
        *) LC_ALL=$utf8 grep -a -i -F -o -f "$patrones" "$trabajo/texto8" || true ;;
    esac
} > "$trabajo/hallado"
if [ -s "$trabajo/hallado" ]; then
    echo "no-publicar: en $donde aparece lo que tu lista no deja publicar:" >&2
    LC_ALL=C sort -u "$trabajo/hallado" | sed 's/^/  /' >&2
    exit 1
fi
