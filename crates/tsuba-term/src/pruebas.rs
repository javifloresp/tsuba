//! Ayudas para las pruebas: aquí y, con la feature `pruebas`, en los crates que dependen de este.

/// Un script de `sh` que deja en primer plano del panel un proceso que se llama `nombre` y corre `script`.
///
/// Copia `/bin/bash` a una carpeta temporal con ese nombre y hace `exec` de la copia: así el proceso que lanzó el panel
/// es ella, y su nombre es el que lee `proc::process_name`. Un enlace no sirve (el proceso conserva el nombre del
/// destino), y en macOS una copia sin firmar la mata el sistema al correrla (código 137): por eso se firma en local.
/// `script` va por archivo, sin escapar comillas, y lo primero que hace la copia es borrar la carpeta.
///
/// `nombre` es un nombre de archivo simple, como `claude` o `2.1.352`.
pub fn como_agente(nombre: &str, script: &str) -> String {
    format!(
        r#"d=$(mktemp -d) || exit 1
cp /bin/bash "$d/{nombre}" || exit 1
if command -v codesign >/dev/null 2>&1; then codesign -fs - "$d/{nombre}" 2>/dev/null || exit 1; fi
cat > "$d/.guion" <<'TSUBA_PRUEBA_FIN'
rm -rf "$1"; shift
{script}
TSUBA_PRUEBA_FIN
exec "$d/{nombre}" "$d/.guion" "$d"
"#
    )
}
