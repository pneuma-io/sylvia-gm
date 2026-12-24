// @ts-check
/* Whether the fight can be played here, and what the page says when it can't: on a phone, in a
   window too small for the map, in an old browser, without the memory, or when it takes too long.

   It loads first and is written for browsers too old to read the page's other scripts, so that
   they get the message too. */
(function () {
  'use strict';

  // The desktop app's own smallest window.
  var WIDTH = 960;
  var page = /** @type {any} */ (window);
  var asked = false;
  var said = '';

  /** Say why the fight isn't here: one of the reasons in body.html, and what the browser reported.
   *  @param {string} why @param {string} [reported] */
  function tell(why, reported) {
    said = why;
    var reasons = document.querySelectorAll('[data-lab-why]');
    for (var at = 0; at < reasons.length; at += 1)
      /** @type {HTMLElement} */ (reasons[at]).hidden = reasons[at].getAttribute('data-lab-why') !== why;
    /** @type {HTMLElement} */ (document.getElementById('lab-reason')).textContent = reported || '';
    /** @type {HTMLElement} */ (document.getElementById('lab-reported')).hidden = !reported;
    document.body.classList.add('lab-cannot-run');
  }

  function clear() {
    said = '';
    document.body.classList.remove('lab-cannot-run');
  }

  /** What the page needs and this browser hasn't got. */
  function missing() {
    if (!page.WebAssembly || !page.WebAssembly.compileStreaming) return 'WebAssembly';
    if (!page.Worker) return 'Web workers';
    if (!page.DecompressionStream) return 'DecompressionStream';
    if (!Object.hasOwn) return 'Object.hasOwn';
    if (!page.crypto || !page.crypto.randomUUID) return 'crypto.randomUUID';
    if (!page.CSS || !page.CSS.supports('selector(:has(*))')) return 'CSS :has()';
    if (!page.CSS.supports('color', 'color-mix(in srgb, red, blue)')) return 'CSS color-mix()';
    return '';
  }

  /** Only a finger to point with. @returns {boolean} */
  function touchOnly() {
    return page.matchMedia('(any-pointer: coarse)').matches && !page.matchMedia('(any-pointer: fine)').matches;
  }

  /** Call `begin` once the fight can be played here, which may be when the window is made wider.
   *  @param {() => void} begin */
  function when(begin) {
    asked = true;
    if (said) return;
    if (window.innerWidth >= WIDTH) return begin();
    tell('window');
    window.addEventListener('resize', function wider() {
      if (window.innerWidth < WIDTH) return;
      window.removeEventListener('resize', wider);
      clear();
      begin();
    });
  }

  page.SylviaLabCanRun = { tell: tell, clear: clear, when: when };

  var lacks = missing();
  if (touchOnly()) tell('computer');
  else if (lacks) tell('browser', lacks + ' is missing.');
  window.addEventListener('load', function () {
    if (!asked && !said) tell('browser', 'The page’s own scripts didn’t start.');
  });
})();
