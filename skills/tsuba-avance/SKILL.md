---
name: tsuba-avance
description: Úsalo cuando corras un plan de varias tareas (con subagentes o en esta sesión) y quieras que la persona vea en Tsuba en qué va, sin preguntar. Dice cómo avisar cada cambio con `tsuba-agentes avance`. No lo uses si ya escribes el avance con raccoon-orchestrator, porque Tsuba lee ese archivo.
---

# Avisar en qué va un plan

Tsuba dibuja el plan en una tarjeta: la tarea que corre, las hechas y por qué está parado. Sale en la pestaña de la
sesión que dirige el plan y en las que estén en su carpeta. Para eso, avisa cada cambio en el momento en que pasa.

- **Comprueba que el comando existe** con `command -v tsuba-agentes`. Si no está, trabaja sin avisar.
- **Avisa quien dirige el plan, no sus subagentes.** La tarjeta sale en la pestaña de la sesión que corre el comando.
- **Un plan se avisa por un solo lado.** Si también lo escribes con raccoon-orchestrator, la tarjeta cambia de uno a otro.

## Al empezar

Elige un id, con letras, números, «-» y «_», y úsalo en todos los avisos. Manda el plan con todas sus tareas en
`pending`:

```sh
tsuba-agentes avance --plan 2026-12-12-barra <<'FIN'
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
tsuba-agentes avance --plan 2026-12-12-barra --n 1 --state implementing
tsuba-agentes avance --plan 2026-12-12-barra --n 1 --state reviewing
tsuba-agentes avance --plan 2026-12-12-barra --n 1 --state approved --sha c3d13a1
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
tsuba-agentes avance --plan 2026-12-12-barra --n 2 --state blocked --note "¿La barra va arriba o abajo?"
```

Al terminar la última tarea, pásala a `approved`: el plan queda como «listo» hasta que la persona lo cierre.

Las horas y la sesión las pone el comando. Para agregar o quitar una tarea, manda otra vez el plan entero, con cada una en
su estado de ahora: conserva las horas que ya tenía. Haz lo mismo si el comando dice en los errores que no pudo guardar;
no detiene tu trabajo.
