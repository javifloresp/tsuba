#!/bin/sh
# Compila Tsuba y deja `target/Tsuba.app` y su .zip para repartirla. Solo para Macs con chip de Apple.
#
#     scripts/mac/empaquetar.sh [idioma]      # es_MX.UTF-8, en_US.UTF-8 (de fábrica)…
#
# El idioma queda fijo en la app y en el nombre del .zip. Va como `LANG` porque el Dock no da ninguno: sin él, las
# terminales no sabrían que todo va en UTF-8. La firma es local (ad hoc): en otra Mac hay que permitirla la primera vez
# (README, «Instalar en la Mac»).
set -eu
cd "$(dirname "$0")/../.."
lang=${1:-en_US.UTF-8}

# `paneles/` va entera en la app: nada que no esté en git (ni cambios sin commit, ni archivos sin seguimiento o ignorados
# como un .DS_Store) se cuela.
sucio=$(git status --porcelain --ignored -- paneles)
if [ -n "$sucio" ]; then
    echo "empaquetar: paneles/ tiene lo que no está en git; haz commit o quítalo antes de empaquetar:" >&2
    echo "$sucio" >&2
    exit 1
fi

# En su propia carpeta y sin las rutas de esta Mac dentro de los binarios.
CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=target/app RUSTFLAGS="--remap-path-prefix=$HOME=~" cargo build --release --workspace --locked
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

app=target/Tsuba.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/licencias"
# El `claude` mínimo va junto a `tsuba-agentes`: lo busca en su carpeta.
for b in tsuba tsuba-sesion tsuba-agentes tsuba-github claude; do
    cp "target/app/release/$b" "$app/Contents/MacOS/"
done
# Lo que Tsuba pone en sus paneles (el plugin de Claude Code y el arranque de zsh), con sus archivos ocultos.
cp -R paneles "$app/Contents/Resources/"
cp crates/tsuba/assets/icono/Tsuba.icns "$app/Contents/Resources/"
cp LICENSE crates/tsuba/assets/fonts/OFL*.txt "$app/Contents/Resources/licencias/"
cp crates/tsuba/assets/icons/LICENSE "$app/Contents/Resources/licencias/LICENSE-iconos"
cp crates/tsuba/assets/icons/agentes/LICENSE "$app/Contents/Resources/licencias/LICENSE-logos"
cp crates/tsuba/assets/sonidos/CREDITOS.txt "$app/Contents/Resources/licencias/CREDITOS-sonidos.txt"
python3 scripts/licencias.py aarch64-apple-darwin > "$app/Contents/Resources/licencias/DEPENDENCIAS.txt"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>mx.tsuba.tsuba</string>
    <key>CFBundleName</key><string>Tsuba</string>
    <key>CFBundleExecutable</key><string>tsuba</string>
    <key>CFBundleIconFile</key><string>Tsuba</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$(git rev-list --count HEAD)</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
    <!-- Para la página de una pestaña: sin esto, macOS no carga un sitio http, sin cifrar. Lo de esta Mac carga igual. -->
    <key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoadsInWebContent</key><true/></dict>
    <key>LSEnvironment</key><dict><key>LANG</key><string>$lang</string></dict>
</dict>
</plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

zip="target/Tsuba-$version-mac-arm64-${lang%%_*}.zip"
rm -f "$zip"
ditto -c -k --keepParent "$app" "$zip"
echo "Tsuba $version quedó en $app y en $zip"
