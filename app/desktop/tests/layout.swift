// Run after npm run build on macOS with swift tests/layout.swift.
// The system WKWebView can retain a descendant's padding after :has() stops
// matching, even when Playwright's bundled WebKit recomputes it correctly.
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

let html = """
<!doctype html><style>\(styles)</style>
<div id="app" class="flex h-screen flex-col">
  <div class="column" data-part="status">OK</div>
  <div data-part="split" class="relative flex min-h-0 flex-1"><div class="@container flex min-w-0 flex-1 flex-col">
  <main class="column min-h-0 min-w-0 flex-1 overflow-y-auto"><div data-part="workspace">
    <section aria-label="Fleet"><div>Fleet</div></section>
    <section aria-label="Mes PR" hidden><div class="decision-desk" data-interactive="true">Mes PR</div></section>
    <section aria-label="Reviews" hidden><div class="decision-desk" data-interactive="true">Reviews</div></section>
  </div></main>
  </div><div id="side-pane" class="contents"></div></div>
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
        let isWide = w >= 1024
        webView.evaluateJavaScript("""
        (() => {
          const main = document.querySelector('main');
          const status = document.querySelector('[data-part=status]');
          const sections = [...main.querySelectorAll('section')];
          if (sections.length !== 3) throw Error('expected 3 spaces, got ' + sections.length);
          const isWide = \(isWide ? "true" : "false");
          for (const active of [0, 1, 0, 2, 0, 1, 2]) {
            sections.forEach((s, i) => s.hidden = i !== active);
            const section = sections[active];
            const width = section.clientWidth;
            const max = active === 0 ? (isWide ? 810 : \(Int(w))) : (isWide ? 710 : \(Int(w)));
            const min = isWide ? (active === 0 ? 700 : 650) : 650;
            if (width < min || width > max || main.scrollWidth > main.clientWidth) {
              throw Error('\(label) ' + section.ariaLabel + ' width ' + width + ' (min ' + min + ', max ' + max + '), scroll ' + main.scrollWidth + '/' + main.clientWidth);
            }
            const desk = section.querySelector('.decision-desk');
            if (desk && isWide) {
              const deskWidth = desk.clientWidth;
              if (deskWidth < \(Int(w)) - 32 || deskWidth > \(Int(w))) {
                throw Error('\(label) ' + section.ariaLabel + ' desk width ' + deskWidth + ' (expected ' + \(Int(w)) + ')');
              }
            }
            if (isWide && getComputedStyle(status).order !== '1') {
              throw Error('\(label) status order ' + getComputedStyle(status).order);
            }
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
