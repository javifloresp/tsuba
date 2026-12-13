// En el mundo de la página: pasa a la app lo que escribe en su consola, y lo escribe igual. No deja nada a la vista en
// `window`. Toma lo que necesita antes de que la página lo pueda cambiar.
(() => {
  const Evento = CustomEvent, manda = document.dispatchEvent.bind(document);
  const aplica = Reflect.apply, define = Object.defineProperty, describe = Object.getOwnPropertyDescriptor;
  const json = JSON.stringify, Texto = String, Falla = Error;
  const dice = (v) => {
    try {
      if (typeof v === 'string') return v;
      if (v instanceof Falla) return Texto(v);
      const j = json(v);
      return j === undefined ? Texto(v) : j;
    } catch {
      try { return Texto(v); } catch { return '?'; }
    }
  };
  for (const nombre of ['log', 'info', 'warn', 'error', 'debug']) {
    const propiedad = describe(console, nombre);
    if (typeof propiedad?.value !== 'function') continue;
    propiedad.value = new Proxy(propiedad.value, {
      apply(funcion, yo, dados) {
        try {
          let linea = `${nombre}:`;
          for (let i = 0; i < dados.length; i += 1) linea += ` ${dice(dados[i])}`;
          manda(new Evento('NOMBRE', { detail: linea }));
        } catch {}
        return aplica(funcion, yo, dados);
      },
    });
    define(console, nombre, propiedad);
  }
})();
