---
name: pagina
description: "Ofrécelo cuando hagas o cambies un boceto, un HTML o algo que se vea en un servidor local: para enseñárselo a la persona a un lado de su terminal, o para ver tú cómo quedó antes de decir que está listo. No da clics ni escribe en la página."
---

# Enseñar una página y revisarla

Tsuba tiene un explorador a la derecha de la terminal. Abre ahí lo que hiciste, míralo tú primero, y avisa cuando esté
bien. No le quita las teclas a la persona ni la cambia de pestaña.

- **Comprueba que se puede** con `"${TSUBA_AGENTES:-tsuba-agentes}" pagina`, sin nada más: explica cómo se usa. Si no
  existe o dice que no conoce `pagina`, dale a la persona la ruta del archivo.
- **Fuera de Tsuba no funciona:** hace falta `$TSUBA_PANE`.

## Cómo

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" pagina bocetos/caja.html        # o https://…, o localhost:3000
"${TSUBA_AGENTES:-tsuba-agentes}" pagina captura                  # imprime la ruta de un PNG: léelo
"${TSUBA_AGENTES:-tsuba-agentes}" pagina captura --a caja.png     # y lo copia ahí
"${TSUBA_AGENTES:-tsuba-agentes}" pagina texto                    # lo que se lee en la página
"${TSUBA_AGENTES:-tsuba-agentes}" pagina consola                  # lo que escribió en su consola, con sus errores
```

1. Ábrela. Termina cuando la página carga, o dice por qué no cargó.
2. Pide `captura` y **mira la imagen**. Pide `consola` si algo no se ve o no responde.
3. Corrige el archivo: con la página a la vista, se recarga sola al guardar. No la abras otra vez.
4. Avisa a la persona cuando esté bien, y dile qué mirar.

## Lo que hay que saber

- **La captura es lo que se ve,** no la página entera. Si la pestaña no está a la vista, las animaciones de entrada no
  corren y puede salir a medias: repítela o dilo.
- **«La persona está usando el explorador»:** no insistas ni lo vuelvas a intentar en bucle. Dale la ruta o la dirección
  para que la abra con ⌘+clic.
- **«Esa página es de la persona»:** llegó en ella a otro sitio, abrió uno de fuera desde la dirección o con ⌘+clic, o
  escribió en un sitio de fuera. No busques otra forma de verla. Para enseñar lo tuyo, vuelve a abrirlo.
- **Lo que Tsuba no nota:** que la persona entre a una cuenta sin teclear (un código QR, una llave de acceso) en un sitio
  que abriste tú, y lo que haga en `localhost`, que siempre cuenta como de esta Mac. No le pidas que entre a nada en lo que
  abriste, y si ves algo suyo, no lo leas ni lo copies.
- **Solo abre páginas:** archivos `.html` o `.htm` con un solo nombre en el disco (sin enlaces duros), o direcciones. Lo
  que use la página (CSS, imágenes, JS) va en su carpeta.
- **Si la persona escondió el explorador,** no lo vuelve a sacar que abras lo mismo. Déjalo así.
- **Los sitios de fuera se abren sin la sesión de nadie:** si uno pide entrar con una cuenta, no lo vas a ver por dentro.
- **En Linux** solo abre el navegador; `captura`, `texto` y `consola` dicen que ahí no se puede.
