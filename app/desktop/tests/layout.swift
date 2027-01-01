// Run after npm run build on macOS with swift tests/layout.swift.
// The system WKWebView can retain a descendant's padding after the Chief's
// pane changes width, even when Playwright's bundled WebKit recomputes it.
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
    ("stacked-800", 800, 720),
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
          <div class="tab" data-line="true" data-lit="true"><button data-tab="day"><span data-part="tab-name">Aujourd’hui</span><span data-part="tab-word" class="fact">1 pour toi</span></button></div>
          <div data-part="hands" style="--n: 2; --beside: 1">
            <div data-part="tabs">
              <div class="tab" data-marked="true"><button data-tab="work"><svg class="size-4.5 shrink-0"></svg><span data-part="tab-name">Thème sombre</span><span data-part="tab-word" class="fact">Écrit le code</span></button><button data-part="close-tab"></button></div>
            </div>
            <div class="tab"><button data-tab="work"><span data-part="tab-name">Usine</span></button><button data-part="close-tab"></button></div>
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
  <div data-part="split" class="relative grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)]">
    <div id="main-pane" class="relative flex min-h-0 min-w-0 flex-col [container-type:size]">
      <main class="column scroller min-h-0 min-w-0 flex-1 wrap-anywhere"><div data-part="workspace" data-day data-chief>
        <section aria-label="Le Chief" class="flex min-h-[calc(100cqh-var(--over,0px))] flex-col">
          <div data-part="transcript">
            <section data-part="opening">
              <div data-part="head"><h1>Le Chief</h1></div>
            </section>
            <article><p>Le suivi des ordres.</p></article>
          </div>
          <div data-part="composer" class="foot"><form class="composer-box"><textarea></textarea></form></div>
        </section>
        <section data-pull-space="personal" aria-label="Ta PR" hidden><div data-part="sheet" class="scroller h-full min-w-0 wrap-anywhere">Ta PR</div></section>
        <section data-pull-space="reviews" aria-label="Relecture" hidden><div data-part="sheet" class="scroller h-full min-w-0 wrap-anywhere">Relecture</div></section>
      </div></main>
    </div>
    <div id="side-pane"></div>
    <div id="factory-pane"></div>
    <div id="day-pane">
      <section data-part="day" class="column scroller"><h2>Aujourd’hui</h2><p>La confiance se donne dans Claude Code.</p></section>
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
          const pane = document.querySelector('#main-pane');
          const dayPane = document.querySelector('#day-pane');
          const day = dayPane.querySelector('[data-part=day]');
          const workspace = main.querySelector('[data-part=workspace]');
          const sections = [...main.querySelectorAll('section[aria-label]')];
          if (sections.length !== 3) throw Error('expected 3 spaces, got ' + sections.length);
          const wide = \(Int(w));
          const root = wide >= 2200 ? 18 : 16;
          const inset = Math.min(3 * root, Math.max(1.5 * root, wide * 0.032));
          // Media-query rems use the browser's initial font size, unlike declaration values.
          const beside = wide >= 900;
          const chiefWidth = wide >= 1200
            ? Math.min(34 * root, Math.max(24 * root, wide * 0.26))
            : Math.min(24 * root, Math.max(18.75 * root, 7 * root + wide * 0.2));
          const near = (name, value, expected) => {
            if (Math.abs(value - expected) > 1) throw Error('\(label) ' + name + ' ' + value + ', expected ' + expected);
          };
          const box = (el) => el.getBoundingClientRect();
          const fits = (name, el) => {
            if (el.scrollWidth > el.clientWidth) throw Error('\(label) ' + name + ' scroll ' + el.scrollWidth + '/' + el.clientWidth);
            near(name + ' horizontal bar', el.offsetHeight - el.clientHeight, 0);
          };
          near('root', parseFloat(getComputedStyle(document.documentElement).fontSize), root);
          const header = document.querySelector('#app > header');
          const bar = header.querySelector('#bar');
          near('day left', box(header.querySelector('[data-part=tab-name]')).left, inset);
          near('tools right', box(header.querySelector('[data-part=machines]')).right, box(bar).right - 0.875 * root);
          near('bar height', box(header).height, 3.5 * root);
          near('tab bottom', box(header.querySelector('[data-lit]')).bottom, 3.5 * root);

          function open(active, chief = true, exchange = false) {
            const onDay = active === 0;
            workspace.toggleAttribute('data-day', onDay);
            workspace.toggleAttribute('data-chief', chief);
            workspace.toggleAttribute('data-exchange', exchange);
            workspace.toggleAttribute('data-personal-sheet', active === 1 || active === 2);
            sections.forEach((section, index) => section.hidden = index !== active);
            // Repeat Split's inset update after the selector and column width change.
            void pane.offsetWidth;
            pane.style.setProperty('--inset', 'calc(' + getComputedStyle(main).paddingLeft + ' + 1px)');
            void pane.offsetHeight;
            pane.style.removeProperty('--inset');
          }

          const foot = main.querySelector('.foot');
          const head = main.querySelector('[data-part=head]');
          const transcript = main.querySelector('[data-part=transcript]');
          function readsChief(expectedInset, conversation) {
            fits('Chief', main);
            near('Chief inset', parseFloat(getComputedStyle(main).paddingLeft), expectedInset);
            near('field left', box(foot.firstElementChild).left, box(main).left + expectedInset);
            near('field width', box(foot.firstElementChild).width, foot.clientWidth - 2 * expectedInset);
            near('field bottom', box(foot).bottom, box(pane).bottom);
            if (conversation) {
              const text = box(transcript.querySelector('p'));
              near('text left', text.left, box(main).left + expectedInset);
              near('text width', text.width, main.clientWidth - 2 * expectedInset);
              near('head top', box(head).top, box(pane).top);
              near('head height', box(head).height, 3.5 * root);
              near('head title inset', box(head.firstElementChild).left - box(head).left, expectedInset);
            } else {
              near('transcript in the strip', box(transcript).height, 0);
            }
          }

          for (const active of [0, 1, 0, 2, 0, 1, 2]) {
            open(active);
            if (active !== 0) {
              near('day off the desk', box(dayPane).width, 0);
              const desk = box(sections[active].firstElementChild);
              near('desk column', box(pane).width, wide);
              near('desk left', desk.left, 0);
              near('desk width', desk.width, main.clientWidth);
              fits(sections[active].ariaLabel, main);
              continue;
            }
            near('day left', box(dayPane).left, 0);
            near('day width', box(dayPane).width, beside ? wide - chiefWidth : wide);
            fits('day', day);
            near('Chief column', box(pane).width, beside ? chiefWidth : wide);
            if (beside) near('Chief starts beside day', box(pane).left, box(dayPane).right);
            else near('Chief strip starts below day', box(pane).top, box(dayPane).bottom);
            const chiefInset = beside ? (wide >= 1200 ? 1.5 : 1.25) * root : inset;
            readsChief(chiefInset, beside);

            open(0, false);
            near('day width without Chief', box(dayPane).width, wide);
            near('Chief without dialogue', box(pane).width, 0);
            open(0);
            near('Chief column restored', box(pane).width, beside ? chiefWidth : wide);
            readsChief(chiefInset, beside);

            if (!beside) {
              open(0, true, true);
              if (getComputedStyle(dayPane).visibility !== 'hidden') throw Error('\(label) day is visible behind the exchange');
              near('exchange height', box(pane).height, box(split).height);
              readsChief(inset, true);
            }
            const long = transcript.appendChild(document.createElement('article'));
            long.style.height = '4000px';
            readsChief(chiefInset, true);
            main.scrollTop = 500;
            readsChief(chiefInset, true);
            main.scrollTop = 0;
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
