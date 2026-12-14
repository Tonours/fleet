import { memo, type ReactNode } from 'react';
import { marked, type Token, type Tokens } from 'marked';

// Render Markdown as React children only. Never load a remote image,
// follow a link or insert HTML supplied by the author.
function content(tokens: Token[] = []): ReactNode {
  return tokens.map((token, i) => {
    switch (token.type) {
      case 'space':
        return null;
      case 'heading':
        return (
          <h4 key={i} className="mt-5 font-semibold">
            {content(token.tokens)}
          </h4>
        );
      case 'blockquote':
        return (
          <blockquote key={i} className="my-3 border-l-2 border-border pl-4 text-muted-foreground">
            {content(token.tokens)}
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
        return <del key={i}>{content(token.tokens)}</del>;
      case 'hr':
        return <hr key={i} className="my-3" />;
      case 'br':
        return <br key={i} />;
      case 'paragraph':
        return (
          <p key={i} className="whitespace-pre-wrap">
            {content(token.tokens)}
          </p>
        );
      case 'text':
        return token.tokens ? content(token.tokens) : token.text;
      case 'codespan':
        return (
          <code key={i} className="rounded-md bg-secondary/90 px-1.5 py-0.5 font-mono text-[0.8125rem] text-foreground">
            {token.text}
          </code>
        );
      case 'code':
        return (
          <pre key={i} className="overflow-auto rounded-xl border border-border/70 bg-surface-subtle px-4 py-3 font-mono text-[0.8125rem]/[1.55]">
            {token.text}
          </pre>
        );
      case 'strong':
        return <strong key={i}>{content(token.tokens)}</strong>;
      case 'em':
        return <em key={i}>{content(token.tokens)}</em>;
      case 'list': {
        const List = token.ordered ? 'ol' : 'ul';
        return (
          <List
            key={i}
            start={typeof token.start === 'number' ? token.start : undefined}
            className="my-2.5 list-disc space-y-1.5 pl-5 marker:text-muted-foreground [&:is(ol)]:list-decimal"
          >
            {token.items.map((item: Tokens.ListItem, j: number) => (
              <li key={j}>{content(item.tokens)}</li>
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
                      {content(cell.tokens)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {token.rows.map((row: Tokens.TableCell[], j: number) => (
                  <tr key={j}>
                    {row.map((cell, k) => (
                      <td key={k} className="border-b px-3 py-2 align-top text-foreground">
                        {content(cell.tokens)}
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
  'min-w-0 space-y-3 text-[0.9375rem]/[1.65] text-foreground [&_p]:m-0 [&_p]:text-[0.9375rem]/[1.65] [&_p]:text-foreground [&_p+p]:mt-3 [&_p+pre]:mt-3 [&_code]:text-[0.875em] [&_h4]:text-foreground [&_h4:first-child]:mt-0';

export const Markdown = memo(function Markdown({ body, className }: { body: string; className?: string }) {
  try {
    return <div className={prose + (className ? ' ' + className : '')}>{content(marked.lexer(body))}</div>;
  } catch {
    return <p className="whitespace-pre-wrap text-sm/6 text-foreground">{body}</p>;
  }
});

export function Reply({ body }: { body: string }) {
  return (
    <Markdown
      body={body}
      className="mt-1.5 space-y-3.5 text-[0.9375rem]/[1.65] wrap-anywhere [&_p]:text-[0.9375rem]/[1.65] [&_p+pre]:mt-3"
    />
  );
}
