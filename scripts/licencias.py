#!/usr/bin/env python3
"""Junta en un texto las licencias de lo que va compilado dentro de Tsuba: libghostty-vt y cada dependencia de Rust.

Uso: scripts/licencias.py <triple>  >  DEPENDENCIAS.txt     (antes: scripts/vt.sh y `cargo fetch`)
"""
import json
import pathlib
import subprocess
import sys

raiz = pathlib.Path(__file__).resolve().parent.parent
datos = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", sys.argv[1]], cwd=raiz))
propios = set(datos["workspace_members"])
textos = {}
sin_texto = []


def agrega(quien, archivos):
    for archivo in archivos:
        texto = archivo.read_text(encoding="utf-8", errors="replace").strip()
        textos.setdefault(texto, []).append(quien)


agrega("Ghostty (libghostty-vt)", [raiz / "vendor/ghostty/LICENSE"])
for p in sorted(datos["packages"], key=lambda p: (p["name"], p["version"])):
    if p["id"] in propios:
        continue
    quien = f'{p["name"]} {p["version"]} ({p["license"] or "ver su archivo"})'
    carpeta = pathlib.Path(p["manifest_path"]).parent
    halladas = sorted(a for a in carpeta.iterdir()
                      if a.is_file() and a.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")))
    if halladas:
        agrega(quien, halladas)
    else:
        sin_texto.append(f'{quien}: {p["repository"] or p["homepage"] or "crates.io"}')

for texto, quienes in textos.items():
    print("=" * 100, *sorted(set(quienes)), "-" * 100, texto, "", sep="\n")
if sin_texto:
    print("=" * 100, "Sin archivo de licencia en su paquete:", *sin_texto, sep="\n")
