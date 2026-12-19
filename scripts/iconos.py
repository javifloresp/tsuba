# /// script
# dependencies = ["fonttools", "skia-pathops"]
# ///
"""Arma la fuente de los íconos de Tsuba, `crates/tsuba/assets/fonts/TsubaIconos.ttf`, con los SVG de `assets/icons`.

    uv run scripts/iconos.py

Cada ícono es un glifo del tamaño de su caja: a `n` px de letra mide `n` × `n` px. Su código es U+10F000 más su lugar en
`GLIFOS`, que es el mismo orden que el de `icons.rs` (lo revisa una prueba). Uno nuevo va al final de las dos listas.
"""

import re
import xml.etree.ElementTree as ET
from pathlib import Path

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

ASSETS = Path(__file__).resolve().parent.parent / "crates/tsuba/assets"
EM = 2048
GLIFOS = """
x sign-out pulse git-pull-request record git-merge check git-branch terminal-window arrow-square-out folder play
check-circle x-circle copy plus globe caret-down caret-up arrow-left arrow-right arrow-clockwise
agentes/claude agentes/codex agentes/antigravity agentes/gemini agentes/opencode
propios/samurai-tinta propios/samurai-mascara propios/campana propios/engrane propios/caret-right
""".split()


def forma(nombre):
    """El contorno relleno del SVG, sin encimes, y el lado de su caja."""
    raiz = ET.parse(ASSETS / "icons" / f"{nombre}.svg").getroot()
    x, y, w, h = map(float, raiz.get("viewBox").split())
    assert (x, y) == (0, 0) and w == h, nombre
    trazo = raiz.get("stroke-width")
    # La regla puede ir en la raíz, en el trazo o no estar. En los logos, sus huecos van en el mismo trazo.
    todo = ET.tostring(raiz, encoding="unicode")
    par = nombre.startswith("agentes/") or "evenodd" in todo
    total = pathops.Path()
    for p in raiz.iter("{http://www.w3.org/2000/svg}path"):
        uno = pathops.Path()
        parse_path(p.get("d"), uno.getPen(glyphSet=None))
        if trazo:
            uno.stroke(float(trazo), pathops.LineCap.BUTT_CAP, pathops.LineJoin.MITER_JOIN, 4)
        elif par:
            uno.fillType = pathops.FillType.EVEN_ODD
        uno.simplify(fix_winding=True)
        total = pathops.op(total, uno, pathops.PathOp.UNION)
    total.simplify(fix_winding=True)
    return total, w


glifos, nombres = {".notdef": TTGlyphPen(None).glyph()}, []
for ruta in GLIFOS:
    total, lado = forma(ruta)
    nombre = re.sub(r"[^a-z]", "_", Path(ruta).name)
    k = EM / lado
    pluma = TTGlyphPen(None)
    total.draw(TransformPen(Cu2QuPen(pluma, 0.5), (k, 0, 0, -k, 0, EM)))
    glifos[nombre] = pluma.glyph()
    nombres.append(nombre)

f = FontBuilder(EM, isTTF=True)
f.setupGlyphOrder([".notdef", *nombres])
f.setupCharacterMap({0x10F000 + i: n for i, n in enumerate(nombres)})
f.setupGlyf(glifos)
tabla = f.font["glyf"]
f.setupHorizontalMetrics({n: (EM, getattr(tabla[n], "xMin", 0)) for n in f.font.getGlyphOrder()})
f.setupHorizontalHeader(ascent=EM, descent=0)
# fontdb descarta una fuente sin `psName`.
f.setupNameTable({"familyName": "Tsuba Iconos", "styleName": "Regular", "psName": "TsubaIconos-Regular"})
f.setupOS2(sTypoAscender=EM, sTypoDescender=0, sTypoLineGap=0, usWinAscent=EM, usWinDescent=0, usWeightClass=400)
f.setupPost()
# Sin la fecha de hoy: los mismos SVG dan el mismo archivo.
f.setupHead(unitsPerEm=EM, created=0, modified=0)
f.font.recalcTimestamp = False
f.save(ASSETS / "fonts/TsubaIconos.ttf")
print(len(nombres), "íconos")
