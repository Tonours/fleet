import { Component, createRef, type ReactNode } from 'react';

/** A sheet that is kept for later stays in the page, hidden and without a place of its own. */
const begins = (host: HTMLElement) =>
  [...host.querySelectorAll<HTMLElement>(
    host.matches('[data-part=sheet]') ? '[data-part=review-tracking]' : '[data-part=workspace] > :not([hidden]) [data-part=review-tracking]',
  )].find((tracking) => tracking.getClientRects().length > 0);

const place = (el: HTMLElement, host: HTMLElement) => el.getBoundingClientRect().top - host.getBoundingClientRect().top;

/** Where the tracking begins, once the reader has it in view. */
export function trackingPlace(host: HTMLElement) {
  const tracking = begins(host);
  if (!tracking || host.scrollTop === 0) return undefined;
  const top = place(tracking, host);
  return top < host.clientHeight ? top : undefined;
}

export function holdTracking(host: HTMLElement, top: number) {
  const tracking = begins(host);
  if (tracking) host.scrollTop += place(tracking, host) - top;
}

/**
 * The title and the status of the open review sit above its tracking and change
 * height with it on screen. Only that is made up for: the tracking itself reads
 * like any other list. A class, because only a class can measure the page just
 * before any update, whatever caused it.
 */
export class ReviewTracking extends Component<{ children: ReactNode }> {
  private readonly root = createRef<HTMLDivElement>();

  getSnapshotBeforeUpdate() {
    if (this.root.current?.closest('[data-part=sheet]')) return null;
    const host = this.root.current?.closest<HTMLElement>('main');
    return host ? (trackingPlace(host) ?? null) : null;
  }

  componentDidUpdate(_props: unknown, _state: unknown, top: number | null) {
    if (top === null) return;
    const host = this.root.current?.closest<HTMLElement>('main');
    if (host) holdTracking(host, top);
  }

  render() {
    return (
      <div ref={this.root} data-part="review-tracking" className="border-t border-border pt-6">
        {this.props.children}
      </div>
    );
  }
}
