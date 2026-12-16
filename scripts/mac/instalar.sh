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
