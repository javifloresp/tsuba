// En el mundo de la página: pasa a la app lo que escribe en su consola, y lo escribe igual. No deja nada a la vista en
// `window`. Toma lo que necesita antes de que la página lo pueda cambiar, y lo convierte a su manera: sin `toJSON` ni
// getters de la página, y sin pasar de los topes de la app (`consola.js`). Un Proxy sí nota que se le mira.
(() => {
  const Evento = CustomEvent, manda = document.dispatchEvent.bind(document);
  const aplica = Reflect.apply, define = Object.defineProperty, describe = Object.getOwnPropertyDescriptor;
  const llaves = Reflect.ownKeys, esArreglo = Array.isArray, Texto = String, tiene = Object.hasOwn;
  // El valor de una propiedad propia, sin buscar en la cadena de prototipos ni correr getters.
  const propio = (v, llave) => {
    const d = describe(v, llave);
    return d && tiene(d, 'value') ? d.value : undefined;
  };
  const esPrototipo = Object.prototype.isPrototypeOf, deError = Error.prototype;
  const corta = String.prototype.slice, codigo = String.prototype.charCodeAt;
  // Los topes de `consola.js`: líneas, y lo que mide cada una, más uno para que sepa que había más. Y hasta dónde se mira.
  const LINEAS = 1000, LARGO = 2001, HONDO = 3, CUANTAS = 50;
  let quedan = LINEAS;
  // Volvió de la caché: la app empieza su consola otra vez. Uno que arme la página no cuenta (`isTrusted` no se finge).
  addEventListener('pageshow', (e) => { if (e.isTrusted && e.persisted) quedan = LINEAS; }, true);

  const comillas = (s) => {
    let dice = '"';
    for (let i = 0; i < s.length && dice.length < LARGO; i += 1) {
      const c = aplica(codigo, s, [i]);
      if (c === 34 || c === 92) dice += '\\' + s[i];
      else if (c < 32) dice += c === 10 ? '\\n' : ' ';
      else dice += s[i];
    }
    return dice + '"';
  };
  // `cabe`: lo que falta para el tope de la línea; lo que pase de ahí no se mira. `suelto`: un texto va sin comillas.
  const dice = (v, cabe, hondo, suelto) => {
    if (cabe <= 0) return '';
    switch (typeof v) {
      case 'string': return suelto ? aplica(corta, v, [0, cabe]) : comillas(aplica(corta, v, [0, cabe]));
      case 'function': {
        const nombre = propio(v, 'name');
        return `ƒ ${typeof nombre === 'string' ? nombre : ''}`;
      }
      case 'object': break;
      default: return Texto(v);
    }
    if (v === null) return 'null';
    if (aplica(esPrototipo, deError, [v])) {
      const mensaje = propio(v, 'message');
      return `Error: ${typeof mensaje === 'string' ? aplica(corta, mensaje, [0, cabe]) : ''}`;
    }
    const arreglo = esArreglo(v);
    if (hondo >= HONDO) return arreglo ? '[…]' : '{…}';
    const todas = llaves(v);
    let linea = arreglo ? '[' : '{', n = 0;
    for (let i = 0; i < todas.length; i += 1) {
      const llave = todas[i];
      if (typeof llave !== 'string' || (arreglo && llave === 'length')) continue;
      if (n === CUANTAS || linea.length >= cabe) {
        linea += ',…';
        break;
      }
      const d = describe(v, llave);
      if (!d?.enumerable) continue;
      const valor = tiene(d, 'value') ? dice(d.value, cabe - linea.length, hondo + 1, false) : '(getter)';
      linea += (n === 0 ? '' : ',') + (arreglo ? '' : comillas(llave) + ':') + valor;
      n += 1;
    }
    return linea + (arreglo ? ']' : '}');
  };

  for (const nombre of ['log', 'info', 'warn', 'error', 'debug']) {
    const propiedad = describe(console, nombre);
    if (typeof propiedad?.value !== 'function') continue;
    propiedad.value = new Proxy(propiedad.value, {
      apply(funcion, yo, dados) {
        // Pasado el tope, la app ya no lo guarda: ni se mira.
        if (quedan > 0) {
          quedan -= 1;
          try {
            let linea = `${nombre}:`;
            for (let i = 0; i < dados.length && linea.length < LARGO; i += 1) {
              linea += ` ${dice(dados[i], LARGO - linea.length, 0, true)}`;
            }
            manda(new Evento('NOMBRE', { __proto__: null, detail: linea }));
          } catch {}
        }
        return aplica(funcion, yo, dados);
      },
    });
    define(console, nombre, propiedad);
  }
})();
