// @ts-check
/* Sylvia GM — weapon rig motion for committed weapon changes, and the weapon card (window.SylviaRigMotion). */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  const { escapeHtml } = window.SylviaDom;
  const {
    actionBindsActor,
    displayIdentifier,
    gameName,
    gamePanels,
    panelIdentifierLabel,
    projectedActorEntity,
    weaponRigMarkup,
  } = window.SylviaGamePanels;
  // ---- End of imports ----

  // ---- Rig motion for committed weapon changes (accepted suite; phase plans from the effects demo) ----
  const RIG_EASE = 'cubic-bezier(.3,.7,.2,1)';
  /** @type {Record<string, [number, number]>} */
  const RIG_PORT = { bolt: [194, 58], rifle: [210, 57], pump: [156, 59] };
  /**
   * @typedef {JsonRecord} RigWeapon
   * @typedef {NonNullable<ReturnType<typeof rigWeaponSnapshot>>} RigSnapshot
   * @typedef {{ kind: string, retained?: boolean, needsCycle?: boolean, chamberAfter?: string, ejected?: string | null }} RigStep
   * @typedef {{ label: string, ms: number, run: (svg: Element) => (Animation | null)[] }} RigPhase
   * @typedef {{ svg: any, actorId: string, surfaceId: string, context: string, weaponId: unknown, revision: number,
   *   done: boolean, label: string, rest: string, finish: () => void }} RigRun
   */
  /** @param {RigWeapon | null | undefined} weapon */
  function rigWeaponSnapshot(weapon) {
    if (!weapon || typeof weapon !== 'object') return null;
    return {
      id: weapon.id,
      feed: weapon.feed,
      mechanism: weapon.mechanism,
      chamber: weapon.chamber,
      needs_cycle: weapon.needs_cycle === true,
      magazine: weapon.magazine?.id ?? null,
      rounds: Number.isInteger(weapon.magazine?.rounds) ? weapon.magazine.rounds : null,
      retained: Array.isArray(weapon.retained_magazines) ? weapon.retained_magazines.length : null,
    };
  }
  // What changed between two committed states of the same weapon, in the order it happens.
  /** @param {RigSnapshot | null | undefined} before @param {RigSnapshot | null | undefined} after @returns {RigStep[]} */
  function rigManipulations(before, after, { gap = 1 } = {}) {
    if (!before || !after || before.id !== after.id) return [];
    const kinds = [];
    const sameMagazine = before.magazine === after.magazine;
    if (
      after.feed !== 'TUBE' &&
      before.magazine !== null &&
      after.magazine !== null &&
      before.magazine !== after.magazine
    ) {
      kinds.push({
        kind: 'reload',
        retained: after.retained !== null && before.retained !== null && after.retained > before.retained,
        needsCycle: after.needs_cycle,
        chamberAfter: after.chamber,
      });
    } else if (
      after.feed === 'TUBE' &&
      before.rounds !== null &&
      after.rounds !== null &&
      after.rounds > before.rounds &&
      before.chamber === after.chamber
    ) {
      kinds.push({ kind: 'load-shell' });
    } else if (
      gap === 1 &&
      sameMagazine &&
      ((before.chamber === 'LIVE' && after.chamber === 'SPENT') ||
        (before.rounds !== null &&
          after.rounds !== null &&
          after.rounds < before.rounds &&
          after.mechanism === 'SELF_LOADING'))
    ) {
      kinds.push({ kind: 'fire' });
    }
    if (
      (before.needs_cycle && !after.needs_cycle) ||
      (after.mechanism !== 'SELF_LOADING' &&
        before.chamber !== 'LIVE' &&
        after.chamber === 'LIVE' &&
        !kinds.some((item) => item.kind === 'reload' && after.mechanism === 'SELF_LOADING'))
    ) {
      kinds.push({
        kind: 'cycle',
        ejected: before.chamber === 'SPENT' ? 'SPENT' : before.chamber === 'LIVE' ? 'LIVE' : null,
      });
    }
    return kinds;
  }
  /** @param {Element | null | undefined} element @param {Keyframe[]} frames @param {number} ms */
  function rigAnimate(element, frames, ms, delay = 0, easing = RIG_EASE) {
    return element && typeof element.animate === 'function'
      ? element.animate(frames, { duration: ms, delay, easing, fill: 'forwards' })
      : null;
  }
  /** @param {Element} svg @param {string} rig @param {number} delay @param {boolean} spent */
  function rigEject(svg, rig, delay, spent) {
    const fx = svg.querySelector('[data-rig-part="fx"]');
    if (!fx || !RIG_PORT[rig]) return null;
    const [x, y] = RIG_PORT[rig];
    const group = /** @type {SVGElement} */ (document.createElementNS(svg.namespaceURI, 'g'));
    group.innerHTML = `<rect x="${x}" y="${y}" width="14" height="6" rx="1.5" class="${spent ? 'rig-spent' : 'rig-brass'}"/>`;
    group.style.transformBox = 'view-box';
    group.style.transformOrigin = `${x + 7}px ${y + 3}px`;
    group.style.opacity = '0';
    fx.appendChild(group);
    return rigAnimate(
      group,
      [
        { transform: 'translate(0,0) rotate(0)', opacity: 1 },
        { transform: 'translate(16px,-20px) rotate(150deg)', opacity: 1, offset: 0.38 },
        { transform: 'translate(34px,24px) rotate(360deg)', opacity: 0 },
      ],
      560,
      delay,
      'cubic-bezier(.25,.6,.45,1)',
    );
  }
  // Labelled phases for one committed manipulation: [{label, ms, run(svg)}].
  /** @param {RigStep} step @param {string} rig @returns {RigPhase[]} */
  function rigPhasePlan(step, rig) {
    const part = (/** @type {Element} */ svg, /** @type {string} */ name) =>
      svg.querySelector(`[data-rig-part="${name}"]`);
    const chamber = (/** @type {Element} */ svg) => svg.querySelector('[data-rig-chamber]');
    const feedIn = (/** @type {Element} */ svg) => rigAnimate(chamber(svg), [{ opacity: 0 }, { opacity: 1 }], 160, 140);
    if (step.kind === 'fire')
      return [
        {
          label: 'Fire',
          ms: 360,
          run: (svg) => [
            rigAnimate(
              part(svg, 'flash'),
              [
                { opacity: 1, transform: 'scale(1)' },
                { opacity: 0, transform: 'scale(1.25)' },
              ],
              90,
              0,
              'cubic-bezier(.2,.8,.3,1)',
            ),
            rigAnimate(
              part(svg, 'smoke'),
              [
                { opacity: 0, transform: 'translate(0,0) scale(.6)' },
                { opacity: 0.4, transform: 'translate(3px,-1px) scale(1)', offset: 0.18 },
                { opacity: 0, transform: 'translate(14px,-7px) scale(1.9)' },
              ],
              340,
              40,
              'cubic-bezier(.2,.6,.4,1)',
            ),
            rigAnimate(
              part(svg, 'body'),
              [
                { transform: 'translate(0,0) rotate(0)' },
                { transform: 'translate(-5px,.5px) rotate(-1.5deg)', offset: 0.14 },
                { transform: 'translate(.7px,0) rotate(.25deg)', offset: 0.55 },
                { transform: 'translate(0,0) rotate(0)' },
              ],
              360,
              0,
              'cubic-bezier(.25,.7,.3,1)',
            ),
            rig === 'rifle' ? rigEject(svg, rig, 40, true) : null,
          ],
        },
      ];
    if (step.kind === 'cycle' && rig === 'pump')
      return [
        {
          label: 'Pump back · eject shell',
          ms: 340,
          run: (svg) => [
            rigAnimate(part(svg, 'pump'), [{ transform: 'translateX(0)' }, { transform: 'translateX(-34px)' }], 320),
            rigAnimate(chamber(svg), [{ opacity: 1 }, { opacity: 0 }], 80),
            step.ejected ? rigEject(svg, rig, 90, step.ejected !== 'LIVE') : null,
          ],
        },
        {
          label: 'Pump forward · chamber shell',
          ms: 320,
          run: (svg) => [
            rigAnimate(part(svg, 'pump'), [{ transform: 'translateX(-34px)' }, { transform: 'translateX(0)' }], 300),
            feedIn(svg),
          ],
        },
      ];
    if (step.kind === 'cycle')
      return [
        {
          label: 'Lift bolt',
          ms: 260,
          run: (svg) => [
            rigAnimate(
              part(svg, 'bolt-handle') || part(svg, 'charging'),
              [{ transform: 'rotate(0)' }, { transform: 'rotate(-70deg)' }],
              240,
              0,
              'cubic-bezier(.45,0,.2,1)',
            ),
          ],
        },
        {
          label: 'Draw back · eject case',
          ms: 380,
          run: (svg) => [
            rigAnimate(
              part(svg, 'bolt-handle') || part(svg, 'charging'),
              [{ transform: 'rotate(-70deg)' }, { transform: 'translateX(-30px) rotate(-70deg)' }],
              360,
            ),
            rigAnimate(chamber(svg), [{ opacity: 1 }, { opacity: 0 }], 80),
            step.ejected ? rigEject(svg, rig, 120, step.ejected !== 'LIVE') : null,
          ],
        },
        {
          label: 'Push forward · feed round',
          ms: 340,
          run: (svg) => [
            rigAnimate(
              part(svg, 'bolt-handle') || part(svg, 'charging'),
              [{ transform: 'translateX(-30px) rotate(-70deg)' }, { transform: 'rotate(-70deg)' }],
              300,
              0,
              'cubic-bezier(.5,0,.25,1)',
            ),
            feedIn(svg),
          ],
        },
        {
          label: 'Lock down',
          ms: 220,
          run: (svg) => [
            rigAnimate(
              part(svg, 'bolt-handle') || part(svg, 'charging'),
              [{ transform: 'rotate(-70deg)' }, { transform: 'rotate(0)' }],
              200,
              0,
              'cubic-bezier(.45,0,.2,1)',
            ),
            rigAnimate(
              part(svg, 'body'),
              [
                { transform: 'translate(0,0)' },
                { transform: 'translate(0,.8px)', offset: 0.9 },
                { transform: 'translate(0,0)' },
              ],
              220,
            ),
          ],
        },
      ];
    if (step.kind === 'load-shell')
      return [
        {
          label: 'Press shell into tube',
          ms: 420,
          run: (svg) => [rigAnimate(svg.querySelector('[data-rig-feed]'), [{ opacity: 0.4 }, { opacity: 1 }], 400)],
        },
      ];
    if (step.kind === 'reload') {
      /** @type {RigPhase[]} */
      const plan = [
        {
          label: 'Magazine release',
          ms: 300,
          run: (svg) => [
            rigAnimate(
              svg.querySelector('[data-rig-feed]'),
              [{ transform: 'translate(0,0)' }, { transform: 'translate(0,7px)' }],
              280,
            ),
          ],
        },
        {
          label: step.retained ? 'Retain in dump pouch' : 'Magazine out',
          ms: 520,
          run: (svg) => [
            rigAnimate(
              svg.querySelector('[data-rig-feed]'),
              [
                { transform: 'translate(0,7px)', opacity: 1 },
                {
                  transform: step.retained ? 'translate(-150px,70px) scale(.6)' : 'translate(10px,90px) rotate(28deg)',
                  opacity: 0,
                },
              ],
              500,
              0,
              'cubic-bezier(.5,0,.8,.4)',
            ),
          ],
        },
        {
          label: 'Draw fresh magazine',
          ms: 420,
          run: (svg) => {
            const feed = svg.querySelector('[data-rig-feed]');
            feed?.getAnimations?.().forEach((animation) => animation.cancel());
            return [
              rigAnimate(
                feed,
                [
                  { transform: 'translate(130px,80px) rotate(-14deg)', opacity: 0 },
                  { transform: 'translate(0,26px) rotate(0)', opacity: 1 },
                ],
                400,
              ),
            ];
          },
        },
        {
          label: 'Insert & seat',
          ms: 300,
          run: (svg) => [
            rigAnimate(
              svg.querySelector('[data-rig-feed]'),
              [
                { transform: 'translate(0,26px)' },
                { transform: 'translate(0,-2px)', offset: 0.8 },
                { transform: 'translate(0,0)' },
              ],
              280,
            ),
            rigAnimate(
              part(svg, 'body'),
              [
                { transform: 'translate(0,0)' },
                { transform: 'translate(0,-2px)', offset: 0.85 },
                { transform: 'translate(0,0)' },
              ],
              300,
            ),
          ],
        },
      ];
      if (step.needsCycle)
        plan.push({
          label: step.chamberAfter === 'SPENT' ? 'Spent case remains · cycle next' : 'Chamber empty · cycle next',
          ms: 420,
          run: () => [],
        });
      return plan;
    }
    return [];
  }
  // A run belongs to one campaign/session/Ruleset context, one panel and one actor's weapon. It writes only into
  // that panel's own caption while the context is still selected, survives same-revision redraws by re-attaching its
  // drawing, and is cancelled (drawing and caption back to the committed rest state) on Off/Static/Skip, reduced
  // motion, a context change, the actor or panel going away, or a different weapon. Leaving a context forgets what it
  // saw, so reopening never replays commits made while away.
  /** @type {Map<string, RigRun>} */
  const rigRuns = new Map();
  function rigContextKey() {
    return JSON.stringify([
      state.panelProjection?.campaign_id || null,
      state.activeSessionId || null,
      state.panelProjection?.ruleset_id || null,
    ]);
  }
  function rigMotionAllowed() {
    return (
      gamePanels().effects?.preferences?.().visual === 'motion' &&
      !window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches
    );
  }
  /** @param {{ surfaceId: string, actorId: string }} run */
  function rigCaption(run) {
    return document.querySelector(
      `[data-panel-id="${CSS.escape(run.surfaceId)}"] [data-rig-phase="${CSS.escape(run.actorId)}"]`,
    );
  }
  /** @param {(run: RigRun) => boolean} [filter] */
  function cancelRigRuns(filter = () => true) {
    for (const [key, run] of rigRuns)
      if (filter(run)) {
        run.finish();
        rigRuns.delete(key);
      }
  }
  /** @type {MediaQueryList | null} */
  let rigMotionWatch = null;
  /** @param {any} projection @param {any} container */
  function playCommittedRigMotion(projection, container) {
    if (!rigMotionWatch && window.matchMedia) {
      rigMotionWatch = window.matchMedia('(prefers-reduced-motion: reduce)');
      rigMotionWatch.addEventListener?.('change', (event) => {
        if (event.matches) cancelRigRuns();
      });
    }
    const context = rigContextKey();
    if (state.rigContext !== context) {
      cancelRigRuns();
      state.rigMemory = new Map();
      state.rigContext = context;
    }
    const memory = (state.rigMemory ||= new Map());
    const motion = rigMotionAllowed();
    if (!motion) cancelRigRuns();
    const seen = new Set();
    container.querySelectorAll('[data-rig-stage]').forEach((/** @type {any} */ stage) => {
      const actorId = stage.dataset.rigStage;
      const surfaceId = stage.closest('[data-panel-id]')?.dataset.panelId || '';
      const key = JSON.stringify([surfaceId, actorId]);
      seen.add(key);
      const weapon = rigWeaponSnapshot(projectedActorEntity(actorId).weapon);
      const run = rigRuns.get(key);
      if (run && !run.done) {
        if (run.revision === projection?.revision && run.weaponId === weapon?.id) {
          const fresh = stage.querySelector('svg.weapon-rig');
          if (fresh && run.svg !== fresh) fresh.replaceWith(run.svg);
          const caption = rigCaption(run);
          if (caption && run.label) caption.innerHTML = `<span class="pulse"></span>${escapeHtml(run.label)}`;
          return;
        }
        run.finish();
        rigRuns.delete(key);
      }
      const previous = memory.get(key);
      memory.set(key, { revision: projection?.revision, weapon });
      if (!motion || !previous || !Number.isFinite(projection?.revision) || !(projection.revision > previous.revision))
        return;
      const svg = stage.querySelector('svg.weapon-rig');
      const steps = rigManipulations(previous.weapon, weapon, { gap: projection.revision - previous.revision });
      if (!svg || !steps.length) return;
      const phases = steps.flatMap((step) => rigPhasePlan(step, svg.dataset.rig));
      const timers = /** @type {ReturnType<typeof setTimeout>[]} */ ([]),
        animations = /** @type {Animation[]} */ ([]);
      const live = /** @type {RigRun} */ ({
        svg,
        actorId,
        surfaceId,
        context,
        weaponId: weapon?.id,
        revision: projection.revision,
        done: false,
        label: '',
        rest: stage.parentElement?.querySelector('[data-rig-phase]')?.innerHTML || 'Ready',
      });
      const current = () => !live.done && rigContextKey() === live.context;
      live.finish = () => {
        if (live.done) return;
        const owned = rigContextKey() === live.context;
        live.done = true;
        timers.forEach(clearTimeout);
        animations.forEach((animation) => {
          try {
            animation.cancel();
          } catch {
            /* detached */
          }
        });
        svg.querySelector('[data-rig-part="fx"]')?.replaceChildren();
        // Restore the rest caption only where this run's own phase is still shown; a newer render keeps its caption.
        const caption = owned ? rigCaption(live) : null;
        if (caption && live.label && caption.textContent === live.label) caption.innerHTML = live.rest;
      };
      rigRuns.set(key, live);
      let at = 0;
      phases.forEach((phase) => {
        timers.push(
          setTimeout(() => {
            // A drawing out of the document (panel hidden or behind another tab) has stopped.
            if (!current() || !rigMotionAllowed() || !live.svg.isConnected) {
              live.finish();
              rigRuns.delete(key);
              memory.delete(key);
              return;
            }
            live.label = phase.label;
            const caption = rigCaption(live);
            if (caption) caption.innerHTML = `<span class="pulse"></span>${escapeHtml(phase.label)}`;
            (phase.run(live.svg) || [])
              .filter(Boolean)
              .forEach((animation) => animations.push(/** @type {Animation} */ (animation)));
          }, at),
        );
        at += phase.ms;
      });
      timers.push(
        setTimeout(() => {
          live.finish();
          if (rigRuns.get(key) === live) rigRuns.delete(key);
        }, at + 120),
      );
    });
    // A rig whose stage isn't drawn anywhere in this document (actor switch, panel hidden or behind another
    // tab) stops, and what was observed for it is forgotten: when it returns, its first sight is the current committed
    // state, never a replay of commits made while it was absent. A drawing still live elsewhere keeps its owner.
    const shown = (/** @type {string} */ key) => {
      const [surfaceId, actorId] = JSON.parse(key);
      return Boolean(
        document.querySelector(`[data-panel-id="${CSS.escape(surfaceId)}"] [data-rig-stage="${CSS.escape(actorId)}"]`),
      );
    };
    cancelRigRuns((run) => {
      const key = JSON.stringify([run.surfaceId, run.actorId]);
      return !seen.has(key) && !run.svg.isConnected;
    });
    for (const key of Array.from(memory.keys())) if (!seen.has(key) && !shown(key)) memory.delete(key);
  }
  // Which declared steps a single Reload should queue for this weapon, in order. The owner still prices and
  // checks every step when the queue is composed and run; this only chooses among actions the surface declares.
  /** @param {RigWeapon | null | undefined} weapon @param {any[] | null | undefined} actions */
  function weaponReloadPlan(weapon, actions) {
    const declared = (/** @type {string} */ intent) =>
      (actions || []).find((action) => action.intent === intent && actionBindsActor(action));
    const reload = declared('reload_weapon');
    const cycle = declared('cycle_weapon');
    if (!weapon || typeof weapon !== 'object' || (!reload && !cycle)) return { steps: [], summary: '' };
    const rounds = Number.isInteger(weapon.magazine?.rounds) ? weapon.magazine.rounds : null;
    const spares = Array.isArray(weapon.spare_magazines)
      ? weapon.spare_magazines.map((/** @type {any} */ item) => item?.rounds).filter(Number.isInteger)
      : [];
    const steps = [];
    // A magazine change only helps when a carried spare holds more rounds than the inserted magazine.
    if (reload && weapon.feed === 'DETACHABLE_MAGAZINE' && rounds !== null && spares.some((count) => count > rounds))
      steps.push(reload);
    const chamberNeedsCycle =
      weapon.needs_cycle === true || (steps.length && weapon.mechanism !== 'SELF_LOADING' && weapon.chamber !== 'LIVE');
    if (cycle && chamberNeedsCycle && Number(weapon.cycle_ap) > 0) steps.push(cycle);
    const summary = steps.length
      ? steps.map((action) => action.label || action.id).join(' → ')
      : weapon.feed === 'TUBE' && !weapon.needs_cycle
        ? 'Tube top-up has no declared action'
        : 'Loaded · nothing to queue';
    return { steps, summary };
  }
  /** @param {JsonRecord | null | undefined} entity */
  function weaponCardMarkup(entity) {
    const weapon = entity?.weapon;
    if (!weapon || typeof weapon !== 'object') return '';
    const rounds = weapon.magazine?.rounds;
    const capacity = weapon.feed === 'TUBE' ? weapon.tube_capacity : weapon.magazine?.capacity;
    const feed = weapon.feed === 'TUBE' ? 'Tube' : weapon.feed === 'BELT' ? 'Belt' : 'Magazine';
    const slots = Number.isInteger(capacity) && capacity >= rounds && capacity <= 120 ? capacity : rounds;
    const strip =
      Number.isInteger(rounds) && rounds >= 0 && slots <= 120
        ? `<span class="round-strip" aria-hidden="true">` +
          Array.from({ length: slots }, (_, index) => `<i${index < rounds ? '' : ' class="spent"'}></i>`).join('') +
          '</span>'
        : '';
    const spares = Array.isArray(weapon.spare_magazines)
      ? weapon.spare_magazines.filter((/** @type {{ rounds?: number } | null} */ magazine) =>
          Number.isFinite(magazine?.rounds),
        )
      : [];
    const tags = /** @type {string[][]} */ (
      [
        typeof weapon.chamber === 'string'
          ? [`Chamber ${panelIdentifierLabel(weapon.chamber.toLowerCase())}`, weapon.chamber === 'LIVE' ? 'good' : '']
          : null,
        weapon.needs_cycle === true ? ['Cycle required', 'intent'] : null,
        typeof weapon.location === 'string' ? [displayIdentifier(weapon.location), ''] : null,
      ].filter(Boolean)
    );
    const facts = [
      ['Damage', weapon.damage],
      ['Penetration', weapon.material_pen],
      ['Recoil', weapon.current_recoil],
      // The carried base; the owner's reload preview prices the actual action (classes may change it).
      ['Base reload', Number.isFinite(weapon.reload_ap) ? `${weapon.reload_ap} AP` : null],
      [
        'Range',
        Array.isArray(weapon.range_breakpoints_m) && weapon.range_breakpoints_m.length
          ? `${weapon.range_breakpoints_m.join(' / ')} m`
          : null,
      ],
    ].filter(([, value]) => value != null && value !== '');
    return (
      `<div class="weapon-card"><div class="weapon-card-top"><strong>${escapeHtml(weapon.label ? panelIdentifierLabel(weapon.label) : gameName('items', weapon.id || 'Weapon'))}</strong>` +
      tags
        .map(
          ([text, tone]) => `<span class="panel-tag"${tone ? ` data-tone="${tone}"` : ''}>${escapeHtml(text)}</span>`,
        )
        .join('') +
      '</div>' +
      weaponRigMarkup(weapon) +
      (Array.isArray(weapon.fire_modes) && weapon.fire_modes.length
        ? `<div class="weapon-modes">${weapon.fire_modes
            .map(
              (/** @type {unknown} */ mode) =>
                `<span class="panel-tag">${escapeHtml(displayIdentifier(String(mode)))}</span>`,
            )
            .join('')}</div>`
        : '') +
      (Number.isFinite(rounds)
        ? `<div class="weapon-ammo">${strip}<span class="weapon-ammo-count">${feed} <b>${rounds}</b>` +
          `${Number.isFinite(capacity) ? `<small> / ${capacity}</small>` : ''}</span></div>`
        : '') +
      (spares.length || Number.isFinite(weapon.spare_shells)
        ? `<div class="weapon-spares"><span>Spares</span>` +
          spares
            .map(
              (/** @type {{ rounds: number }} */ magazine) =>
                `<span class="spare-chip">${escapeHtml(magazine.rounds)}</span>`,
            )
            .join('') +
          (Number.isFinite(weapon.spare_shells)
            ? `<span class="spare-chip">Spare shells ${weapon.spare_shells}</span>`
            : '') +
          '</div>'
        : '') +
      (facts.length
        ? `<dl class="weapon-facts">${facts
            .map(([label, value]) => `<div><dt>${label}</dt><dd>${escapeHtml(value)}</dd></div>`)
            .join('')}</dl>`
        : '') +
      '</div>'
    );
  }

  // ---- Public API ----
  window.SylviaRigMotion = {
    cancelRigRuns,
    playCommittedRigMotion,
    weaponCardMarkup,
    weaponReloadPlan,
  };
})();
