// Run after npm run build on macOS with swift tests/layout.swift.
// The system WKWebView can retain a descendant's padding after :has() stops
// matching, even when Playwright's bundled WebKit recomputes it correctly.
// Its scroll bars can also take room, and older ones cannot keep that room free.
import AppKit
import WebKit

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let assets = URL(fileURLWithPath: "dist/assets", isDirectory: true)
let styles = try FileManager.default.contentsOfDirectory(at: assets, includingPropertiesForKeys: nil)
    .filter { $0.pathExtension == "css" }
    .map { try String(contentsOf: $0, encoding: .utf8) }.joined(separator: "\n")

let viewports: [(String, CGFloat, CGFloat)] = [
    ("desktop-1280", 1280, 820),
    ("compact-900", 900, 720),
    ("wide-2560", 2560, 1382),
]

// A tool of the bar, and its words, which a narrow window hides.
let tool = "inline-flex items-center border border-transparent text-sm h-8 shrink-0 gap-2 rounded-sm px-2.5 py-0 font-normal whitespace-nowrap"
let words = "max-[77.5rem]:hidden"

// The frame that App and Workspace draw, with their classes.
let html = """
<!doctype html><style>\(styles)</style>
<div id="app" class="flex h-screen flex-col">
  <header class="relative flex min-h-14 shrink-0 border-b border-border bg-surface-subtle">
    <div id="bar" class="flex min-w-0 flex-1 items-center gap-1 pr-3.5">
      <div id="spaces" class="contents">
        <nav data-part="in-hand">
          <div class="tab" data-line="true"><button data-tab="day"><span data-part="tab-name">Aujourd’hui</span><span data-part="tab-word" class="fact">1 pour toi</span></button></div>
          <div data-part="hands" style="--n: 2; --beside: 1">
            <div data-part="tabs">
              <div class="tab" data-marked="true"><button data-tab="work"><svg class="size-4.5 shrink-0"></svg><span data-part="tab-name">Thème sombre</span><span data-part="tab-word" class="fact">Écrit le code</span></button><button data-part="close-tab"></button></div>
            </div>
            <div class="tab" data-lit="true"><button data-tab="apart"><span data-part="tab-name">Fleet</span></button><button data-part="close-tab"></button></div>
            <button data-part="new-work" class="\(tool) mr-2 ml-2.5 max-w-[calc(2.1875rem+var(--words))] justify-start overflow-hidden"><svg class="size-3.75 shrink-0"></svg><span>Nouveau travail</span></button>
            <button data-part="views" class="\(tool) ml-auto max-w-[calc(2.1875rem+var(--views))] justify-start overflow-hidden"><svg class="size-3.75 shrink-0"></svg><span class="\(words)">Autres vues</span></button>
          </div>
        </nav>
        <button id="find" data-part="find" class="\(tool)"><svg class="size-3.75 shrink-0"></svg><span class="\(words)">Chercher</span></button>
      </div>
      <button id="machines" data-part="machines" class="\(tool)"><svg class="size-3.75 shrink-0"></svg><span class="\(words)">Ce poste</span></button>
    </div>
    <span class="scroller invisible"></span>
  </header>
  <div data-part="split" data-columns class="relative grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)]">
    <div id="main-pane" class="relative flex min-h-0 min-w-0 flex-col [container-type:size]">
      <main class="column scroller min-h-0 min-w-0 flex-1 wrap-anywhere"><div data-part="workspace">
        <section aria-label="Le Chief" class="flex min-h-[calc(100cqh-var(--over,0px))] flex-col">
          <div data-part="transcript">
            <div data-part="room"></div>
            <section data-part="opening">
              <div data-part="head"><h1>Chief</h1></div>
              <section data-part="priority" class="px-(--inset) py-6"><h2>La confiance se donne dans Claude Code.</h2></section>
            </section>
            <p>Fleet</p>
          </div>
          <div data-part="composer" class="foot"><form class="composer-box"><textarea></textarea></form></div>
        </section>
        <section aria-label="Mes PR" hidden><div class="decision-desk" data-interactive="true">Mes PR</div></section>
        <section aria-label="Reviews" hidden><div class="decision-desk" data-interactive="true">Reviews</div></section>
      </div></main>
    </div>
    <div id="side-pane">
      <aside class="absolute inset-0 z-30 flex min-h-0 min-w-0 flex-col wrap-anywhere min-[75rem]:static min-[75rem]:z-auto min-[75rem]:[container-type:size]">
        <div data-part="head" class="gutter"><h2>Agent</h2></div>
        <div data-part="subject" class="column scroller min-h-0 flex-1">
          <div class="flex min-h-full flex-col">
            <p>Agent</p>
            <div class="foot"><button class="composer-box"></button></div>
          </div>
        </div>
      </aside>
    </div>
    <div id="list-pane">
      <aside data-part="moved" class="flex h-full min-w-0 flex-col wrap-anywhere">
        <div data-part="head" class="gutter"><h2>Ce qui a bougé</h2></div>
      </aside>
    </div>
  </div>
</div>
"""

var currentIndex = 0
let config = WKWebViewConfiguration()
config.websiteDataStore = .nonPersistent()
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1280, height: 820), configuration: config)

class LayoutCheck: NSObject, WKNavigationDelegate {
    func runCurrent() {
        if currentIndex >= viewports.count {
            print("LAYOUT_SWIFT_OK")
            exit(0)
        }
        let (_, w, h) = viewports[currentIndex]
        view.frame = NSRect(x: 0, y: 0, width: w, height: h)
        view.loadHTMLString(html, baseURL: nil)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let (label, w, _) = viewports[currentIndex]
        webView.evaluateJavaScript("""
        (() => {
          const main = document.querySelector('main');
          const split = document.querySelector('[data-part=split]');
          const [side, list] = document.querySelectorAll('aside');
          const sections = [...main.querySelectorAll('section[aria-label]')];
          if (sections.length !== 3) throw Error('expected 3 spaces, got ' + sections.length);
          const wide = \(Int(w));
          const root = wide >= 2200 ? 18 : 16;
          const inset = wide >= 1200 ? Math.min(3 * root, Math.max(1.5 * root, wide * 0.032)) : Math.max(1.5 * root, (wide - 37.5 * root) / 2);
          const near = (name, value, expected) => {
            if (Math.abs(value - expected) > 1) throw Error('\(label) ' + name + ' ' + value + ', expected ' + expected);
          };
          const box = (el) => el.getBoundingClientRect();
          const fits = (name, el) => {
            if (el.scrollWidth > el.clientWidth) throw Error('\(label) ' + name + ' scroll ' + el.scrollWidth + '/' + el.clientWidth);
            near(name + ' horizontal bar', el.offsetHeight - el.clientHeight, 0);
          };
          // On one page only what the owner opened shows.
          side.hidden = wide < 1200;
          near('root', parseFloat(getComputedStyle(document.documentElement).fontSize), root);
          if (wide >= 1200) main.querySelector('[data-part=room]').remove();
          for (const active of [0, 1, 0, 2, 0, 1, 2]) {
            sections.forEach((s, i) => s.hidden = i !== active);
            split.toggleAttribute('data-columns', active === 0);
            const name = sections[active].ariaLabel;
            const column = box(main.parentElement).width;
            // What a scroll bar takes. The text gives it the same room with a short page and with a long one.
            const bar = column - main.clientWidth;
            const two = active === 0 && wide >= 1200;
            const three = two && wide >= 2200;
            const part = wide / (three ? 15 : 11);
            const shown = (el) => el.getClientRects().length ? box(el).width : 0;
            near(name + ' column', column, two ? 5 * part : wide);
            near(name + ' second column', shown(side), two ? 6 * part : 0);
            near(name + ' third column', shown(list), three ? 4 * part - 1 : 0);
            // The day starts where its page does, and the tools end at the padding of the bar, the scroll bar under it left
            // out. The place that shows goes down to the line of the bar.
            const header = document.querySelector('header');
            near('day left', box(header.querySelector('[data-part=tab-name]')).left, Math.min(3 * root, Math.max(1.5 * root, wide * 0.032)));
            near('tools right', box(header.querySelector('[data-part=machines]')).right, wide - bar - 0.875 * root);
            near('bar height', box(header).height, 3.5 * root);
            near('tab bottom', box(header.querySelector('[data-lit]')).bottom, 3.5 * root);
            fits(name, main);
            if (active) {
              const desk = box(sections[active].firstElementChild);
              near(name + ' desk left', desk.left, 0);
              near(name + ' desk width', desk.width, wide - bar);
              continue;
            }
            const read = () => {
              const text = box(sections[0].querySelector('p'));
              const [head, foot, area] = [box(main.querySelector('[data-part=head]')), box(main.querySelector('.foot')), box(main)];
              near('text left', text.left, inset);
              near('text width', text.width, column - bar - 2 * inset);
              near('head left', head.left, 0);
              near('head width', head.width, two ? column : column - bar);
              near('head top', head.top, box(main.parentElement).top);
              near('head height', head.height, 3.5 * root);
              near('request top', box(main.querySelector('[data-part=priority]')).top, head.bottom);
              near('field bottom', foot.bottom, area.bottom);
            };
            read();
            if (two) {
              const heads = [side, list].map((pane) => pane.querySelector('[data-part=head]')).filter(shown);
              for (const head of heads) near('other heads', box(head).bottom, box(main.querySelector('[data-part=head]')).bottom);
              fits('second column', side.querySelector('.scroller'));
              near('second text left', box(side.querySelector('p')).left, 5 * part + 1 + inset);
              near('second field bottom', box(side.querySelector('.foot')).bottom, box(main).bottom);
            }
            // The second column hides, then comes back: the insets change with the width. `Split` moves them once more.
            if (two) {
              const first = main.parentElement;
              const parts = [main.querySelector('[data-part=priority]'), main.querySelector('.foot')];
              const settled = (inset) => {
                first.style.setProperty('--inset', 'calc(' + inset + 'px + 1px)');
                void first.offsetHeight;
                first.style.removeProperty('--inset');
                for (const part of parts) near('width in a pinned part', box(part.firstElementChild).width, part.clientWidth - 2 * inset);
              };
              const gone = (on) => {
                main.querySelector('[data-part=workspace]').toggleAttribute('data-gone', side.hidden = on);
                void first.offsetHeight;
              };
              const alone = three ? 11 * part : wide;
              gone(true);
              near('first column alone', box(first).width, alone);
              settled(Math.max(inset, (alone - 60 * root) / 2));
              gone(false);
              settled(inset);
              read();
            }
            const long = sections[0].insertBefore(document.createElement('div'), main.querySelector('.foot'));
            long.style.height = '4000px';
            long.style.flexShrink = 0;
            read();
            if (two) {
              main.scrollTop = 500;
              read();
              main.scrollTop = 0;
            }
            long.remove();
          }
          return true;
        })()
        """) { result, error in
            if let error {
                print(error)
                exit(1)
            }
            guard result as? Bool == true else { exit(1) }
            currentIndex += 1
            self.runCurrent()
        }
    }
}

let check = LayoutCheck()
view.navigationDelegate = check
check.runCurrent()
DispatchQueue.main.asyncAfter(deadline: .now() + 20) { exit(2) }
app.run()
