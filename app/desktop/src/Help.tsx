import { Dialog } from '#components/ui/dialog';
import { Kbd } from '#components/ui/kbd';

const groups: [string, [string[], string][]][] = [
  [
    'Espaces',
    [
      [['1'], 'Fleet, puis ce qui t’attend'],
      [['P'], 'Mes PR'],
      [['2'], 'Reviews'],
      [['J', 'K'], 'Élément suivant, précédent'],
    ],
  ],
  [
    'Questions & décisions',
    [
      [['1–9'], 'Choisir une option ou Autre…'],
      [['↑', '↓'], 'Naviguer entre les options'],
      [['Entrée'], 'Continuer ou envoyer'],
      [['Échap'], 'Fermer un dialogue'],
    ],
  ],
  [
    'Conversation avec Fleet',
    [
      [['Entrée'], 'Envoyer le message'],
      [['Maj Entrée'], 'Sauter une ligne'],
      [['/'], 'Écrire à Fleet'],
      [['Ctrl/⌘ K'], 'Rechercher une décision, une PR ou un agent'],
      [['H'], 'Dans Mes PR, dernière heure seulement'],
      [['?'], 'Afficher cette aide'],
    ],
  ],
  [
    'Taille du texte',
    [
      [['Ctrl/⌘ +'], 'Agrandir'],
      [['Ctrl/⌘ -'], 'Réduire'],
      [['Ctrl/⌘ 0'], 'Revenir à 100 %'],
    ],
  ],
];

export function Help({ close }: { close: () => void }) {
  return (
    <Dialog
      label="Raccourcis"
      header={<h1 className="m-0 text-[0.9375rem]/5 font-semibold">Raccourcis</h1>}
      close={close}
      className="w-[min(94vw,40rem)]"
    >
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))] gap-x-8 gap-y-5">
        {groups.map(([title, rows]) => (
          <section key={title}>
            <h2 className="m-0 mb-1 text-xs/5">{title}</h2>
            <dl className="text-[0.8125rem]/5">
              {rows.map(([keys, action]) => (
                <div key={action} className="flex items-start justify-between gap-3 py-1">
                  {/* Read before the action they trigger, shown after it. */}
                  <dt className="order-last flex shrink-0 gap-1">
                    {keys.map((key) => (
                      <Kbd key={key}>{key}</Kbd>
                    ))}
                  </dt>
                  <dd className="min-w-0">{action}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
