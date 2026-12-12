# /// script
# dependencies = ["pillow", "numpy"]
# ///
"""Convierte una imagen en un grabado de línea de Tsuba (spec principal 6.6).

La luz de la imagen se vuelve líneas diagonales que engruesan donde hay luz y ondulan un poco, en hueso (#cdc4ba)
opaco sobre transparente, como `crates/tsuba/assets/arte/grabado-*.png`.

    uv run scripts/grabado.py fuente.jpg salida.png [--invertir] [--recorte x0,y0,x1,y1] [--vineta 0.3]

Las líneas van cada 4.4 px a 39°, como las de los grabados del Met.

- `--invertir`: lo oscuro hace las líneas, para un dibujo en tinta sobre papel.
- `--desenfoque`: en px, antes de grabar. Vuelve tono el rayado propio de un dibujo, para que no se cruce con el
  de las líneas.
- `--recorte`: en fracciones de la imagen, antes de todo lo demás.
- `--vineta`: apaga los bordes en elipse; el número es qué tanto del radio tarda en apagarse (0.3, un tercio).
- `--suelo`: la luz por debajo de este valor no hace líneas, para que un fondo oscuro con humo quede limpio.
"""

import argparse

import numpy as np
from PIL import Image, ImageFilter

HUESO = (205, 196, 186)
PERIODO = 4.4
ANGULO = 39.0
ONDA = 0.8
LARGO_ONDA = 70.0


def luz(img: Image.Image, invertir: bool, gamma: float, suelo: float) -> np.ndarray:
    gris = np.asarray(img.convert("L"), dtype=np.float32) / 255.0
    if invertir:
        gris = 1.0 - gris
    bajo, alto = np.percentile(gris, [2, 99.5])
    gris = np.clip((gris - bajo) / max(alto - bajo, 1e-6), 0.0, 1.0)
    gris = np.clip((gris - suelo) / (1.0 - suelo), 0.0, 1.0)
    return gris**gamma


def vineta(h: int, w: int, fuerza: float) -> np.ndarray:
    """1 en el centro y 0 en los bordes, en elipse: borra lo que rodea a la figura."""
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    r = np.hypot((x - w / 2) / (w / 2), (y - h / 2) / (h / 2))
    return np.clip((1.0 - r) / fuerza, 0.0, 1.0)


def grabar(l: np.ndarray) -> np.ndarray:
    h, w = l.shape
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    t = np.radians(ANGULO)
    a_lo_largo = x * np.cos(t) - y * np.sin(t)
    a_traves = x * np.sin(t) + y * np.cos(t)
    u = a_traves + ONDA * np.sin(2 * np.pi * a_lo_largo / LARGO_ONDA)
    fase = (u / PERIODO) % 1.0
    distancia = np.abs(fase - 0.5) * 2.0
    return distancia > 1.0 - l


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("fuente")
    p.add_argument("salida")
    p.add_argument("--alto", type=int, default=1060)
    p.add_argument("--gamma", type=float, default=1.3)
    p.add_argument("--suelo", type=float, default=0.15)
    p.add_argument("--invertir", action="store_true")
    p.add_argument("--recorte")
    p.add_argument("--vineta", type=float, default=0.0)
    p.add_argument("--desenfoque", type=float, default=0.0)
    a = p.parse_args()

    img = Image.open(a.fuente)
    if a.recorte:
        x0, y0, x1, y1 = (float(v) for v in a.recorte.split(","))
        w, h = img.size
        img = img.crop((int(x0 * w), int(y0 * h), int(x1 * w), int(y1 * h)))
    escala = a.alto / img.height
    img = img.convert("RGB").resize((round(img.width * escala), a.alto), Image.LANCZOS)
    if a.desenfoque > 0:
        img = img.filter(ImageFilter.GaussianBlur(a.desenfoque))

    l = luz(img, a.invertir, a.gamma, a.suelo)
    if a.vineta > 0:
        l = l * vineta(*l.shape, a.vineta)
    tinta = grabar(l)

    out = np.zeros((*tinta.shape, 4), dtype=np.uint8)
    out[tinta] = (*HUESO, 255)
    resultado = Image.fromarray(out, "RGBA")
    caja = resultado.getbbox()
    if caja:
        resultado = resultado.crop(caja)
    resultado.save(a.salida, optimize=True)


if __name__ == "__main__":
    main()
