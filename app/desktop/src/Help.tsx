import { Fragment } from 'react';
import { Dialog } from '#components/ui/dialog';
import { Kbd } from '#components/ui/kbd';
import { keyOf, spaces, type InBar } from './desktop';
import { setSingleKeys, useSingleKeys } from './singleKeys';

/** `or` stands between two keys that do the same. */
type Group = [string, [keys: string[], action: string, or?: boolean][]];

const letters: Record<InBar, string> = { day: 'A', factory: 'U', personal: 'P', reviews: 'R' };

const groupsOf = (all: InBar[], dialogue: boolean): Group[] => [
  [
    'Travaux ouverts',
    [
      [['0', letters.day, 'Alt 0'], 'Aujourd’hui', true],
      [['Alt 1–9'], 'Le travail ouvert à cette place'],
      [['←', '→'], 'Place précédente, suivante'],
      [['N'], 'Nouveau travail'],
      [['Suppr'], 'Fermer l’onglet qui a le focus'],
      [['Ctrl/⌘ Z'], 'Rouvrir le dernier onglet fermé'],
    ],
  ],
  [
    'Autres vues',
    [
      ...all.filter((space) => space !== 'day').map((space): Group[1][number] => [
        [keyOf(space, all), letters[space]],
        spaces[space],
        true,
      ]),
      ...(dialogue ? [[['F'], 'Ce qu’il fait pour toi'] satisfies Group[1][number]] : []),
      [['J', 'K'], 'Nom ou élément suivant, précédent'],
    ],
  ],
  ...(all.includes('factory')
    ? ([
        [
          'Usine',
          [
            [['↑', '↓'], 'Ordre précédent, suivant'],
            [['→'], 'Ouvrir l’ordre'],
            [['T'], 'Tout l’échange avec son agent, ou le fermer'],
            [['Échap'], 'Revenir à la liste, puis à Aujourd’hui'],
          ],
        ],
      ] satisfies Group[])
    : []),
  [
    'Sujets',
    [
      [['↑', '↓'], 'Sujet précédent, suivant'],
      [['J', 'K'], 'Ligne modifiée suivante, précédente'],
      [['C'], 'Corriger la ligne sélectionnée'],
      [['Ctrl/⌘ Entrée'], 'Renvoyer les corrections à l’agent'],
      [['Ctrl/⌘ Z'], 'Rétablir la correction retirée'],
      [['L'], 'Marquer lu un fichier d’une PR, puis aller au suivant'],
      [['Échap'], 'Fermer la dernière page ouverte'],
    ],
  ],
  [
    'Questions & décisions',
    [
      [['1–9'], 'Choisir une option ou Autre réponse'],
      [['↑', '↓'], 'Naviguer entre les options'],
      [['Entrée'], 'Continuer ou envoyer'],
      [['Échap'], 'Fermer un dialogue'],
    ],
  ],
  [
    'Le Chief',
    [
      [['Entrée'], 'Envoyer le message'],
      [['Maj Entrée'], 'Sauter une ligne'],
      [['/'], 'Écrire au Chief. Dans le message, proposer une commande ou un skill'],
      [['Ctrl/⌘ K'], 'Rechercher une décision, une PR ou un agent'],
      [['Ctrl/⌘ .'], 'Arrêter la réponse du Chief'],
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

export function Help({ all, dialogue = true, close }: { all: InBar[]; dialogue?: boolean; close: () => void }) {
  const letters = useSingleKeys();
  return (
    <Dialog
      label="Raccourcis"
      header={<h1 className="m-0 text-base font-semibold">Raccourcis</h1>}
      close={close}
      className="w-[min(94vw,40rem)]"
    >
      <div className="columns-[15rem] gap-6">
        {groupsOf(all, dialogue).map(([title, rows]) => (
          <section key={title} className="mb-6 break-inside-avoid last:mb-0">
            <h2 className="m-0 mb-1 text-xs/5">{title}</h2>
            <dl className="text-sm">
              {rows.map(([keys, action, or]) => (
                <div key={action} className="flex items-start justify-between gap-3 py-1">
                  {/* Read before the action they trigger, shown after it. */}
                  <dt className="order-last flex shrink-0 gap-1">
                    {keys.map((key, i) => (
                      <Fragment key={key}>
                        {or && i > 0 && <span className="text-xs/5 text-muted-foreground">ou</span>}
                        <Kbd>{key}</Kbd>
                      </Fragment>
                    ))}
                  </dt>
                  <dd className="min-w-0">{action}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
      <label className="mt-6 flex cursor-pointer items-start gap-2 border-t border-border pt-4 text-sm">
        <input
          type="checkbox"
          className="mt-0.75 mb-0 accent-foreground"
          checked={letters}
          onChange={(e) => setSingleKeys(e.currentTarget.checked)}
        />
        <span>
          Raccourcis à une touche
          <small className="block text-xs/5 text-muted-foreground">
            À désactiver avec la dictée vocale. Les touches d’une décision et Ctrl/⌘ K restent actives.
          </small>
        </span>
      </label>
    </Dialog>
  );
}
