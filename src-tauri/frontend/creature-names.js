// @ts-check
/* Sylvia GM — the one name a creature goes by on every panel, the map and the queue (window.SylviaCreatureNames). */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  // ---- End of imports ----
  // A creature the panels list, a party member or one in the turn order, goes by its saved record's name,
  // which is the one the list and the story use. Any other body goes by its scene label: its record can hold a
  // name the player hasn't learned. The label also stays where two listed bodies share a recorded name and
  // only the label tells them apart.
  /**
   * @typedef {{ recorded: Map<string, string>, bodies: Map<string, string>, creatures: Map<string, string>,
   *   shared: Set<string>, listed: Set<string> }} NameIndex
   */
  /** @type {WeakMap<object, NameIndex>} */
  const indexes = new WeakMap();
  // The names of a campaign's map bodies, kept once the map is gone: a queue outlives its fight.
  /** @type {{ campaign: unknown, names: Map<string, string> }} */
  let remembered = { campaign: null, names: new Map() };

  /** @param {unknown} value @returns {string} */
  const text = (value) => (typeof value === 'string' ? value.trim() : '');

  // What the scene calls a body, unless that is only an internal id.
  /** @param {JsonRecord | null | undefined} body */
  function sceneLabel(body) {
    const label = text(body?.display?.label);
    return label === body?.id || /^participant-[0-9a-f]+$/i.test(label) ? '' : label;
  }
  // The creature a map body stands for.
  /** @param {JsonRecord | null | undefined} body */
  const creatureOf = (body) => body?.actor_ref || body?.participant_ref || body?.metadata?.participant_ref;
  // The ids a body's record can be kept under: its own, else the creature it stands for.
  /** @param {JsonRecord | null | undefined} body @returns {string[]} */
  function recordIds(body) {
    return [body?.id, creatureOf(body), text(body?.display?.label)].filter((id) => typeof id === 'string' && id);
  }

  /** @returns {NameIndex} */
  function nameIndex() {
    const projection = state.panelProjection;
    const known = projection && indexes.get(projection);
    if (known) return known;
    /** @type {NameIndex} */
    const index = {
      recorded: new Map(),
      bodies: new Map(),
      creatures: new Map(),
      shared: new Set(),
      listed: new Set(),
    };
    if (!projection) return index;
    const surfaces = projection.surfaces || [];
    /** @param {string} id @param {unknown} name */
    const record = (id, name) => {
      if (text(name) && !index.recorded.has(id)) index.recorded.set(id, text(name));
    };
    for (const surface of surfaces)
      if (Array.isArray(surface.data?.participants))
        for (const member of surface.data.participants) {
          record(member.id, member.data?.name);
          index.listed.add(member.id);
        }
    for (const surface of surfaces) {
      const combat = surface.renderer === 'encounter' ? surface.data?.combat : null;
      if (combat?.encounter_active !== true) continue;
      const order = (Array.isArray(combat.order) ? combat.order : []).map((/** @type {any} */ entry) =>
        typeof entry === 'string' ? entry : entry?.entity_id || entry?.id,
      );
      for (const id of [...order, combat.order_first, combat.order_second, combat.current_actor])
        if (id) index.listed.add(id);
    }
    for (const surface of surfaces) {
      const records = surface.data?.entities;
      if (!records || Array.isArray(records) || typeof records !== 'object') continue;
      for (const [id, entity] of Object.entries(records)) record(id, entity?.name);
    }
    /** @type {JsonRecord[][]} */
    const scenes = [];
    for (const surface of surfaces) if (Array.isArray(surface.data?.entities)) scenes.push(surface.data.entities);
    for (const bodies of scenes) {
      const seen = new Set();
      for (const body of bodies) {
        const name = recordedName(index, body);
        if (seen.has(name)) index.shared.add(name);
        seen.add(name);
      }
    }
    /** @type {Set<string>} */
    const standing = new Set();
    for (const body of scenes.flat()) {
      const name = nameIn(index, body);
      if (!name) continue;
      index.bodies.set(body.id, name);
      const creature = creatureOf(body);
      if (!creature) continue;
      const own = index.recorded.get(creature);
      // A creature goes by its body's name, unless it has several bodies or the body has a record of its own.
      if (standing.has(creature)) index.creatures.delete(creature);
      else if (!own || own === recordedName(index, body)) index.creatures.set(creature, name);
      standing.add(creature);
    }
    if (remembered.campaign !== projection.campaign_id)
      remembered = { campaign: projection.campaign_id, names: new Map() };
    // Only what the records won't answer later.
    for (const [id, name] of [...index.creatures, ...index.bodies])
      if (index.recorded.get(id) === name) remembered.names.delete(id);
      else remembered.names.set(id, name);
    indexes.set(projection, index);
    return index;
  }
  // The id of the record that names a body, or ''.
  /** @param {NameIndex} index @param {JsonRecord | null | undefined} body */
  function recordId(index, body) {
    return recordIds(body).find((id) => index.recorded.has(id)) || '';
  }
  /** @param {NameIndex} index @param {JsonRecord | null | undefined} body */
  function recordedName(index, body) {
    return index.recorded.get(recordId(index, body)) || '';
  }
  /** @param {NameIndex} index @param {JsonRecord | null | undefined} body */
  function nameIn(index, body) {
    const name = recordedName(index, body);
    const label = sceneLabel(body);
    return label && (!index.listed.has(recordId(index, body)) || index.shared.has(name)) ? label : name || label;
  }

  // The name of a body on the map, or '' for a missing one. A body nobody has named reads as its id.
  /** @param {JsonRecord | null | undefined} body @returns {string} */
  function bodyName(body) {
    return nameIn(nameIndex(), body) || text(body?.display?.label) || body?.id || '';
  }
  // The name of the creature or map body with this id, on the map or not, or '' when nothing names it.
  /** @param {string} id @returns {string} */
  function creatureName(id) {
    const index = nameIndex();
    return index.bodies.get(id) || index.creatures.get(id) || remembered.names.get(id) || index.recorded.get(id) || '';
  }

  // ---- Public API ----
  window.SylviaCreatureNames = { bodyName, creatureName };
})();
