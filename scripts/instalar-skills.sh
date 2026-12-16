#!/bin/sh
# Copia los skills de Tsuba (skills/tsuba-*) a la carpeta de skills de Claude Code. Los lados la comparten: la suya es
# un enlace a esta (`lados::COMPARTE_CLAUDE`). Solo toca carpetas tsuba-*: los demás skills no se miran.
#
#     scripts/instalar-skills.sh
set -eu
cd "$(dirname "$0")/.."
# Un CLAUDE_CONFIG_DIR vacío o relativo se ignora, como en `lados::origenes`.
case "${CLAUDE_CONFIG_DIR-}" in
    /*) config=$CLAUDE_CONFIG_DIR ;;
    *) config=$HOME/.claude ;;
esac
destino="$config/skills"
if [ ! -d "$destino" ]; then
    # En un lado, `skills` es un enlace a la del de por omisión: una carpeta de verdad ahí lo separaría de los demás.
    case "${XDG_DATA_HOME-}" in
        /*) datos=$XDG_DATA_HOME ;;
        *) datos=$HOME/.local/share ;;
    esac
    case "$config/" in
        "$datos"/tsuba/lados/* | "$datos"/tsuba-dev/lados/*)
            echo "instalar-skills: $config es de un lado de Tsuba y no tiene $destino; no la creo." >&2
            echo "Córrelo desde una terminal sin lado, o con CLAUDE_CONFIG_DIR del de por omisión." >&2
            exit 1
            ;;
    esac
    mkdir -p "$destino"
fi
for skill in skills/tsuba-*/; do
    nombre=$(basename "$skill")
    # Se arma al lado y se cambia con dos renombres (el viejo a un nombre oculto, el nuevo a su lugar): quien lo lea
    # ve el skill viejo entero o el nuevo entero, nunca uno a media copia. Entre los dos `mv` hay un instante sin él.
    rm -rf "$destino/.$nombre.nuevo" "$destino/.$nombre.viejo"
    cp -R "$skill" "$destino/.$nombre.nuevo"
    if [ -e "$destino/$nombre" ] || [ -L "$destino/$nombre" ]; then
        mv "$destino/$nombre" "$destino/.$nombre.viejo"
    fi
    mv "$destino/.$nombre.nuevo" "$destino/$nombre"
    rm -rf "$destino/.$nombre.viejo"
    echo "skill $nombre → $destino/$nombre"
done
