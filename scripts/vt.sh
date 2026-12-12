#!/usr/bin/env bash
# Clona Ghostty en vendor/ghostty en un commit fijo y compila libghostty-vt.
# Uso: scripts/vt.sh mac|linux  ->  vendor/vt/<mac|linux>/{lib/libghostty-vt.a, include/}
set -euo pipefail

# Último commit de main que compila con Zig 0.16 (2026-10-20). Desde 3d07ef9 (#14519) main exige Zig 0.17.
GHOSTTY_COMMIT=b58ef1d678be2747c830bc1b1e6c0a086afecf9a
GHOSTTY_REPO=https://github.com/ghostty-org/ghostty

target="${1:-}"
case "$target" in
  mac)   zig_target=() ;;
  linux) zig_target=(-Dtarget=x86_64-linux-gnu) ;;
  *)     echo "uso: $0 mac|linux" >&2; exit 2 ;;
esac

root="$(cd "$(dirname "$0")/.." && pwd)"
src="$root/vendor/ghostty"
out="$root/vendor/vt/$target"

if [ ! -d "$src/.git" ]; then
  git clone --filter=blob:none "$GHOSTTY_REPO" "$src"
fi
git -C "$src" fetch --quiet origin "$GHOSTTY_COMMIT" 2>/dev/null || true
git -C "$src" checkout --quiet --detach "$GHOSTTY_COMMIT"

prefix="$src/zig-out-$target"
rm -rf "$prefix"
(cd "$src" && zig build -Doptimize=ReleaseFast -Demit-lib-vt=true ${zig_target[@]+"${zig_target[@]}"} --prefix "$prefix")

rm -rf "$out"
mkdir -p "$out/lib"
cp "$prefix/lib/libghostty-vt.a" "$out/lib/"
cp -R "$prefix/include" "$out/include"
echo "listo: $out"
