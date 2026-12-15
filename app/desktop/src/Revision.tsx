import { CopyButton } from '#components/copy-button';

type Head = string | null | undefined;

export function shortRevision(head: string, peers: Head[]) {
  let length = 8;
  for (const other of peers) {
    if (!other || other === head) continue;
    while (length < head.length && other.startsWith(head.slice(0, length))) length++;
  }
  return head.slice(0, length);
}

export function Revision({ head, peers }: { head: Head; peers: Head[] }) {
  if (!head || !/^[a-f0-9]{40}$/i.test(head)) return <>Révision {head || 'inconnue'}</>;
  return (
    <span className="inline-flex max-w-full items-center gap-1 align-middle text-sm">
      <span className="min-w-0 wrap-anywhere font-mono" title={head}>Révision {shortRevision(head, peers)}</span>
      <CopyButton compact value={head} label={'Copier la révision ' + head} />
    </span>
  );
}
