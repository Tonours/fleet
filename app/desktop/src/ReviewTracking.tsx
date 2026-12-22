import { Component, createRef, type ReactNode } from 'react';

const begins = (main: HTMLElement) =>
  main.querySelector<HTMLElement>('[data-part=workspace] > :not([hidden]) [data-part=review-tracking]');

const place = (el: HTMLElement, main: HTMLElement) => el.getBoundingClientRect().top - main.getBoundingClientRect().top;

/** Where the tracking begins, once the reader has it in view. */
export function trackingPlace(main: HTMLElement) {
  const tracking = begins(main);
  if (!tracking || main.scrollTop === 0) return undefined;
  const top = place(tracking, main);
  return top < main.clientHeight ? top : undefined;
}

export function holdTracking(main: HTMLElement, top: number) {
  const tracking = begins(main);
  if (tracking) main.scrollTop += place(tracking, main) - top;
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
    const main = this.root.current?.closest('main');
    return main ? (trackingPlace(main) ?? null) : null;
  }

  componentDidUpdate(_props: unknown, _state: unknown, top: number | null) {
    const main = this.root.current?.closest('main');
    if (main && top !== null) holdTracking(main, top);
  }

  render() {
    return (
      <div ref={this.root} data-part="review-tracking" className="border-t border-border pt-6">
        {this.props.children}
      </div>
    );
  }
}
