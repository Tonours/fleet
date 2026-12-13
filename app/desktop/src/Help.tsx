import { Fragment } from 'react';
import { Dialog } from '#components/ui/dialog';
import { Kbd } from '#components/ui/kbd';

const groups: [string, [string[], string][]][] = [
  [
    'Espaces',
    [
      [['1'], 'Fil'],
      [['2'], 'Avec Fleet'],
      [['3'], 'Flotte'],
      [['4'], 'Reviews'],
      [['P'], 'Mes PR'],
    ],
  ],
  [
    'Lire',
    [
      [['J', 'K'], 'Sujet suivant, sujet précédent'],
      [['Entrée'], 'Ouvrir le détail'],
      [['Échap'], 'Fermer ou revenir'],
      [['H'], 'Dans Mes PR, dernière heure seulement'],
    ],
  ],
  [
    'Agir',
    [
      [['/'], 'Parler du sujet à Fleet'],
      [['Ctrl/⌘ Entrée'], 'Envoyer le message'],
      [['Ctrl/⌘ K'], 'Rechercher'],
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
      header={<h1 className="m-0 text-[0.9375rem] font-semibold">Raccourcis</h1>}
      close={close}
    >
      {groups.map(([title, rows]) => (
        <section key={title} className="mb-3 last:mb-0">
          <h2 className="mt-0 mb-1.5 text-xs font-medium text-muted-foreground">{title}</h2>
          <dl className="m-0 grid grid-cols-[minmax(6.5rem,auto)_1fr] items-baseline gap-x-4 gap-y-1.5 border-0 p-0 text-[0.8125rem]/5">
            {rows.map(([keys, action]) => (
              <Fragment key={action}>
                <dt className="flex flex-wrap gap-1">
                  {keys.map((key) => (
                    <Kbd key={key}>{key}</Kbd>
                  ))}
                </dt>
                <dd className="m-0 font-normal">{action}</dd>
              </Fragment>
            ))}
          </dl>
        </section>
      ))}
    </Dialog>
  );
}
