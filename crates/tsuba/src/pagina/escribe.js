// En el mundo de la app y en todos los marcos, también el de un inicio de sesión: avisa que la persona escribió, pegó o
// soltó algo, y en dónde. Solo lo que hace ella (`isTrusted`), y no las teclas con que se recorre la página.
(() => {
  const recorre = /^(Arrow|Page|Home$|End$|Escape$|Tab$|Shift$|Control$|Alt$|Meta$|CapsLock$|Fn$)/;
  let avisado = false;
  const avisa = (e) => {
    if (avisado || !e.isTrusted || (e.type === 'keydown' && recorre.test(e.key))) return;
    avisado = true;
    webkit.messageHandlers.tsuba.postMessage('e' + location.href);
  };
  for (const que of ['keydown', 'input', 'paste', 'drop']) addEventListener(que, avisa, true);
})();
