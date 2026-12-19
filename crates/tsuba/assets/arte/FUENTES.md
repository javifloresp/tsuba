# De dónde salen los grabados y los sonidos

Los quince grabados del panel del proyecto (`grabado-*.png`, spec principal §6.6) son grabados de línea. Tsuba se
publica, así que solo entra arte de dominio público o propio. Siete salen de fotos de la colección del Metropolitan
Museum of Art: cada obra va con su página en el Met, y su licencia se revisó contra la API del Met
(`collectionapi.metmuseum.org/public/collection/v1/objects/<número>`).

| Grabado | Obra | Met | Licencia |
|---|---|---|---|
| `grabado-crisipo.png` | Cabeza de mármol de Crisipo | [251787](https://www.metmuseum.org/art/collection/search/251787) | dominio público (Met Open Access, `isPublicDomain: true`) |
| `grabado-seneca.png` | El busto de Séneca en un nicho (Lucas Vorsterman) | [387848](https://www.metmuseum.org/art/collection/search/387848) | dominio público (Met Open Access, `isPublicDomain: true`) |
| `grabado-quilon.png` | Quilón, filósofo espartano (Jan Muller) | [374021](https://www.metmuseum.org/art/collection/search/374021) | dominio público (Met Open Access, `isPublicDomain: true`) |
| `grabado-casco.png` | Cabeza con casco corintio | [242361](https://www.metmuseum.org/art/collection/search/242361) | dominio público (Met Open Access, `isPublicDomain: true`) |
| `grabado-samurai.png` | Samurái, Yokohama (Felice Beato) | [285902](https://www.metmuseum.org/art/collection/search/285902) | dominio público (Met Open Access, `isPublicDomain: true`) |
| `grabado-menpo.png` | Máscara (*menpō*) de armadura | [22520](https://www.metmuseum.org/art/collection/search/22520) | dominio público (Met Open Access, `isPublicDomain: true`) |
| `grabado-armadura.png` | Armadura (*gusoku*) con casco de cuernos | [22606](https://www.metmuseum.org/art/collection/search/22606) | dominio público (Met Open Access, `isPublicDomain: true`) |

## Generadas con Gemini por Javier

Ocho salen de imágenes que Javier generó con Gemini. Google no reclama la propiedad de lo que se genera (términos de
la API de Gemini). El grabado sale del original con `scripts/grabado.py`; en el comando, `…` es la carpeta del
original. Los originales no van en el repo.

| Grabado | Original | Comando |
|---|---|---|
| `grabado-estoico.png` | `gemini-estoico.jpg` | `uv run scripts/grabado.py …/gemini-estoico.jpg grabado-estoico.png --suelo 0.2 --alto 1450` |
| `grabado-hoplita.png` | `gemini-hoplita.jpg` | `uv run scripts/grabado.py …/gemini-hoplita.jpg grabado-hoplita.png --suelo 0.2 --alto 1450` |
| `grabado-oni.png` | `gemini-oni.jpg` | `uv run scripts/grabado.py …/gemini-oni.jpg grabado-oni.png --invertir --suelo 0.55 --gamma 1.5 --vineta 0.35` |
| `grabado-ronin.png` | `gemini-ronin.jpg` | `uv run scripts/grabado.py …/gemini-ronin.jpg grabado-ronin.png --invertir --suelo 0.45 --gamma 1.5 --vineta 0.3 --recorte 0.3,0.05,1,1 --desenfoque 1.5` |
| `grabado-kabuto.png` | `gemini-kabuto.jpg` | `uv run scripts/grabado.py …/gemini-kabuto-recortado.png grabado-kabuto.png --suelo 0.2 --gamma 1.2` |
| `grabado-cuernos.png` | `gemini-cuernos.jpg` | `uv run scripts/grabado.py …/gemini-cuernos.jpg grabado-cuernos.png --invertir --suelo 0.45 --gamma 1.5 --vineta 0.3 --alto 1060` |
| `grabado-katana.png` | `gemini-katana.jpg` | `uv run scripts/grabado.py …/gemini-katana.jpg grabado-katana.png --invertir --suelo 0.5 --gamma 1.5 --vineta 0.28 --alto 1060` |
| `grabado-taisho.png` | `gemini-taisho.jpg` | `uv run scripts/grabado.py …/gemini-taisho-recortado.png grabado-taisho.png --suelo 0.16 --gamma 1.05 --alto 1130` |

El del kabuto sale de `gemini-kabuto-recortado.png`, en la misma carpeta: la figura recortada a mano del original, en su
canal rojo, para que el dorado y la máscara den luz y el papel no. El del taisho, igual, de `gemini-taisho-recortado.png`,
con más luz en la máscara, que es negra.

## Sonidos

Cada clase de aviso suena distinto cuando sale por primera vez (`sonido.rs`). Los tres son grabaciones de Wikimedia
Commons, recortadas y normalizadas con ffmpeg desde el original: el recorte de cada uno va en su fila, y los tres llevan
`loudnorm=I=-18:TP=-2`, mono, AAC a 128k. Los originales no van en el repo. Para Linux, cada m4a va también en Ogg
Vorbis con el mismo nombre (`ffmpeg -i X.m4a -c:a libvorbis -q:a 5 X.ogg`): `pw-play` no lee AAC.

| Sonido | Grabación | Commons | Licencia | Recorte |
|---|---|---|---|---|
| `sonidos/hyoshigi.m4a` (permiso) | hyōshigi: una grabación de claves, dos palos de madera (no hay hyōshigi libre) | [`File:Claves.ogg`](https://commons.wikimedia.org/wiki/File:Claves.ogg) | dominio público | `-ss 0 -t 1.35`, fade out 0,2 s |
| `sonidos/pregunta-shakuhachi.m4a` (pregunta) | shakuhachi, inicio de *Shika no tōne* (Araki Kodō III, 1879–1935) | [`File:Shikanotoone.ogg`](https://commons.wikimedia.org/wiki/File:Shikanotoone.ogg) | dominio público | `-ss 1.3 -t 3.5`, fade in 0,15 s, fade out 1 s |
| `sonidos/termino-koto.m4a` (terminó) | una nota de koto | [`File:Koto performance.ogg`](https://commons.wikimedia.org/wiki/File:Koto_performance.ogg) | CC BY 3.0: pide crédito | `-ss 3.45 -t 2.0`, fade out 0,7 s |

El crédito del koto, que va también en las licencias de la app (`sonidos/CREDITOS.txt`): «Koto performance», de
Torsodog, en Wikimedia Commons, bajo [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/); recortado y normalizado.
