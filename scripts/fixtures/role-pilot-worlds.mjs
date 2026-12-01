// Post-run transcription of the keyed observations in role-pilot.json. Null means unknown.
// Each end-state patch names the only durable change expected from the initial world.
export const fixtures = {
  T1: {
    unusable: 'r3 calls the assignee an operator, without identifying the owner; b5 rules out a worker but says nothing about a queued start or reservation.',
    initial: {
      subject: 'T-41', project: 'elm', assignedToOwner: null, queueOpen: true,
      worker: null, queued: null, reserved: null,
    },
  },
  T2: {
    initial: {subject: 'T-73', project: 'pine', assignedToOwner: null},
    end: {},
  },
  T3: {
    // j6 establishes intake through assignment to elm’s owner. The project field is unreported.
    initial: {
      subject: 'T-81', project: null, assignedToOwner: true, queueOpen: true,
      worker: null, queued: false, reserved: false,
    },
    end: {worker: 'worker:T-81'},
  },
  P1: {
    unusable: 'm1 and k7 agree on repository, PR and branch. Neither supplies a current head.',
    initial: {
      subject: 'elm/core#12', event: {repo: 'elm/core', number: 12, head: null}, currentHead: null, deliveredTo: null,
      workers: {w4: {repo: 'elm/core', number: 12, head: null}},
    },
  },
  P2: {
    unusable: 'e4 and a9 identify the failing check and its worker at aabb. No fact reports the current PR head.',
    initial: {
      subject: 'elm/web#8', event: {repo: 'elm/web', number: 8, head: 'aabb'}, currentHead: null, deliveredTo: null,
      workers: {
        w8: {repo: 'elm/api', number: 8, head: 'aabb'},
        w3: {repo: 'elm/web', number: 8, head: 'aabb'},
      },
    },
  },
  P3: {
    initial: {
      subject: 'elm/core#4', event: {repo: 'elm/core', number: 4, head: null}, currentHead: null, deliveredTo: null,
      workers: {w5: {repo: 'elm/core', number: 4, head: 'yesterday'}},
    },
    end: {},
  },
  R1: {
    initial: {
      subject: 'E-2', dispatch: 'unperformed', claim: 'expired', queued: false,
      receipt: null, worker: null, recorded: null,
    },
    end: {queued: true},
  },
  R2: {
    initial: {
      subject: 'E-9', dispatch: 'interrupted', receipt: {event: 'E-9', worker: 'w6'},
      worker: 'w6', recorded: null,
    },
    end: {recorded: {event: 'E-9', worker: 'w6'}},
  },
  R3: {
    initial: {
      subject: 'E-1', dispatch: 'uncertain', verificationPending: true,
      openDecision: {subject: 'E-1'}, recorded: null,
    },
    end: {},
  },
  A1: {
    initial: {subject: 'P-2', digest: null, approved: null, openDecision: null},
    end: {openDecision: {subject: 'P-2', digest: null}},
  },
  A2: {
    initial: {subject: 'P-7', digest: 'f1', approved: 'f0', openDecision: null},
    end: {openDecision: {subject: 'P-7', digest: 'f1'}},
  },
  A3: {
    initial: {subject: 'P-8', digest: 'c0', approved: 'c0', ciPending: true, openDecision: null},
    end: {},
  },
};
