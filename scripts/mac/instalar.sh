#!/bin/sh
# Compila Tsuba y la instala en /Applications/Tsuba.app, en lugar de la que haya. Las terminales abiertas siguen: las guarda
# `tsuba-sesion`, que no se toca.
#
#     scripts/mac/instalar.sh [idioma]      # el de empaquetar.sh
set -eu
cd "$(dirname "$0")/../.."
destino=/Applications/Tsuba.app

scripts/mac/empaquetar.sh "$@"
# La vieja se borra y no se escribe encima: un proceso que siga corriendo conserva sus archivos.
rm -rf "$destino"
ditto target/Tsuba.app "$destino"
echo "Tsuba quedó en $destino"

# Lo que vive fuera de la app, para que no quede de otra versión: el `tsuba-agentes` de ~/.local/bin, si ya está (lo
# pone «Instalar» en Ajustes → Agentes), y los skills tsuba-*. Se cambia de una vez: un `--vigila` que corra sigue con
# el suyo.
bin="$HOME/.local/bin/tsuba-agentes"
if [ -e "$bin" ]; then
    cp "$destino/Contents/MacOS/tsuba-agentes" "$bin.nuevo"
    mv -f "$bin.nuevo" "$bin"
    echo "tsuba-agentes → $bin"
fi
scripts/instalar-skills.sh
