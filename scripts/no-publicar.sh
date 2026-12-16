#!/bin/sh
# Busca palabras que no se publican en lo que va a entrar al repo. La lista es de la persona y vive fuera del repo,
# una por línea (sin importar mayúsculas, también fuera de ASCII): ${XDG_CONFIG_HOME:-~/.config}/tsuba/no-publicar.txt.
# Los renglones vacíos y los que empiezan con # no cuentan. Sin lista, no revisa; una lista que no se lee es un error.
#
#     scripts/no-publicar.sh                     # lo preparado para el commit, con autor y committer
#                                                # (lo usan scripts/hooks/pre-commit y scripts/hooks/pre-merge-commit)
#     scripts/no-publicar.sh --mensaje archivo   # el mensaje del commit (lo usa scripts/hooks/commit-msg)
#     scripts/no-publicar.sh --archivo archivo [qué es]  # un archivo tal cual, sin cortar nada (lo usa
#                                                # scripts/hooks/pre-push para nombres de refs, etiquetas y blobs)
#     scripts/no-publicar.sh main..rama          # cada commit de un rango: cambios, nombres, autores y mensajes
#     scripts/no-publicar.sh sha --not --remotes # lo mismo con cualquier lista de revisiones de `git log`
#                                                # (lo usa scripts/hooks/pre-push)
#
# Sale con 0 si no halla nada, con 1 si halla algo y con 2 si no pudo revisar.
#
# Límites:
# - Busca subcadenas, no palabras enteras: una palabra corta en la lista bloquea más de la cuenta («Ana» en «Banana»).
# - No ve lo que va comprimido dentro de un binario (texto zTXt de un PNG, un zip, un PDF comprimido); de UTF-16 solo
#   ve lo que es ASCII.
# - En --mensaje se revisan también los comentarios que git quitará (falsos positivos raros, como el nombre de un
#   archivo que se borra); solo se corta en las tijeras de `commit -v`. Unas tijeras escritas a mano y seguidas de un
#   comentario, con --cleanup=verbatim o whitespace, esconden lo de abajo: pre-push lo ve antes de subir.
set -eu
lista="${XDG_CONFIG_HOME:-$HOME/.config}/tsuba/no-publicar.txt"
[ -e "$lista" ] || [ -L "$lista" ] || exit 0
trabajo=$(mktemp -d)
trap 'rm -rf "$trabajo"' EXIT
patrones="$trabajo/patrones"
texto="$trabajo/texto"

# grep sale con 1 si no halla nada y con 2 o más si falla: un grep que falla no es un texto limpio.
buscar() {
    r=0
    "$@" || r=$?
    if [ "$r" -gt 1 ]; then
        echo "no-publicar: grep falló (código $r); no se revisó nada" >&2
        exit 2
    fi
    return 0
}

# Sin BOM de UTF-8 en el primer renglón, sin espacios al inicio ni al final y sin el CR de Windows: « Secreto» no
# encontraría «Secreto.». Byte a byte (C), para que sed no tropiece con lo que no sea UTF-8; el sed de BSD no conoce
# \x, así que el BOM se arma con printf.
# Una carpeta tampoco es una lista: el sed de macOS la lee vacía sin quejarse.
bom=$(printf '\357\273\277')
if [ ! -f "$lista" ] ||
    ! LC_ALL=C sed -e "1s/^$bom//" -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' "$lista" > "$trabajo/lista" \
        2> /dev/null; then
    echo "no-publicar: no puedo leer $lista; no se revisó nada" >&2
    exit 2
fi
# Sin renglones vacíos ni comentarios: un patrón vacío lo encontraría todo.
buscar env LC_ALL=C grep -v -e '^$' -e '^#' "$trabajo/lista" > "$trabajo/lista.limpia"
[ -s "$trabajo/lista.limpia" ] || exit 0

# La pasada UTF-8 solo lleva las palabras que son UTF-8 válido: el grep de BSD se niega a buscar con un patrón que no
# lo es (una lista en Latin-1). Esas van solo en la pasada C, byte a byte. Quitarles los bytes malos no sirve: dejaría
# patrones más cortos, o vacíos. Sin iconv no hay cómo saberlo y van todas.
patrones8="$trabajo/patrones8"
if command -v iconv > /dev/null 2>&1; then
    : > "$trabajo/validas"
    while IFS= read -r palabra; do
        if printf '%s\n' "$palabra" | iconv -f UTF-8 -t UTF-8 > /dev/null 2>&1; then
            printf '%s\n' "$palabra" >> "$trabajo/validas"
        fi
    done < "$trabajo/lista.limpia"
else
    cp "$trabajo/lista.limpia" "$trabajo/validas"
fi
# Los acentos se escriben de dos formas: «ú» de un golpe (NFC, lo usual) o «u» más el acento (NFD, como en los nombres
# de archivo de macOS). Las palabras van en las dos y el texto de la pasada UTF-8 se lleva a NFC. Solo donde iconv
# conoce UTF-8-MAC (macOS); donde no, se sigue sin normalizar.
normaliza=
if printf 'a' | iconv -f UTF-8-MAC -t UTF-8 > /dev/null 2>&1; then
    normaliza=si
fi
cp "$trabajo/validas" "$trabajo/formas"
if [ -n "$normaliza" ]; then
    iconv -f UTF-8-MAC -t UTF-8 < "$trabajo/validas" >> "$trabajo/formas" 2> /dev/null || true
    iconv -f UTF-8 -t UTF-8-MAC < "$trabajo/validas" >> "$trabajo/formas" 2> /dev/null || true
fi
cat "$trabajo/lista.limpia" "$trabajo/formas" > "$trabajo/patrones.todos"
buscar env LC_ALL=C grep -v -e '^$' "$trabajo/patrones.todos" > "$patrones"
buscar env LC_ALL=C grep -v -e '^$' "$trabajo/formas" > "$patrones8"

# Lo que entra con un diff: los renglones nuevos, y con ellos los nombres de archivo de `+++` y lo que empieza con
# `++`. `--text` muestra también los binarios y los marcados `-diff`; sin diff externo ni textconv, que lo esconderían;
# sin renombres, para que el nombre nuevo salga entero; quotePath apagado, para que «peña» no salga en octal;
# --no-relative, para que diff.relative no deje fuera lo que queda fuera de la carpeta actual.
renglones_nuevos() {
    buscar env LC_ALL=C grep -a '^+' "$trabajo/diff" >> "$texto"
}
if [ $# -eq 0 ]; then
    git -c core.quotePath=false diff --cached -U0 --no-color --no-ext-diff --no-textconv --text --no-renames \
        --no-relative > "$trabajo/diff"
    renglones_nuevos
    # Un archivo nuevo vacío no trae `+++`: su nombre sale de aquí. Los que se borran no publican nada.
    git -c core.quotePath=false diff --cached --name-only --no-renames --no-relative --diff-filter=d >> "$texto"
    # Quién firma el commit también se publica. En el hook, git ya dejó en el entorno lo de --author, --amend o
    # `-c user.email=`; sin identidad, git no hará el commit y no hay nada que añadir.
    git var GIT_AUTHOR_IDENT >> "$texto" 2> /dev/null || true
    git var GIT_COMMITTER_IDENT >> "$texto" 2> /dev/null || true
    donde="lo preparado para el commit (con autor y committer)"
elif [ "$1" = --archivo ]; then
    [ $# -eq 2 ] || [ $# -eq 3 ] || { echo "no-publicar: --archivo lleva el archivo" >&2; exit 2; }
    # Lo que ya está guardado (una etiqueta, un blob) se publica entero: aquí no se corta nada.
    { [ -f "$2" ] && cat "$2" > "$texto"; } 2> /dev/null || { echo "no-publicar: no puedo leer $2" >&2; exit 2; }
    donde=${3:-$2}
elif [ "$1" = --mensaje ]; then
    [ $# -eq 2 ] || { echo "no-publicar: --mensaje lleva el archivo del mensaje" >&2; exit 2; }
    # Lo que va bajo las tijeras de `commit -v` no se guarda (son los renglones del diff, también los que se quitan).
    # Los comentarios sí se revisan: con -m, -F o --cleanup=verbatim git guarda los renglones que empiezan con #. Las
    # tijeras empiezan con el carácter de comentario real (con «auto», con cualquiera) y solo cuentan si les sigue un
    # comentario, como el aviso que git pone debajo: unas tijeras escritas a mano en un `-F` se guardan tal cual.
    comentario=$(git config --get core.commentString 2> /dev/null ||
        git config --get core.commentChar 2> /dev/null || echo '#')
    NP_COMENTARIO=$comentario LC_ALL=C awk '
        BEGIN { c = ENVIRON["NP_COMENTARIO"]; corte = " ------------------------ >8 ------------------------" }
        tijeras != "" {
            if (substr($0, 1, length(prefijo)) == prefijo) { tijeras = ""; exit }
            print tijeras
            tijeras = ""
        }
        c == "auto" && length($0) > length(corte) && substr($0, length($0) - length(corte) + 1) == corte {
            prefijo = substr($0, 1, length($0) - length(corte)); tijeras = $0; next
        }
        c != "auto" && $0 == (c corte) { prefijo = c; tijeras = $0; next }
        { print }
        END { if (tijeras != "") print tijeras }
    ' "$2" > "$texto" 2> /dev/null ||
        { echo "no-publicar: no puedo leer el mensaje $2" >&2; exit 2; }
    donde="el mensaje del commit"
else
    # Un rango que no existe no es un rango limpio. El `--` final: lo que se pasa son revisiones, no archivos.
    git rev-parse --quiet "$@" -- > /dev/null 2>&1 || { echo "no-publicar: no conozco el rango $*" >&2; exit 2; }
    # Cada commit y no solo los extremos: lo que uno añade y otro quita también se publica. Un merge se compara con su
    # primer padre (lo que trae la otra rama y lo que se escribió al resolver), el primer commit con el árbol vacío
    # aunque log.showRoot esté apagado, y sin mailmap, que podría tapar un nombre.
    rango() {
        git -c core.quotePath=false log --no-color --no-ext-diff --no-textconv --text --no-renames --no-relative \
            --diff-merges=first-parent --root --no-use-mailmap "$@"
    }
    rango -p -U0 --format= "$@" -- > "$trabajo/diff"
    renglones_nuevos
    rango --name-only --diff-filter=d --format= "$@" -- >> "$texto"
    rango --no-patch --format='%an %ae%n%cn %ce%n%B' "$@" -- >> "$texto"
    donde="$*"
fi

# Tres pasadas. En C, byte a byte: no se pierde un renglón con bytes que no son UTF-8 (un binario). En C sin los NUL:
# así sale el ASCII escrito en UTF-16LE. En UTF-8 y NFC, para que -i junte «PEÑA» y «Peña» aunque la terminal esté en
# C, y los acentos de un nombre de archivo de macOS con los de la lista: si la actual no es UTF-8, se busca una que
# exista.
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
LC_ALL=C tr -d '\000' < "$texto" > "$trabajo/texto16"
# grep en UTF-8 no ve lo que comparte renglón con un NUL o con bytes que no son UTF-8: esa pasada corta en los NUL y
# va sin esos bytes.
LC_ALL=C tr '\000' '\n' < "$texto" > "$trabajo/texto8"
if command -v iconv > /dev/null 2>&1; then
    iconv -c -f UTF-8 -t UTF-8 < "$trabajo/texto8" > "$trabajo/texto8.limpio" 2> /dev/null || true
    mv "$trabajo/texto8.limpio" "$trabajo/texto8"
fi
if [ -n "$normaliza" ] && iconv -f UTF-8-MAC -t UTF-8 < "$trabajo/texto8" > "$trabajo/texto8.nfc" 2> /dev/null; then
    mv "$trabajo/texto8.nfc" "$trabajo/texto8"
fi
{
    buscar env LC_ALL=C grep -a -i -F -o -f "$patrones" "$texto"
    buscar env LC_ALL=C grep -a -i -F -o -f "$patrones" "$trabajo/texto16"
    [ -s "$patrones8" ] || utf8=
    case $utf8 in
        '') ;;
        actual) buscar grep -a -i -F -o -f "$patrones8" "$trabajo/texto8" ;;
        *) buscar env LC_ALL="$utf8" grep -a -i -F -o -f "$patrones8" "$trabajo/texto8" ;;
    esac
} > "$trabajo/hallado"
if [ -s "$trabajo/hallado" ]; then
    echo "no-publicar: en $donde aparece lo que tu lista no deja publicar:" >&2
    # En NFC, para que «Zúñiga» no salga dos veces (una por forma).
    if [ -n "$normaliza" ] && iconv -f UTF-8-MAC -t UTF-8 < "$trabajo/hallado" > "$trabajo/hallado.nfc" 2> /dev/null
    then
        mv "$trabajo/hallado.nfc" "$trabajo/hallado"
    fi
    LC_ALL=C sort -u "$trabajo/hallado" | sed 's/^/  /' >&2
    exit 1
fi
