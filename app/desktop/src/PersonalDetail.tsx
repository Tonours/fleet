import { PullTitle, statusText } from './Titles';
import { Markdown } from './Markdown';
import { useState, useEffect, useLayoutEffect, useRef } from 'react';
import { Button } from '#components/ui/button';
import { CopyButton } from '#components/copy-button';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { dateLabel } from './board';
import type { Scope, Personal } from './desktop';
import type { ReviewResult } from './proofs';
import { identity } from './requests';
import { exchange } from './dialogue';

type Discussion = {
  partial: boolean;
  items: { text: string; author: string | null; at: string | null; url: string | null }[];
};
type Detail = {
  body: string;
  author: string;
  branch: string;
  baseBranch: string;
  changed: number;
  comments: Discussion;
  threads: {
    path: string;
    line: number | null;
    originalLine?: number | null;
    resolved: boolean | null;
    outdated: boolean | null;
    discussion: Discussion;
  }[];
  partial: boolean;
  checks: {
    partial: boolean;
    summary: string | null;
    items: { name: string; status: string; url: string | null }[];
  };
};
type ChangedFile = { path: string; status: string; patch: string | null; partial: boolean };
type Page = {
  state: string;
  head?: string;
  base?: string;
  at?: string;
  detail?: Detail;
  files?: ChangedFile[];
  demo?: string | null;
  availability?: 'pending' | 'failed' | 'inactive' | null;
};
export type PersonalRead = [
  {
    repo: string;
    number: number;
    head: string;
    epoch: string;
    base?: string;
    files?: number;
    demo?: boolean;
  },
  Page,
];

function Comments({ data, now }: { data: Discussion; now: string }) {
  return (
    <>
      {data.items.map((row, i) => (
        <article className="my-3" key={row.url ?? i}>
          <strong>{row.author ?? 'Auteur inconnu'}</strong> ·{' '}
          {row.at ? dateLabel(row.at, now) : 'Date inconnue'}
          <p className="whitespace-pre-wrap">{row.text}</p>
          {row.url?.startsWith('https://github.com/') && (
            <CopyButton value={row.url} label="Copier le lien du commentaire" />
          )}
        </article>
      ))}
      {data.partial && <p>Commentaires ou extraits partiels</p>}
    </>
  );
}

const sections = ['Description', 'Commentaires', 'CI', 'Fichiers', 'Démo'] as const;
const fileLabels: Record<string, string> = {
  modified: 'Modifié',
  added: 'Ajouté',
  removed: 'Supprimé',
  renamed: 'Renommé',
  copied: 'Copié',
};
const checks: Record<string, string> = {
  SUCCESS: 'Réussi',
  FAILURE: 'Échec',
  PENDING: 'En attente',
  IN_PROGRESS: 'En cours',
  QUEUED: 'En file',
  CANCELLED: 'Annulé',
  SKIPPED: 'Ignoré',
  TIMED_OUT: 'Délai dépassé',
  NEUTRAL: 'Neutre',
  ERROR: 'Erreur',
};

export function PersonalDetail({
  scope,
  pr,
  active,
  inspect,
  omitted,
}: {
  scope: Scope;
  pr: Personal;
  active: boolean;
  omitted: boolean;
  inspect?: ReviewResult;
}) {
  const [section, select] = useState<(typeof sections)[number]>('Description');

  const [page, setPage] = useState<Page>();
  const [files, list] = useState<ChangedFile[]>([]);
  const [fileTime, stamp] = useState('');
  const [demo, preview] = useState<Page>();
  const [busy, wait] = useState(false);
  const [problem, warn] = useState('');
  const now = scope.board.at;
  const stale =
    omitted || scope.disabled || scope.board.sources.some((s) => s.name.toLowerCase() === 'github' && s.stale);
  const trigger = useRef<HTMLElement | null>(null);
  const focused = useRef<HTMLElement | null>(null);
  const tabs = useRef<HTMLDivElement>(null);
  const generation = useRef(0);
  const revision = useRef(pr.head);
  useLayoutEffect(() => {
    if (revision.current === pr.head) return;
    revision.current = pr.head;
    generation.current++;
    setPage(undefined);
    list([]);
    stamp('');
    preview(undefined);
    warn('');
    wait(false);
  }, [pr.head]);
  useLayoutEffect(() => {
    if (busy) return;
    const origin = trigger.current;
    trigger.current = null;
    const previous = focused.current;
    const disabled = previous?.matches(':disabled');
    if (!active) return;
    if (document.activeElement !== document.body && !(disabled && document.activeElement === previous)) return;
    // Chromium drops focus while the pressed button is disabled for a remote read.
    if (origin?.isConnected && !origin.matches(':disabled')) {
      origin.focus({ preventScroll: true });
    } else if (origin || disabled || (previous && !previous.isConnected)) {
      tabs.current?.querySelector<HTMLElement>('[aria-pressed=true]')?.focus({ preventScroll: true });
    }
  });
  const detail = page?.head === pr.head ? page?.detail : undefined;
  const blocked = busy || stale || !!problem;
  async function load(section: 'detail' | 'files' | 'demo') {
    if (busy || !pr.head || stale) return;
    const started = generation.current;
    trigger.current = document.activeElement === focused.current ? focused.current : null;
    wait(true);
    try {
      const result = await exchange(scope, 'personal', {
        repo: pr.repo,
        number: pr.number,
        head: pr.head,
        epoch: scope.board.desktop.feed.cursor.epoch,
        ...(section === 'detail' ? {} : { base: page?.base }),
        ...(section === 'files'
          ? { files: files.length / 20 + 1 }
          : section === 'demo'
            ? { demo: true }
            : {}),
      });
      if (started !== generation.current) return;
      if (result.state === 'changed') {
        setPage(undefined);
        list([]);
        preview(undefined);
        stamp('');
        // A retargeted base needs fresh detail even when the listed head stays the same.
        warn(section === 'detail' ? 'La révision a changé. Actualise Mes PR.' : '');
        return;
      }
      if (
        result.state !== 'ok' ||
        result.head !== pr.head ||
        !result.base ||
        !result.at ||
        (section !== 'detail' && page?.base !== result.base)
      )
        throw new Error();
      if (section === 'detail') {
        if (!result.detail) throw new Error();
        setPage(result);
        list([]);
        stamp('');
        preview(undefined);
      } else if (section === 'files') {
        if (!result.files || !detail || result.files.length !== Math.min(20, detail.changed - files.length))
          throw new Error();
        list([...files, ...result.files]);
        stamp(result.at);
      } else preview(result);
      warn('');
    } catch {
      if (started !== generation.current) return;
      warn('Lecture GitHub incomplète. Actualise le détail avant de poursuivre.');
    } finally {
      if (started === generation.current) wait(false);
    }
  }
  const valid = !!pr.head && /^[0-9a-f]{40}$/i.test(pr.head);
  useEffect(() => {
    if (active && valid && !stale && !problem && !busy && !page) void load('detail');
  }, [active, valid, stale, problem, busy, page]);
  return (
    <div
      className="min-w-0 min-[64rem]:grid min-[64rem]:grid-cols-[minmax(0,1fr)_clamp(270px,21.5vw,418px)]"
      onFocusCapture={(event) => {
        focused.current = event.target;
        trigger.current = null;
      }}
      data-pull={identity(pr)}
    >
      <section
        aria-label="Détail GitHub"
        className="min-w-0 space-y-4 wrap-anywhere px-[clamp(1rem,3vw,4rem)] py-7"
      >
        <p className="text-muted-foreground">
          {pr.repo} / #{pr.number}
        </p>
        <PullTitle text={pr.title} detail />
        <p className="text-xs text-muted-foreground">Révision {pr.head ?? 'inconnue'}</p>
        {!valid && <p>Lecture détaillée indisponible sans révision complète.</p>}
        {(detail || problem) && (
          <Button variant="outline" disabled={busy || stale} onClick={() => void load('detail')}>
            {detail ? 'Actualiser le détail' : 'Lire sur GitHub'}
          </Button>
        )}
        {busy && <p role="status">Lecture en cours…</p>}
        {(problem || stale) && (
          <StatusLabel as="p" tone="warning">
            {problem ||
              (detail
                ? omitted && scope.board.prs
                  ? 'Dernière lecture disponible · PR absente du relevé partiel'
                  : 'Dernière lecture disponible · Hors connexion ou données anciennes'
                : 'Aucune lecture disponible pour cette PR.')}
          </StatusLabel>
        )}
        {detail && page?.at && (
          <p>
            {detail.author} · {detail.branch} → {detail.baseBranch} · GitHub lu le {dateLabel(page.at, now)}
          </p>
        )}
        {valid && (
          <div
            ref={tabs}
            role="group"
            aria-label="Sections GitHub"
            className="flex flex-wrap gap-1 border-b border-border pb-2"
          >
            {sections.map((name) => (
              <Button
                variant="ghost"
                key={name}
                aria-pressed={section === name}
                className="aria-pressed:bg-accent aria-pressed:text-foreground"
                onClick={() => select(name)}
              >
                {name}
              </Button>
            ))}
          </div>
        )}
        {detail && (
          <>
            {section === 'Description' && (
              <>
                <h3>Description</h3>
                {detail.body.trim() ? (
                  <Markdown body={detail.body} className="max-w-[85ch]" />
                ) : (
                  <p>Aucune description.</p>
                )}
              </>
            )}
            {section === 'CI' && (
              <>
                <h3>Contrôles GitHub</h3>
                {detail.checks.partial ? (
                  <StatusLabel as="p" tone="warning">
                    Contrôles partiels · {detail.checks.items.length} lus sur un maximum de 50
                  </StatusLabel>
                ) : (
                  <p>
                    {detail.checks.summary
                      ? (checks[detail.checks.summary] ?? detail.checks.summary)
                      : 'Bilan inconnu'}
                  </p>
                )}
                {detail.checks.items.map((check, i) => (
                  <div key={i}>
                    {check.name} · {checks[check.status] ?? check.status}{' '}
                    {check.url?.startsWith('https://') && (
                      <CopyButton value={check.url} label={'Copier le lien de ' + check.name} />
                    )}
                  </div>
                ))}
              </>
            )}
            {section === 'Commentaires' && (
              <>
                <h3>Commentaires · {detail.comments.items.length}</h3>
                {detail.comments.partial && (
                  <p>Les 20 derniers commentaires au maximum, 750 caractères par commentaire.</p>
                )}
                <Comments data={detail.comments} now={now} />
                <h3>Fils de review · {detail.threads.length}</h3>
                {detail.partial && (
                  <p>
                    Lecture partielle · 20 premiers fils, 5 commentaires par fil et 750 caractères par
                    commentaire au maximum.
                  </p>
                )}
                {detail.threads.map((thread, i) => (
                  <div key={i}>
                    <p>
                      {thread.path}
                      {thread.line != null
                        ? ' · ' + thread.line
                        : thread.originalLine != null
                          ? ' · ligne d’origine ' + thread.originalLine
                          : ''}{' '}
                      ·{' '}
                      {thread.resolved == null
                        ? 'Résolution inconnue'
                        : thread.resolved
                          ? 'Résolu'
                          : 'Ouvert'}
                      {thread.outdated
                        ? ' · Obsolète'
                        : thread.outdated == null
                          ? ' · Révision inconnue'
                          : ''}
                    </p>
                    <Comments data={thread.discussion} now={now} />
                  </div>
                ))}
              </>
            )}
            {section === 'Démo' && (
              <>
                <h3>Démo de cette révision</h3>
                {demo?.at && (
                  <p>
                    {dateLabel(demo.at, now)} ·{' '}
                    {demo.demo?.startsWith('https://') ? (
                      <CopyButton label="Copier le lien de la démo" value={demo.demo} />
                    ) : (
                      <>
                        {demo.availability === 'pending'
                          ? 'Déploiement en cours.'
                          : demo.availability === 'failed'
                            ? 'Échec du déploiement.'
                            : demo.availability === 'inactive'
                              ? 'Démo inactive.'
                              : 'Aucune démo confirmée.'}{' '}
                        Consulte les captures dans les preuves Fleet si elles sont disponibles.
                      </>
                    )}
                  </p>
                )}
                <Button variant="outline" disabled={blocked} onClick={() => void load('demo')}>
                  Chercher une démo
                </Button>
              </>
            )}
            {section === 'Fichiers' && (
              <>
                <h3>
                  Fichiers · {files.length} sur {detail.changed}
                </h3>
                {fileTime && <p>Dernière page lue le {dateLabel(fileTime, now)}</p>}
                {files.map((file) => (
                  <Disclosure
                    key={file.path}
                    summary={file.path + ' · ' + (fileLabels[file.status] ?? file.status)}
                  >
                    {file.patch ? (
                      <pre className="overflow-auto whitespace-pre-wrap">{file.patch}</pre>
                    ) : (
                      <p>Extrait indisponible</p>
                    )}
                    {file.patch && file.partial && <p>Extrait tronqué · 4 000 caractères maximum</p>}
                  </Disclosure>
                ))}
                {files.length < detail.changed &&
                  (files.length >= 3000 ? (
                    <p>Limite de 3 000 fichiers atteinte.</p>
                  ) : (
                    <Button variant="outline" disabled={blocked} onClick={() => void load('files')}>
                      {files.length ? 'Fichiers suivants' : 'Lire les fichiers'}
                    </Button>
                  ))}
              </>
            )}
          </>
        )}
      </section>
      <aside
        aria-label="État de la PR"
        className="space-y-4 border-border px-6 py-7 min-[64rem]:border-l min-[64rem]:sticky min-[64rem]:top-0 min-[64rem]:max-h-[calc(100dvh-6.5rem)] min-[64rem]:overflow-y-auto overscroll-contain wrap-anywhere"
      >
        <h2>État de la PR</h2>
        <p>{statusText(pr.fact)}</p>
        <h3>CI GitHub</h3>
        <p>
          {detail?.checks.partial
            ? 'Lecture partielle'
            : detail?.checks.summary
              ? (checks[detail.checks.summary] ?? detail.checks.summary)
              : 'Bilan inconnu'}
        </p>
        {detail?.checks.items.slice(0, 5).map((check, i) => (
          <p key={i}>
            {check.name} · {checks[check.status] ?? check.status}
          </p>
        ))}
        {detail && detail.checks.items.length > 5 && (
          <Button variant="link" onClick={() => select('CI')}>
            Tous les contrôles lus
          </Button>
        )}
        {inspect && (
          <>
            <h3>Vérifications Fleet</h3>
            <Button variant="outline" onClick={() => inspect({ repo: pr.repo, number: pr.number })}>
              Voir le résultat
            </Button>
          </>
        )}
      </aside>
    </div>
  );
}
