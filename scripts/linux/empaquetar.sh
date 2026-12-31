#!/bin/sh
# Compila Tsuba y deja `target/Tsuba-<versión>-linux-x86_64.tar.gz` para repartirla. Corre con la glibc de donde se
# compila o una más nueva: la que se publica sale de Ubuntu 22.04 (.github/workflows/version.yml).
#
#     scripts/vt.sh linux && scripts/linux/empaquetar.sh
set -eu
cd "$(dirname "$0")/../.."

# `paneles/` va entera: nada que no esté en git se cuela.
sucio=$(git status --porcelain --ignored -- paneles)
if [ -n "$sucio" ]; then
    echo "empaquetar: paneles/ tiene lo que no está en git; haz commit o quítalo antes de empaquetar:" >&2
    echo "$sucio" >&2
    exit 1
fi

# En su propia carpeta y sin las rutas de esta máquina dentro de los binarios.
CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=target/app RUSTFLAGS="--remap-path-prefix=$HOME=~" \
    cargo build --release --workspace --locked
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

nombre="Tsuba-$version-linux-x86_64"
dir="target/$nombre"
rm -rf "$dir"
mkdir -p "$dir/tsuba" "$dir/licencias" "$dir/hyprland"
for b in tsuba tsuba-sesion tsuba-agentes tsuba-github claude; do
    install -m755 "target/app/release/$b" "$dir/tsuba/"
done
cp -R paneles "$dir/tsuba/"
cp crates/tsuba/assets/icono/dibujo.svg "$dir/tsuba.svg"
cp scripts/linux/tsuba.lua scripts/linux/tsuba.conf "$dir/hyprland/"
install -m755 scripts/linux/instalar.sh "$dir/instalar.sh"
cp LICENSE crates/tsuba/assets/fonts/OFL*.txt "$dir/licencias/"
cp crates/tsuba/assets/icons/LICENSE "$dir/licencias/LICENSE-iconos"
cp crates/tsuba/assets/icons/agentes/LICENSE "$dir/licencias/LICENSE-logos"
cp crates/tsuba/assets/sonidos/CREDITOS.txt "$dir/licencias/CREDITOS-sonidos.txt"
python3 scripts/licencias.py x86_64-unknown-linux-gnu > "$dir/licencias/DEPENDENCIAS.txt"

tar -C target --owner=0 --group=0 --numeric-owner -czf "target/$nombre.tar.gz" "$nombre"
echo "Tsuba $version quedó en target/$nombre.tar.gz"
