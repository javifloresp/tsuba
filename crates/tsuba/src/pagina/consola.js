// En el mundo de la app, solo en el marco principal. «d»: llegó esta página; «c»: una línea de su consola; «x»: hubo más.
(() => {
  const manda = (letra, texto) => webkit.messageHandlers.tsuba.postMessage(letra + texto);
  manda('d', location.href);
  // Una página que escribe sin parar no ahoga a la app. Los errores llevan su propia cuenta: son lo que se busca.
  const quedan = { linea: 1000, error: 200 };
  const linea = (cual, texto) => {
    if (quedan[cual] === 0) return;
    quedan[cual] -= 1;
    texto = String(texto);
    manda('c', texto.slice(0, 2000));
    if (quedan[cual] === 0 || texto.length > 2000) manda('x', '');
  };
  document.addEventListener('NOMBRE', (e) => {
    e.stopImmediatePropagation();
    linea('linea', e.detail);
  }, true);
  addEventListener('error', (e) => {
    const de = e.target;
    if (e.message) linea('error', `error: ${e.message} (${e.filename}:${e.lineno})`);
    else if (de && de !== window) linea('error', `error: no cargó ${de.src || de.href || de.localName}`);
  }, true);
  addEventListener('unhandledrejection', (e) => linea('error', `error: promesa sin atender: ${e.reason}`), true);
})();
