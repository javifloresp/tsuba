#!/bin/sh
# Copia los skills de Tsuba (skills/tsuba-*) a la carpeta de skills de Claude Code. Los lados la comparten: la suya es
# un enlace a esta (`lados::COMPARTE_CLAUDE`). Solo toca carpetas tsuba-*: los demás skills no se miran.
#
#     scripts/instalar-skills.sh
set -eu
cd "$(dirname "$0")/.."
destino="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills"
mkdir -p "$destino"
for skill in skills/tsuba-*/; do
    nombre=$(basename "$skill")
    # Se arma al lado y se cambia de una vez: un agente que lo lea a media copia no ve medio skill.
    rm -rf "$destino/.$nombre.nuevo"
    cp -R "$skill" "$destino/.$nombre.nuevo"
    rm -rf "$destino/$nombre"
    mv "$destino/.$nombre.nuevo" "$destino/$nombre"
    echo "skill $nombre → $destino/$nombre"
done
