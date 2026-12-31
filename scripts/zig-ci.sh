#!/usr/bin/env bash
# Baja Zig 0.16.0 con su huella comprobada y deja la carpeta en el PATH de los pasos que siguen (GitHub Actions).
# Uso: scripts/zig-ci.sh mac|linux
set -euo pipefail
case "${1:-}" in
  mac)   plataforma=aarch64-macos huella=b23d70deaa879b5c2d486ed3316f7eaa53e84acf6fc9cc747de152450d401489 ;;
  linux) plataforma=x86_64-linux huella=70e49664a74374b48b51e6f3fdfbf437f6395d42509050588bd49abe52ba3d00 ;;
  *)     echo "uso: $0 mac|linux" >&2; exit 2 ;;
esac
cd "$RUNNER_TEMP"
curl -fsSL --retry 3 -o zig.tar.xz "https://ziglang.org/download/0.16.0/zig-$plataforma-0.16.0.tar.xz"
echo "$huella  zig.tar.xz" | shasum -a 256 -c -
tar -xf zig.tar.xz
echo "$RUNNER_TEMP/zig-$plataforma-0.16.0" >> "$GITHUB_PATH"
