import { createContext, memo, useContext, type ReactNode } from 'react';
import { Check } from 'lucide-react';
import type { Way } from '#components/request';
import { Block } from './OrderDraft';
import { References, WebLink } from './WebLink';
import { sectionRepo } from './references';
import { marked, type Token, type Tokens } from 'marked';

/** Resolve inline code naming a known thread or order to what opens it. An order says its `name` in the place of its id. */
export type ThreadLink = (token: string) => (Way & { name?: string }) | null;
export const ThreadLinks = createContext<ThreadLink | null>(null);

const codeClass = 'rounded-xs bg-secondary px-1 py-0.5 font-mono text-fact/5 text-foreground';

function InlineCode({ text }: { text: string }) {
  const way = useContext(ThreadLinks)?.(text);
  if (!way?.open) return <code className={codeClass}>{text}</code>;
  return (
    <button
      type="button"
      role="link"
      data-part="thread-link"
      data-subject={way.subject}
      aria-label={way.name ? `Ouvrir l’ordre ${way.name}` : `Ouvrir le fil ${text}`}
      onClick={way.open}
      className="inline cursor-pointer rounded-sm text-left underline decoration-muted-foreground/60 underline-offset-[3px] hover:decoration-current"
    >
      {way.name ?? <code className={codeClass}>{text}</code>}
    </button>
  );
}

/**
 * Render React children only. HTML and remote images stay inert.
 * `line` says that these tokens have a whole line for them: a link alone there becomes a card.
 */
function content(tokens: Token[] = [], context?: string, line = false): ReactNode {
  let repo = context;
  const alone = line && tokens.length === 1;
  return tokens.map((token, i) => {
    if (token.type === 'heading' || token.type === 'paragraph') {
      const section = sectionRepo(token.raw);
      if (section || token.type === 'heading' || /^\*\*[^*]+\*\*\s*$/.test(token.raw))
        repo = section ?? context;
    }
    switch (token.type) {
      case 'space':
        return null;
      case 'heading':
        return (
          <h4 key={i} className="mt-6 text-sm font-semibold">
            {content(token.tokens, repo, true)}
          </h4>
        );
      case 'blockquote':
        return (
          <blockquote key={i} className="my-3 border-l-2 border-border pl-4 text-muted-foreground">
            {content(token.tokens, repo)}
          </blockquote>
        );
      case 'html':
      case 'def':
        return (
          <span key={i} className="whitespace-pre-wrap">
            {token.raw}
          </span>
        );
      case 'escape':
        return token.text;
      case 'del':
        return <del key={i}>{content(token.tokens, repo, alone)}</del>;
      case 'hr':
        return <hr key={i} className="my-3" />;
      case 'br':
        return <br key={i} />;
      case 'paragraph':
        return (
          <p key={i} className="whitespace-pre-wrap">
            {content(token.tokens, repo, true)}
          </p>
        );
      case 'link':
        return <WebLink key={i} explicit href={token.href} text={token.text} standalone={alone} />;
      case 'checkbox':
        return (
          <span key={i} className="relative -ml-6 mr-2 inline-flex size-4 align-[-0.15em]">
            <input
              type="checkbox"
              aria-label={token.checked ? 'Tâche terminée' : 'Tâche à faire'}
              checked={token.checked}
              disabled
              className="m-0 size-full appearance-none rounded-xs border border-input checked:border-foreground checked:bg-foreground disabled:opacity-100 forced-colors:appearance-auto"
            />
            {token.checked && <Check aria-hidden className="pointer-events-none absolute inset-0 size-full p-px text-background forced-colors:hidden" strokeWidth={3} />}
          </span>
        );
      case 'text':
        return token.tokens ? content(token.tokens, repo, true) : <References key={i} text={token.text} repo={repo} />;
      case 'codespan':
        return <InlineCode key={i} text={token.text} />;
      case 'code':
        return (
          <Block key={i} raw={token.raw} text={token.text} lang={token.lang} />
        );
      case 'strong':
        return <strong key={i}>{content(token.tokens, repo, alone)}</strong>;
      case 'em':
        return <em key={i}>{content(token.tokens, repo, alone)}</em>;
      case 'list': {
        const List = token.ordered ? 'ol' : 'ul';
        return (
          <List
            key={i}
            start={typeof token.start === 'number' ? token.start : undefined}
            className="my-3 list-disc space-y-1 pl-6 marker:text-muted-foreground [&:is(ol)]:list-decimal"
          >
            {token.items.map((item: Tokens.ListItem, j: number) => (
              <li key={j} className={item.task ? 'list-none' : undefined}>{content(item.tokens, repo)}</li>
            ))}
          </List>
        );
      }
      case 'table':
        return (
          <div key={i} className="my-3 max-w-full overflow-x-auto wrap-break-word">
            <table className="w-full border-collapse text-left text-sm">
              <thead>
                <tr>
                  {token.header.map((cell: Tokens.TableCell, j: number) => (
                    <th scope="col" key={j} className="border-b px-3 py-2 font-semibold text-foreground">
                      {content(cell.tokens, repo)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {token.rows.map((row: Tokens.TableCell[], j: number) => (
                  <tr key={j}>
                    {row.map((cell, k) => (
                      <td key={k} className="border-b px-3 py-2 align-top text-foreground">
                        {content(cell.tokens, repo)}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
      default:
        return token.raw;
    }
  });
}

const prose =
  'reading-copy min-w-0 wrap-anywhere text-base text-foreground [&_code]:text-fact/5 [&_h4]:text-foreground';

export const Markdown = memo(function Markdown({ body, className, repo }: { body: string; className?: string; repo?: string }) {
  try {
    return <div className={prose + (className ? ' ' + className : '')}>{content(marked.lexer(body), repo)}</div>;
  } catch {
    return <p className="whitespace-pre-wrap text-base text-foreground">{body}</p>;
  }
});

export function Reply({ body, repo }: { body: string; repo?: string }) {
  return <Markdown body={body} repo={repo} className="mt-1" />;
}
