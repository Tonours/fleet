import type { Reading, Member, WorkActivity } from '../src/desktop';

export function activity(board: Reading, fixed: boolean) {
  const now = Date.parse(board.at);
  const base = board.desktop.missions[0];
  function worker(id: string, phase: WorkActivity['phase'], age?: number): Member {
    return {
      ...base.members[0],
      id,
      project: id,
      slug: id,
      pane: null,
      note:
        id === 'Tests'
          ? 'Vérifie les raccourcis au clavier.'
          : 'Rétablit la sélection après la fermeture du menu.',
      state: 'working',
      stage: 'progress',
      work: {
        phase,
        observed: now,
        nextStep: 'Tester les flèches',
        dependencies:
          phase === 'waiting'
            ? [{ kind: 'external', target: 'Produit', reason: 'Validation', since: now - 120000 }]
            : [],
        correction: id === 'Tests' && !fixed ? 'Neuvième raccourci' : null,
      },
      success:
        age === undefined
          ? null
          : {
              source: 'ci',
              reference: id,
              revision: 'abc',
              label: '8 raccourcis sur 12 validés.',
              completed: now - age * 60000,
              observed: now,
            },
    };
  }
  board.needsYou.questions = { items: [], more: 0 };
  board.desktop.missionActivity = true;
  board.desktop.missions = [
    {
      ...base,
      id: 'a',
      name: 'Simplifier les menus',
      members: [worker('Navigation', 'code', 35), worker('Tests', 'tests', fixed ? 0 : 22)],
    },
    { ...base, id: 'b', name: 'Tickets', members: [worker('Zendesk', 'waiting', 47)] },
    { ...base, id: 'c', name: 'Session', members: [worker('Comptes', 'tests', 14)] },
    { ...base, id: 'd', name: 'Filtres', members: [worker('Recherche', 'code')] },
  ];
}

export function contacts(board: Reading) {
  activity(board, false);
  board.desktop.agentDialogue = true;
  board.desktop.agentSend = true;
  for (const mission of board.desktop.missions) {
    mission.root = mission.members[0].id;
    for (const member of mission.members) member.generation = 'v1';
  }
}
