export const SIZES = Object.freeze([
  Object.freeze([1280, 800]),
  Object.freeze([1440, 900]),
  Object.freeze([1920, 1080]),
]);

export const THEMES = Object.freeze(['light', 'dark']);

/** `bar` is the name of what leads from one page to another. */
function defineManifest({ id, description, bar = 'Espaces', fontSelectors, spaces, tasks }) {
  const frozenSpaces = Object.freeze(spaces.map((space) => Object.freeze({ ...space })));
  const frozenTasks = Object.freeze([...tasks]);
  const navigation = Object.freeze(frozenSpaces.map((space) => space.label));
  const roles = Object.freeze([...frozenSpaces.map((space) => space.key), ...frozenTasks]);
  if (new Set(roles).size !== roles.length) throw new Error('Duplicate role in manifest ' + id);
  return Object.freeze({
    id,
    description,
    bar,
    navigation,
    fontSelectors: Object.freeze([...fontSelectors]),
    spaces: frozenSpaces,
    tasks: frozenTasks,
    roles,
    roleSet: new Set(roles),
  });
}

const chiefSpaces = [
  { key: 'chief', label: 'Fleet', main: 'Fleet · Fleet', expectReturn: true, expectComposer: true },
  { key: 'personal', label: 'Mes PR', main: 'Fleet · Mes PR' },
  { key: 'reviews', label: 'Reviews', main: 'Fleet · Reviews' },
];
const daySpaces = [
  { key: 'day', label: 'Aujourd’hui', main: 'Conversation avec Fleet', expectComposer: true, scroller: '[data-part=day]' },
  ...chiefSpaces,
];
const retiredSpaces = [
  { key: 'day', label: 'Aujourd’hui', main: 'Conversation avec Fleet', expectComposer: true, scroller: '[data-part=day]' },
  { key: 'personal', label: 'Mes PR', main: 'Fleet · Mes PR' },
  { key: 'reviews', label: 'Reviews', main: 'Fleet · Reviews' },
];
const retiredFactorySpaces = [
  retiredSpaces[0],
  { key: 'factory', label: 'Usine', main: 'Conversation avec Fleet', expectComposer: true, scroller: '[data-part=factory]' },
  retiredSpaces[1],
  retiredSpaces[2],
];
const noPersonalSpaces = [
  retiredSpaces[0],
  retiredSpaces[2],
];
const noPersonalFactorySpaces = [
  retiredSpaces[0],
  retiredFactorySpaces[1],
  retiredSpaces[2],
];
const dayPullsSpaces = [
  retiredSpaces[0],
];
const dayPullsFactorySpaces = [
  retiredSpaces[0],
  retiredFactorySpaces[1],
];
const chiefTasks = [
  'help',
  'search',
  'compare',
  'zoom',
  'conversation',
  'personal-pr',
  'personal-comments',
  'personal-ci',
  'personal-files',
  'personal-demo',
];

export const MANIFESTS = Object.freeze({
  'five-space': defineManifest({
    id: 'five-space',
    description: 'Historical five-space Fleet desktop',
    fontSelectors: ['[data-part=priority] h1', '[data-part=priority] p'],
    spaces: [
      { key: 'feed', label: 'Fil', main: 'Fleet · Fil', expectReturn: true, freezeScroll: true },
      { key: 'conversation-space', label: 'Avec Fleet', main: 'Fleet · Avec Fleet', expectComposer: true },
      { key: 'fleet', label: 'Flotte', main: 'Fleet · Flotte' },
      { key: 'personal', label: 'Mes PR', main: 'Fleet · Mes PR' },
      { key: 'reviews', label: 'Reviews', main: 'Fleet · Reviews' },
    ],
    tasks: [
      'help',
      'search',
      'compare',
      'zoom',
      'focus',
      'dependency',
      'work',
      'advice',
      'agent',
      'personal-pr',
      'personal-comments',
      'personal-ci',
      'personal-files',
      'personal-demo',
    ],
  }),
  'three-space': defineManifest({
    id: 'three-space',
    description: 'Three-space Chief-of-Staff Fleet desktop',
    fontSelectors: ['[data-part=priority] h2', '[data-part=priority] p'],
    spaces: chiefSpaces,
    tasks: chiefTasks,
  }),
  'four-space': defineManifest({
    id: 'four-space',
    description: 'Four-space Fleet desktop that opens on the day',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: daySpaces,
    tasks: chiefTasks,
  }),
  'in-hand': defineManifest({
    id: 'in-hand',
    description: 'Fleet desktop with the works in hand along its top',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: daySpaces,
    tasks: [...chiefTasks, 'works'],
  }),
  'chief-beside': defineManifest({
    id: 'chief-beside',
    description: 'Fleet desktop with the Chief beside non-work pages and no Fleet space',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: retiredSpaces,
    tasks: [...chiefTasks, 'works'],
  }),
  'chief-beside-factory': defineManifest({
    id: 'chief-beside-factory',
    description: 'Fleet desktop with Usine, the Chief beside non-work pages, and no Fleet space',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: retiredFactorySpaces,
    tasks: [...chiefTasks, 'works'],
  }),
  'no-personal': defineManifest({
    id: 'no-personal',
    description: 'Fleet desktop without Mes PR: lone PRs open from Aujourd’hui on their sheet',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: noPersonalSpaces,
    tasks: [...chiefTasks, 'works'],
  }),
  'no-personal-factory': defineManifest({
    id: 'no-personal-factory',
    description: 'Fleet desktop with Usine and without Mes PR: lone PRs open from Aujourd’hui on their sheet',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: noPersonalFactorySpaces,
    tasks: [...chiefTasks, 'works'],
  }),
  'day-pulls': defineManifest({
    id: 'day-pulls',
    description: 'Fleet desktop without Mes PR or Reviews: all PRs and reviews open from Aujourd’hui on their sheet',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: dayPullsSpaces,
    tasks: [...chiefTasks, 'works'],
  }),
  'day-pulls-factory': defineManifest({
    id: 'day-pulls-factory',
    description: 'Fleet desktop with Usine and without Mes PR or Reviews: all PRs and reviews open from Aujourd’hui on their sheet',
    bar: 'Travaux ouverts',
    fontSelectors: ['[data-part=lead] h2', '[data-part=lead] p'],
    spaces: dayPullsFactorySpaces,
    tasks: [...chiefTasks, 'works'],
  }),
});

export const RETIRED_SCENES = Object.freeze({
  'conversation-space': Object.freeze({
    replacedBy: Object.freeze(['conversation', 'chief']),
    reason: 'The former standalone conversation space included its own navigation and scroll state.',
  }),
  feed: Object.freeze({
    replacedBy: Object.freeze(['chief', 'compare', 'conversation']),
    reason: 'Fil is retired in the three-space desktop; Fleet unifies decisions, return summary and conversation.',
  }),
  fleet: Object.freeze({
    replacedBy: Object.freeze(['chief']),
    reason: 'Flotte is retired in the three-space desktop; Fleet Chief of Staff owns status and on-demand inspection.',
  }),
  focus: Object.freeze({
    replacedBy: Object.freeze(['chief']),
    reason: 'The collapsible project sidebar is retired: Fleet asks one request at a time and lists the others on demand.',
  }),
  dependency: Object.freeze({
    replacedBy: Object.freeze(['chief']),
    reason: 'Flotte member dependency rows are retired along with the Flotte space.',
  }),
  work: Object.freeze({
    replacedBy: Object.freeze(['chief']),
    reason: 'The persistent mission rail is retired in the three-space desktop.',
  }),
  advice: Object.freeze({
    replacedBy: Object.freeze(['chief', 'conversation']),
    reason: 'Mission advice panels are unified under Fleet decisions and Chief conversation.',
  }),
  agent: Object.freeze({
    replacedBy: Object.freeze(['conversation']),
    reason: 'Direct agent dialogue is retired in favor of the single Chief of Staff conversation.',
  }),
});

export const ADDED_SCENES = Object.freeze({
  conversation: Object.freeze({
    replaces: Object.freeze(['conversation-space', 'feed', 'advice', 'agent']),
    reason: 'Conversation is a task inside Fleet with no pending decision.',
  }),
  chief: Object.freeze({
    replaces: Object.freeze(['feed', 'conversation-space', 'fleet', 'focus', 'dependency', 'work', 'advice']),
    reason: 'Unified Fleet Chief of Staff home combining decisions, return summary and conversation.',
  }),
});

export const DAY_SCENES = Object.freeze({
  day: Object.freeze({
    replaces: Object.freeze([]),
    reason: 'The window opens on what waits for its owner, sorted by what they do of it. The three spaces stay.',
  }),
});

export const WORKS_SCENES = Object.freeze({
  works: Object.freeze({
    replaces: Object.freeze([]),
    reason: 'A work that its owner opens keeps its place along the top. The four spaces stay, in one menu.',
  }),
});

export const RETIRED_CHIEF_SCENES = Object.freeze({
  chief: Object.freeze({
    replacedBy: Object.freeze(['day', 'conversation']),
    reason: 'The Fleet space is retired; decisions stand on the day and the Chief conversation stays beside non-work pages.',
  }),
});

export const RETIRED_PERSONAL_SCENES = Object.freeze({
  personal: Object.freeze({
    replacedBy: Object.freeze(['day', 'personal-pr']),
    reason: 'The Mes PR space is retired; lone pull requests appear on Aujourd’hui and open on their sheet.',
  }),
});

export const RETIRED_REVIEWS_SCENES = Object.freeze({
  reviews: Object.freeze({
    replacedBy: Object.freeze(['day']),
    reason: 'The Reviews space is retired; reviews appear on Aujourd’hui or under folded tracked reviews and open on their sheet.',
  }),
});

export const RETIRED_FACTORY_SCENES = Object.freeze({
  factory: Object.freeze({
    replacedBy: Object.freeze(['day']),
    reason: 'The Usine space is retired; open orders, projects, new works, and outages live on Aujourd’hui and their own sheets.',
  }),
});

export const FACTORY_SCENES = Object.freeze({
  factory: Object.freeze({
    replaces: Object.freeze([]),
    reason: 'Usine lists open orders beside the Chief conversation.',
  }),
});

const TRANSITIONS = Object.freeze({
  'five-space -> three-space': Object.freeze({ retired: RETIRED_SCENES, added: ADDED_SCENES }),
  'three-space -> four-space': Object.freeze({ retired: Object.freeze({}), added: DAY_SCENES }),
  'four-space -> in-hand': Object.freeze({ retired: Object.freeze({}), added: WORKS_SCENES }),
  'in-hand -> chief-beside': Object.freeze({ retired: RETIRED_CHIEF_SCENES, added: Object.freeze({}) }),
  'in-hand -> chief-beside-factory': Object.freeze({ retired: RETIRED_CHIEF_SCENES, added: FACTORY_SCENES }),
  'chief-beside -> chief-beside-factory': Object.freeze({ retired: Object.freeze({}), added: FACTORY_SCENES }),
  'chief-beside -> no-personal': Object.freeze({ retired: RETIRED_PERSONAL_SCENES, added: Object.freeze({}) }),
  'chief-beside-factory -> no-personal-factory': Object.freeze({ retired: RETIRED_PERSONAL_SCENES, added: Object.freeze({}) }),
  'no-personal -> day-pulls': Object.freeze({ retired: RETIRED_REVIEWS_SCENES, added: Object.freeze({}) }),
  'no-personal-factory -> day-pulls-factory': Object.freeze({ retired: RETIRED_REVIEWS_SCENES, added: Object.freeze({}) }),
  'chief-beside -> day-pulls': Object.freeze({ retired: Object.freeze({ ...RETIRED_PERSONAL_SCENES, ...RETIRED_REVIEWS_SCENES }), added: Object.freeze({}) }),
  'chief-beside-factory -> day-pulls-factory': Object.freeze({ retired: Object.freeze({ ...RETIRED_PERSONAL_SCENES, ...RETIRED_REVIEWS_SCENES }), added: Object.freeze({}) }),
  'in-hand -> no-personal': Object.freeze({ retired: Object.freeze({ ...RETIRED_CHIEF_SCENES, ...RETIRED_PERSONAL_SCENES }), added: Object.freeze({}) }),
  'in-hand -> no-personal-factory': Object.freeze({ retired: Object.freeze({ ...RETIRED_CHIEF_SCENES, ...RETIRED_PERSONAL_SCENES }), added: FACTORY_SCENES }),
  'in-hand -> day-pulls': Object.freeze({ retired: Object.freeze({ ...RETIRED_CHIEF_SCENES, ...RETIRED_PERSONAL_SCENES, ...RETIRED_REVIEWS_SCENES }), added: Object.freeze({}) }),
  'in-hand -> day-pulls-factory': Object.freeze({ retired: Object.freeze({ ...RETIRED_CHIEF_SCENES, ...RETIRED_PERSONAL_SCENES, ...RETIRED_REVIEWS_SCENES }), added: FACTORY_SCENES }),
  'day-pulls-factory -> day-pulls': Object.freeze({ retired: RETIRED_FACTORY_SCENES, added: Object.freeze({}) }),
  'no-personal-factory -> day-pulls': Object.freeze({ retired: Object.freeze({ ...RETIRED_REVIEWS_SCENES, ...RETIRED_FACTORY_SCENES }), added: Object.freeze({}) }),
  'chief-beside-factory -> day-pulls': Object.freeze({ retired: Object.freeze({ ...RETIRED_PERSONAL_SCENES, ...RETIRED_REVIEWS_SCENES, ...RETIRED_FACTORY_SCENES }), added: Object.freeze({}) }),
});

// Self-check the static transition maps at module load so drift fails immediately.
for (const [role, entry] of Object.entries(RETIRED_SCENES)) {
  if (!MANIFESTS['five-space'].roleSet.has(role)) throw new Error('Unknown retired role: ' + role);
  if (MANIFESTS['three-space'].roleSet.has(role)) throw new Error('Retired role still in three-space: ' + role);
  if (!entry.replacedBy.length || !entry.replacedBy.every((target) => MANIFESTS['three-space'].roleSet.has(target)))
    throw new Error('Invalid replacement for retired role: ' + role);
}
for (const [role, entry] of Object.entries(ADDED_SCENES)) {
  if (!MANIFESTS['three-space'].roleSet.has(role)) throw new Error('Unknown added role: ' + role);
  if (MANIFESTS['five-space'].roleSet.has(role)) throw new Error('Added role already in five-space: ' + role);
  if (!entry.replaces.length || !entry.replaces.every((target) => Object.hasOwn(RETIRED_SCENES, target)))
    throw new Error('Invalid replaced role for added scene: ' + role);
}

export function detectManifest(navLabels, bar = 'Espaces') {
  if (!Array.isArray(navLabels) || !navLabels.length) throw new Error('Empty navigation labels');
  const normalized = navLabels.map((label) => String(label).trim());
  for (const manifest of Object.values(MANIFESTS)) {
    if (
      manifest.bar === bar &&
      manifest.navigation.length === normalized.length &&
      manifest.navigation.every((label, index) => normalized[index] === label)
    ) {
      return manifest;
    }
  }
  throw new Error('Unknown desktop navigation layout: ' + JSON.stringify(normalized));
}

export function sceneRole(sceneKey) {
  const match = /^\d+-(?:light|dark)-(.+?)(?:-(?:content-)?\d+)?$/.exec(sceneKey);
  return match ? match[1] : null;
}

export function expectedManifestScenes(manifest, sizes = SIZES, themes = THEMES, excludeRoles = new Set()) {
  const keys = new Set();
  for (const [width] of sizes) {
    for (const theme of themes) {
      for (const role of manifest.roles) {
        if (!excludeRoles.has(role)) keys.add(width + '-' + theme + '-' + role);
      }
    }
  }
  return keys;
}

export function summarizeManifest(manifest, scenes) {
  return {
    id: manifest.id,
    description: manifest.description,
    navigation: [...manifest.navigation],
    spaces: manifest.spaces.map((space) => ({ key: space.key, label: space.label })),
    tasks: [...manifest.tasks],
    scenes: [...scenes].sort(),
  };
}

function validateScenes(manifest, scenes, label) {
  const list = [...new Set(scenes)].sort();
  if (!list.length) throw new Error(label + ' has no scenes');
  for (const key of list) {
    const role = sceneRole(key);
    if (!role || !manifest.roleSet.has(role))
      throw new Error(label + ' scene ' + key + ' does not match manifest ' + manifest.id);
  }
  return list;
}

export function planComparison({
  baseManifest,
  headManifest,
  baseScenes,
  headScenes,
  sameCommit = false,
  legacyAllowDiff = () => false,
  retiredMap,
  addedMap,
}) {
  if (sameCommit) throw new Error('Cannot compare the same commit against itself');
  if (!baseManifest || !MANIFESTS[baseManifest.id]) throw new Error('Unknown base manifest');
  if (!headManifest || !MANIFESTS[headManifest.id]) throw new Error('Unknown head manifest');
  const baseList = validateScenes(baseManifest, baseScenes, 'base');
  const headList = validateScenes(headManifest, headScenes, 'head');

  if (baseManifest.id === headManifest.id) {
    const comparable = [...new Set([...baseList, ...headList])].sort();
    const strict = comparable.filter((key) => !legacyAllowDiff(key));
    return {
      kind: 'same-manifest',
      from: baseManifest.id,
      to: headManifest.id,
      reviewRequired: false,
      baseScenes: baseList,
      headScenes: headList,
      comparable,
      strict,
      retired: {},
      added: {},
    };
  }

  const move = baseManifest.id + ' -> ' + headManifest.id;
  if (!Object.hasOwn(TRANSITIONS, move)) throw new Error('Unsupported manifest transition: ' + move);
  retiredMap ??= TRANSITIONS[move].retired;
  addedMap ??= TRANSITIONS[move].added;
  const shared = new Set();
  const retired = {};
  for (const key of baseList) {
    const role = sceneRole(key);
    if (headManifest.roleSet.has(role)) {
      shared.add(key);
      continue;
    }
    const entry = Object.hasOwn(retiredMap, role) ? retiredMap[role] : null;
    if (!entry || !entry.replacedBy?.length) throw new Error('Unmapped retired scene role: ' + role);
    if (!entry.replacedBy.every((target) => headManifest.roleSet.has(target)))
      throw new Error('Retired role ' + role + ' points to unknown replacement');
    if (!retired[role]) retired[role] = { replacedBy: [...entry.replacedBy], reason: entry.reason, scenes: [] };
    retired[role].scenes.push(key);
  }

  const added = {};
  for (const key of headList) {
    const role = sceneRole(key);
    if (baseManifest.roleSet.has(role)) {
      shared.add(key);
      continue;
    }
    const entry = Object.hasOwn(addedMap, role) ? addedMap[role] : null;
    if (!entry) throw new Error('Unmapped added scene role: ' + role);
    if (!entry.replaces.every((target) => Object.hasOwn(retiredMap, target)))
      throw new Error('Added role ' + role + ' references non-retired role');
    if (!added[role]) added[role] = { replaces: [...entry.replaces], reason: entry.reason, scenes: [] };
    added[role].scenes.push(key);
  }

  const comparable = [...shared].sort();
  if (!comparable.length) throw new Error('Manifest transition has no shared comparable scenes');

  return {
    kind: 'manifest-transition',
    from: baseManifest.id,
    to: headManifest.id,
    reviewRequired: true,
    baseScenes: baseList,
    headScenes: headList,
    comparable,
    strict: [],
    retired,
    added,
  };
}
