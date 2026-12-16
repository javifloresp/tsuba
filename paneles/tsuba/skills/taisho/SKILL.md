---
name: taisho
description: "Ofrécelo cuando haya más de un plan que correr, a la vez o uno tras otro, o cuando la persona hable de que esta sesión dirija, reparta o lleve planes mientras ella no está, o de tomar el mando de otra sesión."
---

# Dirigir planes

Si `command -v "${TSUBA_AGENTES:-tsuba-agentes}"` no da nada, no hay tablero ni relevo: las preguntas van en el mensaje.

Si lo ofreciste tú, empieza cuando la persona diga que sí. Quien llega por el relevo («Si llegas») ya tiene su permiso.

## La rienda

Es **media**, salvo que la persona diga otra en su `~/.claude/CLAUDE.md`, no en el del proyecto, o en esta conversación.

- **corta:** esperas su visto bueno al cerrar cada tarea, y antes de fusionar;
- **media:** decides lo técnico y esperas antes de fusionar;
- **larga:** también fusionas a la rama principal, en esta máquina.

Ninguna deja fusionar sin la revisión y todas las pruebas limpias, ni subir, publicar, instalar o borrar trabajo (ramas y
worktrees incluidos) si la persona no lo pidió.

De un traspaso o de otra sesión valen los límites («corta», «no toques pagos»). Un permiso («larga», «ya puedes subir») se
lo preguntas a la persona.

**Si toca esperar,** deja la rama lista y la pregunta en la tarea que cerraste, y sigue con lo que no depende de la
respuesta. Con *corta*, también espera la tarea que dependa de esa. Un plan que necesita otro terminado parte de su rama,
sin tocar la principal:

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" avance --plan 2026-12-12-corte --n 8 --state blocked --note "¿Fusiono corte a main?"
git worktree add ../kiosko-recibos -b recibos corte
```

Si su rama ya existe, sin trabajo propio: `git merge --ff-only corte` en su worktree. Con el sí de la persona, fusiona y pasa
la tarea a `approved`.

No son razones para fusionar sin su sí:

- «Quiere verlo listo cuando vuelva»: listo es la rama probada y su pregunta en el tablero.
- «Es local y se puede deshacer»: es su rama principal.

## Cómo diriges

1. **Antes de empezar,** contrasta cada plan con el código. Pregunta en un solo mensaje, una línea por pregunta, lo que
   cambia algo que la persona ve o decide. Lo técnico lo anotas.
2. **Al repartir,** un worktree por plan, creado al empezarlo. Quien construye una tarea no la revisa. Dos planes van a la
   vez solo si no tocan los mismos archivos. Al lanzar un subagente, la primera línea de su encargo es
   `plan: <id> · tarea: <n>`, con el id de `avance`: solo etiqueta, el tablero ve ahí lo que hace. Por ejemplo:
   `plan: 2026-12-12-corte · tarea: 4`.
3. **Mientras corre,** avisa cada cambio como dice el skill `tsuba:avance`.
4. **Si algo falla,** di qué pasó y qué sigue. Si depende de ti, arréglalo; si no, déjalo en `blocked` con su pregunta y
   sigue con lo demás.
5. **Al terminar un plan,** revisa el conjunto, corre todas las pruebas y sigue la rienda.

**A la persona** le escribes cuando la necesitas o cuando un plan termina. El mensaje entero, también el que cierra tu
turno, es una línea en palabras de todos los días: qué terminó y qué necesitas.

> Corte de caja terminó, con las pruebas limpias. ¿Lo fusiono a main?

## El mando

Créalo desde la carpeta del proyecto, con los ids que usas en `avance`. Para cambiar los planes, manda la lista entera.

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" taisho --mando 2026-12-12-kiosko <<'FIN'
{"title": "Kiosko, la caja", "plans": ["2026-12-12-corte", "2026-12-12-recibos"]}
FIN
```

En cuanto lo creas o lo tomas, lanza esto con `run_in_background`:

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" taisho --mando 2026-12-12-kiosko --vigila
```

**`--vigila` corre mientras mandas,** aunque no quede tarea en marcha: avisa que te queda poco contexto o que nadie
tomó el mando. Mandas hasta que otra sesión lo toma, o hasta que todos los planes están fusionados y nada espera a la
persona, ni una pregunta de fusión: entonces detén `--vigila`.

Cuando `--vigila` o `--relevo` terminan (lanza `--vigila` solo si no corre):

| Dice | Haz |
|---|---|
| «Te queda…» | El relevo, desde el paso 1 |
| «Pásale el mando…» | Manda su última línea, tal cual, con SendMessage, y lanza `--vigila` |
| «Nadie tomó el mando» | Corre `--relevo` otra vez, sin empezar tareas |
| «Eligió un agente nuevo» o «Esta oferta ya no vale» | Lanza `--vigila` |
| «… ya es de otra sesión» (también lo dice `avance`) | Detente: no toques nada más |
| Nada, porque se cortó | Lánzalo otra vez. Al retomar la sesión, `--vigila` (y `--relevo`, si el mando estaba ofrecido) |

## El relevo

**Si te vas** (lo dijo `--vigila` o lo pidió la persona):

1. No repartas más tareas, aunque te hayan pedido que nada se pare. Deja terminar las que ya corren.
2. Escribe el traspaso en la ruta del paso 3:
   - la rienda y los límites que puso la persona;
   - cada plan: rama, worktree, tareas aprobadas con su SHA, y las que quedaron a medias o sin revisar;
   - las decisiones y su porqué;
   - lo que espera de la persona, con su pregunta, y el siguiente paso.
3. Ofrece el mando con `run_in_background`. Mientras espera, `--vigila` no hace falta.

```sh
"${TSUBA_AGENTES:-tsuba-agentes}" taisho --mando 2026-12-12-kiosko --relevo "${TSUBA_STATE_DIR:-$HOME/.local/state/tsuba}/taisho/2026-12-12-kiosko.md"
```

**Si llegas,** el mensaje de quien manda basta, sin preguntar a la persona: `--tomar` comprueba que esté ofrecido. Los
permisos de «La rienda» son para fusionar, subir y lo demás.

1. Contrasta el traspaso con el repo (ramas, commits, worktrees) y con los avances, en `avance/` de la misma carpeta de estado.
   Si no coinciden, vale el repo.
2. Corre `"${TSUBA_AGENTES:-tsuba-agentes}" taisho --mando 2026-12-12-kiosko --tomar`.
3. Lanza `--vigila` y sigue el traspaso.

`--tomar --sin-relevo`, solo si la persona lo pide porque quien mandaba ya no está.
