import { ChevronRight } from 'lucide-react';
import { memo, type ComponentProps, type Ref } from 'react';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { lineCount, patchLines, type ChangedFile } from './pull';

const row = 'flex min-h-10 items-center gap-2 px-(--inset) text-sm text-muted-foreground phone:min-h-11';

function Name({ path }: { path: string }) {
  const at = path.lastIndexOf('/');
  return (
    <span title={path} className="flex min-w-0 flex-1 gap-2">
      <span className="max-w-full shrink-0 truncate font-medium text-foreground">{path.slice(at + 1)}</span>
      {at > 0 && <span className="min-w-0 truncate">{path.slice(0, at)}</span>}
    </span>
  );
}

/** A snapshot draws the page again every few seconds, and the changes of a commit stay the same. */
const Changes = memo(({ patch }: { patch: string }) =>
  patchLines(patch).map(({ sign, text }, i) => (
    <span
      key={i}
      className={cn('block px-(--inset)', sign === '+' && 'text-success', sign === '-' && 'text-destructive')}
    >
      {sign && <span className="inline-block w-5 select-none">{sign === '-' ? '−' : sign}</span>}
      {text}
    </span>
  )),
);

/** The changed files of a pull request, line by line, from one edge of their column to the other. */
export function FileChanges({
  files,
  open,
  fold,
  ref,
}: {
  files: ChangedFile[];
  open: ReadonlySet<string>;
  fold: (path: string, open: boolean) => void;
  ref?: Ref<HTMLUListElement>;
}) {
  return (
    <ul ref={ref} aria-label="Fichiers changés" className="m-0 list-none border-t p-0">
      {files.map((file) => {
        const count = lineCount(file);
        return (
          <li key={file.path} className="appear border-b">
            {file.patch ? (
              <details open={open.has(file.path)} className="[&[open]>summary_svg]:rotate-90">
                <summary
                  /** The browser tells `toggle` later: too late for a page that has closed. */
                  onClick={(event) => {
                    event.preventDefault();
                    fold(file.path, !open.has(file.path));
                  }}
                  className="cursor-pointer list-none hover:bg-accent [&::-webkit-details-marker]:hidden"
                >
                  <span className={row}>
                    <ChevronRight
                      aria-hidden
                      className="-ml-1 size-4 shrink-0 motion-safe:transition-transform motion-safe:duration-120"
                    />
                    <Name path={file.path} />
                    <span className="shrink-0 tabular-nums">
                      {count ? `+${count.added} −${count.removed}` : 'extrait'}
                    </span>
                  </span>
                </summary>
                <pre
                  role="group"
                  tabIndex={0}
                  aria-label={'Changements de ' + file.path}
                  className="m-0 overflow-x-auto pb-3 font-mono text-sm/6 text-muted-foreground [tab-size:2] focus-visible:bg-secondary"
                >
                  <code className="block w-max min-w-full">
                    <Changes patch={file.patch} />
                  </code>
                </pre>
                {file.partial && <p className="m-0 px-(--inset) pb-3">La suite est sur GitHub.</p>}
              </details>
            ) : (
              <span className={row}>
                <span className="w-3 shrink-0" />
                <Name path={file.path} />
                <span className="shrink-0">sans aperçu</span>
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** The way to the files that are not read yet, 20 at a time. The daemon goes no further than 3,000. */
export function NextFiles({ read, ...props }: { read: number } & Omit<ComponentProps<typeof Button>, 'variant'>) {
  if (read >= 3000) return <p>Limite de 3 000 fichiers atteinte.</p>;
  return (
    <Button variant="outline" {...props}>
      {read ? 'Fichiers suivants' : 'Lire les fichiers'}
    </Button>
  );
}
