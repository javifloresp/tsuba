---
name: avance
description: "Ofrécelo cuando vayas a correr un plan de varias tareas, con subagentes o en esta sesión: así la persona ve en Tsuba en qué va sin preguntar. Ofrecer este skill es decirle que lo verá ahí, sin pedirle permiso ni esperar su respuesta. Con más de un plan, ofrécele tsuba:taisho, y úsalo si te pidió que los dirijas."
---

# Avisar en qué va un plan

Tsuba dibuja el plan en una tarjeta: la tarea que corre, las que faltan, las hechas y por qué está parado. Sale
solo en la pestaña de la sesión que dirige el plan. Para eso, avisa cada cambio en el momento en que pasa.

- **Comprueba que el comando existe** con `command -v "${TSUBA_AGENTES:-tsuba-agentes}"` (`$TSUBA_AGENTES` es el
  de esta Tsuba; el del `PATH` puede ser una copia vieja). Si no está, trabaja sin avisar.
- **Avisa quien dirige el plan, no sus subagentes.** La tarjeta sale en la pestaña de la sesión que corre el comando.
- **Con más de un plan,** ofrécele a la persona el skill `tsuba:taisho`, y úsalo si te pidió dirigirlos. Si no lo
  quiere, cada plan se avisa como aquí, con su propio id.

## Al empezar

Elige un id, con letras, números, «-» y «_», y úsalo en todos los avisos. Manda el plan con todas sus tareas en
`pending`:

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" avance --plan 2026-12-12-barra <<'FIN'
{
  "title": "La barra de abajo",
  "plans": [{
    "name": "La barra de abajo",
    "plan": "docs/plans/2026-12-12-v1-7-barra.md",
    "worktree": "/Users/ana/Sites/tsuba-barra",
    "branch": "barra",
    "tasks": [
      {"n": 1, "title": "Las medidas", "state": "pending"},
      {"n": 2, "title": "El dibujo", "state": "pending"}
    ]
  }]
}
FIN
```

- `worktree` es la carpeta donde se trabaja, entera o con `~/`.
- Los títulos, cortos: caben unas 22 letras.
- Dos planes a la vez son dos ids.

## En cada cambio

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" avance --plan 2026-12-12-barra --n 1 --state implementing
"${TSUBA_AGENTES:-tsuba-agentes}" avance --plan 2026-12-12-barra --n 1 --state reviewing
"${TSUBA_AGENTES:-tsuba-agentes}" avance --plan 2026-12-12-barra --n 1 --state approved --sha c3d13a1
```

| Cuándo | `--state` |
|---|---|
| Tomas la tarea | `implementing` |
| Está en revisión | `reviewing` |
| La revisión pidió arreglos | `fixing` |
| Quedó aprobada | `approved`, con `--sha` |
| Necesitas algo de la persona | `blocked`, con `--note` |

La nota es lo que la persona tiene que contestar o hacer, en una línea de hasta 80 letras. El siguiente cambio de esa
tarea la quita: si vuelves a `blocked`, repítela.

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" avance --plan 2026-12-12-barra --n 2 --state blocked --note "¿La barra va arriba o abajo?"
```

Al terminar la última tarea, pásala a `approved`: el plan queda como «listo» hasta que la persona lo cierre.

Las horas y la sesión las pone el comando. Para agregar o quitar una tarea, manda otra vez el plan entero, con cada una en
su estado de ahora: conserva las horas que ya tenía. Haz lo mismo si el comando dice en los errores que no pudo guardar;
no detiene tu trabajo.
