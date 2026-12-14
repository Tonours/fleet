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
let config = WKWebViewConfiguration()
config.websiteDataStore = .nonPersistent()
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 2560, height: 1382), configuration: config)

class LayoutCheck: NSObject, WKNavigationDelegate {
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.evaluateJavaScript("""
        (() => {
          const main = document.querySelector('main');
          const status = document.querySelector('[data-part=status]');
          const sections = [...main.querySelectorAll('section')];
          for (const active of [0, 1, 0, 2, 3, 4]) {
            sections.forEach((s, i) => s.hidden = i !== active);
            const width = sections[active].clientWidth;
            const max = active === 1 ? 2560 : active === 4 ? 1152 : 710;
            if (width < 650 || width > max || main.scrollWidth > main.clientWidth ||
                getComputedStyle(status).order !== '1') {
              throw Error(sections[active].ariaLabel + ' width ' + width + ', scroll ' + main.scrollWidth + ', order ' + getComputedStyle(status).order);
            }
          }
          return true;
        })()
        """) { result, error in
            if let error { print(error) }
            exit(result as? Bool == true ? 0 : 1)
        }
    }
}

let check = LayoutCheck()
view.navigationDelegate = check
view.loadHTMLString("""
<!doctype html><style>\(styles)</style>
<div id="app" class="flex h-screen flex-col">
  <div class="column" data-part="status">OK</div>
  <main class="column overflow-y-auto"><div data-part="workspace">
    <section aria-label="Fil"><div class="decision-desk" data-interactive="true">Fil</div></section>
    <section aria-label="Avec Fleet" data-directory="true" hidden><div class="mission-rail">Missions</div><div>Avec Fleet</div></section>
    <section aria-label="Flotte" hidden>Flotte</section>
    <section aria-label="Mes PR" hidden><div class="decision-desk" data-interactive="true">Mes PR</div></section>
    <section aria-label="Reviews" hidden><h1 data-reviews-wide>Reviews</h1></section>
  </div></main>
</div>
""", baseURL: nil)
DispatchQueue.main.asyncAfter(deadline: .now() + 15) { exit(2) }
app.run()
