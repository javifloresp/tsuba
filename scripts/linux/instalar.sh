#!/bin/sh
# Instala Tsuba en tu usuario, sin sudo: ~/.local/lib/tsuba, ~/.local/bin/tsuba, su ícono y su lanzador.
# Installs Tsuba for your user, without sudo. Va dentro del .tar.gz; para actualizar, corre el de la versión nueva.
set -eu
aqui=$(cd "$(dirname "$0")" && pwd)
datos=${XDG_DATA_HOME:-$HOME/.local/share}
lib="$HOME/.local/lib/tsuba"
mkdir -p "$lib" "$HOME/.local/bin" "$datos/applications" "$datos/icons/hicolor/scalable/apps"

# Con otro nombre y luego `mv`: un binario que está corriendo no se puede escribir encima, pero sí cambiar.
for b in tsuba tsuba-sesion tsuba-agentes tsuba-github claude; do
    install -m755 "$aqui/tsuba/$b" "$lib/.$b.nuevo"
    mv -f "$lib/.$b.nuevo" "$lib/$b"
done
rm -rf "$lib/paneles.nuevo"
cp -R "$aqui/tsuba/paneles" "$lib/paneles.nuevo"
rm -rf "$lib/paneles"
mv "$lib/paneles.nuevo" "$lib/paneles"

ln -sfn "$lib/tsuba" "$HOME/.local/bin/tsuba"
cp "$aqui/tsuba.svg" "$datos/icons/hicolor/scalable/apps/tsuba.svg"
cat > "$datos/applications/tsuba.desktop" <<FIN
[Desktop Entry]
Type=Application
Name=Tsuba
Comment=A terminal for working with agents
Comment[es]=Terminal para trabajar con agentes
Exec="$lib/tsuba"
Icon=tsuba
Terminal=false
Categories=System;TerminalEmulator;
StartupWMClass=tsuba
FIN
echo "Tsuba: $lib/tsuba"
case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) echo "~/.local/bin no está en tu PATH / is not in your PATH" ;;
esac
