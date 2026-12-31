## 0.4.0

- Las terminales muestran imágenes con el protocolo de kitty, solo si van en la propia secuencia (`t=d`): por ruta se rechazan.
- El cajón puede abrir en modo vista con teclas de vim y listar las pestañas de cada proyecto: `vim` y `pestanas` en `[cajon]`, en `tsuba.toml`.
- El tema se vuelve a leer si cambia su archivo.
- En Linux, los avisos pueden salir como notificaciones del escritorio: `escritorio = true` en `[avisos]`.
- El estado de los agentes queda en `agentes/ahora.json`, en la carpeta de estado, para mostrarlo en una barra.

## 0.3.0

- Copiar por OSC 52 ya no pasa en silencio: desde el panel con foco avisa y ⌘Z deshace; desde otro panel pide ⌘C.
- El estado por OSC 7501 solo cuenta si hay un agente al frente del panel: un `cat` o un `ssh` no lo cambian.
- La pestaña se tiñe y respira según el estado del agente: trabaja, te espera o terminó.
- Los temas vienen dentro de la app; los propios van en `~/.config/tsuba/themes`.

## 0.2.0

- Tsuba vive en sus paneles: nada en la configuración global de Claude Code.
