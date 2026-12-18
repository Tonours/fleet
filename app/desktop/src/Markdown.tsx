import { createContext, memo, useContext, type ReactNode } from 'react';
import { Check } from 'lucide-react';
import { References, WebLink } from './WebLink';
import { sectionRepo } from './references';
import { marked, type Token, type Tokens } from 'marked';

/** Resolve inline code naming a known thread to the action that opens it. */
export type ThreadLink = (token: string) => (() => void) | null;
export const ThreadLinks = createContext<ThreadLink | null>(null);

const codeClass = 'rounded-md bg-secondary/90 px-1.5 py-0.5 font-mono text-[0.8125rem] text-foreground';

function InlineCode({ text }: { text: string }) {
  const open = useContext(ThreadLinks)?.(text);
  if (!open) return <code className={codeClass}>{text}</code>;
  return (
    <button
      type="button"
      role="link"
      data-part="thread-link"
      aria-label={`Ouvrir le fil ${text}`}
      onClick={open}
      className="inline cursor-pointer rounded-sm text-left underline decoration-muted-foreground/60 underline-offset-[3px] hover:decoration-current"
    >
      <code className={codeClass}>{text}</code>
    </button>
  );
}

// Render React children only. HTML and remote images stay inert.
function content(tokens: Token[] = [], context?: string): ReactNode {
  let repo = context;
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
          <h4 key={i} className="mt-6 text-[1.0625rem]/6 font-semibold">
            {content(token.tokens, repo)}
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
        return <del key={i}>{content(token.tokens, repo)}</del>;
      case 'hr':
        return <hr key={i} className="my-3" />;
      case 'br':
        return <br key={i} />;
      case 'paragraph':
        return (
          <p key={i} className="whitespace-pre-wrap">
            {content(token.tokens, repo)}
          </p>
        );
      case 'link':
        return <WebLink key={i} explicit href={token.href} text={token.text} standalone={tokens.length === 1} />;
      case 'checkbox':
        return (
          <span key={i} className="relative -ml-5 mr-1.5 inline-flex size-3.5 align-[-0.1em]">
            <input
              type="checkbox"
              aria-label={token.checked ? 'Tâche terminée' : 'Tâche à faire'}
              checked={token.checked}
              disabled
              className="m-0 size-full appearance-none rounded-sm border border-input checked:border-foreground checked:bg-foreground disabled:opacity-100 forced-colors:appearance-auto"
            />
            {token.checked && <Check aria-hidden className="pointer-events-none absolute inset-0 size-full p-px text-background forced-colors:hidden" strokeWidth={3} />}
          </span>
        );
      case 'text':
        return token.tokens ? content(token.tokens, repo) : <References key={i} text={token.text} repo={repo} />;
      case 'codespan':
        return <InlineCode key={i} text={token.text} />;
      case 'code':
        return (
          <pre key={i} className="overflow-auto rounded-xl border border-border/70 bg-surface-subtle px-4 py-3 font-mono text-[0.8125rem]/[1.55]">
            {token.text}
          </pre>
        );
      case 'strong':
        return <strong key={i}>{content(token.tokens, repo)}</strong>;
      case 'em':
        return <em key={i}>{content(token.tokens, repo)}</em>;
      case 'list': {
        const List = token.ordered ? 'ol' : 'ul';
        return (
          <List
            key={i}
            start={typeof token.start === 'number' ? token.start : undefined}
            className="my-3 list-disc space-y-1.5 pl-5 marker:text-muted-foreground [&:is(ol)]:list-decimal"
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
  'reading-copy min-w-0 wrap-anywhere text-base/[1.65] text-foreground [&_code]:text-[0.875em] [&_h4]:text-foreground';

export const Markdown = memo(function Markdown({ body, className, repo }: { body: string; className?: string; repo?: string }) {
  try {
    return <div className={prose + (className ? ' ' + className : '')}>{content(marked.lexer(body), repo)}</div>;
  } catch {
    return <p className="whitespace-pre-wrap text-sm/6 text-foreground">{body}</p>;
  }
});

export function Reply({ body, repo }: { body: string; repo?: string }) {
  return <Markdown body={body} repo={repo} className="mt-2" />;
}
