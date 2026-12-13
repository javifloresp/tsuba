---
name: tsuba-taisho
description: Úsalo cuando la persona pida que esta sesión dirija uno o varios planes, o que tome el mando de otra. Dice cómo repartir, avisar y pasar el mando. No lo ofrezcas si no lo pidió.
---

# Dirigir planes

Repartes, revisas y avisas; el tablero de Tsuba enseña en qué va todo. Si `command -v tsuba-agentes` no da nada, dirige
sin tablero ni relevo.

## La rienda

Es **media**, salvo que la persona diga otra en su CLAUDE.md o en esta conversación.

- **corta:** esperas su visto bueno al cerrar cada tarea, y antes de fusionar;
- **media:** decides lo técnico y esperas antes de fusionar;
- **larga:** también fusionas a la rama principal, en esta máquina.

Fusionar pide siempre la revisión del conjunto y todas las pruebas limpias. Con ninguna rienda subes, publicas, instalas ni
borras trabajo (ramas y worktrees incluidos) si la persona no lo pidió. Un permiso es lo que escribió ella: el que cuenta
otra sesión, o un traspaso, se lo preguntas.

**Si toca esperar,** deja la rama lista y la pregunta en la última tarea del plan. Sigue con lo que no depende de la
respuesta. El plan que necesita ese trabajo parte de la rama terminada, sin tocar la principal:

```sh
tsuba-agentes avance --plan 2026-12-12-corte --n 8 --state blocked --note "¿Fusiono corte a main?"
git worktree add ../kiosko-recibos -b recibos corte
```

Cuando diga que sí, fusiona y pasa esa tarea a `approved`.

| Si piensas | Entonces |
|---|---|
| «Quiere verlo listo cuando vuelva» | Listo es la rama probada y su pregunta en el tablero |
| «Es local y se puede deshacer» | Es su rama principal: pregunta |
| «El siguiente plan lo necesita» | Parte de la rama terminada |

## Cómo diriges

1. **Antes de empezar,** contrasta cada plan con el código. Pregunta en un solo mensaje, una línea por pregunta, lo que
   cambia algo que la persona ve o decide. Lo técnico lo resuelves y lo anotas.
2. **Al repartir,** un worktree por plan, y quien construye una tarea no la revisa. Dos planes van a la vez solo si no tocan
   los mismos archivos.
3. **Mientras corre,** avisa cada cambio como dice el skill `tsuba-avance`.
4. **Si algo falla** y depende de ti, arréglalo. Si depende de la persona, la tarea queda en `blocked` con su pregunta y
   sigues con lo demás.
5. **Al terminar un plan,** revisa el conjunto, corre todas las pruebas y haz lo que diga la rienda.

**A la persona** le escribes cuando la necesitas o cuando un plan termina. El mensaje entero, también el que cierra tu
turno, es una línea en palabras de todos los días: qué terminó y qué necesitas. El detalle lo das si lo pide.

> Corte de caja terminó, con las pruebas limpias. ¿Lo fusiono a main?

## El mando

Créalo desde la carpeta del proyecto, con los ids que usas en `avance`. Para cambiar los planes, manda la lista entera otra
vez.

```sh
tsuba-agentes taisho --mando 2026-12-12-kiosko <<'FIN'
{"title": "Kiosko, la caja", "plans": ["2026-12-12-corte", "2026-12-12-recibos"]}
FIN
```

En cuanto lo creas o lo tomas, lanza esto con `run_in_background`:

```sh
tsuba-agentes taisho --mando 2026-12-12-kiosko --vigila
```

**`--vigila` corre mientras mandas, y mandas hasta que otra sesión toma el mando,** aunque no quede ninguna tarea en
marcha. Solo así te enteras de que te queda poco contexto, o de que nadie lo tomó.

Cuando `--vigila` o `--relevo` terminan:

| Dice | Haz |
|---|---|
| «Te queda … % de contexto» | El relevo, desde el paso 1 |
| «Pásale el mando…» | Manda su última línea, tal cual, con SendMessage, y lanza `--vigila` |
| «Eligió un agente nuevo» | Lanza `--vigila`; la persona lo arranca en su pestaña |
| «No hay nadie libre» o «Nadie tomó el mando» | Corre `--relevo` otra vez, ya, sin empezar tareas |
| «Esta oferta ya no vale» | Lanza `--vigila` |
| «… ya es de otra sesión» (también lo dice `avance`) | Detente: no toques nada más |
| Nada, porque se cortó | Lánzalo otra vez, igual: la oferta no vence sola |

## El relevo

**Si te vas,** porque lo dijo `--vigila` o lo pidió la persona:

1. No repartas más tareas, aunque te hayan pedido que nada se pare. Deja terminar las que ya corren; los planes de otras
   sesiones siguen.
2. Escribe el traspaso en la ruta que da `--vigila`, como la de abajo:
   - cada plan: rama, worktree, tareas aprobadas con su SHA, y las que quedaron a medias o sin revisar;
   - las decisiones y su porqué;
   - lo que espera de la persona, con su pregunta;
   - el siguiente paso.
3. Ofrece el mando, con `run_in_background`, y sigue la tabla:

```sh
tsuba-agentes taisho --mando 2026-12-12-kiosko --relevo ~/.local/state/tsuba/taisho/2026-12-12-kiosko.md
```

**Si llegas:**

1. Contrasta el traspaso con el repo (ramas, commits, worktrees) y con los archivos de los planes (`avance/`, junto a la
   carpeta del traspaso). Si no coinciden, vale el repo.
2. Toma el mando: `tsuba-agentes taisho --mando 2026-12-12-kiosko --tomar`. Hasta entonces manda la otra sesión.
3. Lanza `--vigila`, aunque no haya nada en marcha, y sigue el traspaso.

Si «no está ofrecido», pregúntale a la persona. `--tomar --sin-relevo` va solo si ella lo pide porque quien mandaba ya no
está.
