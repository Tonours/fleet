package com.tonours.fleet.desktop

import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat.Type

/** The first WebView that always tells its page where the bars of Android are. */
private const val TELLS_THE_BARS = 144

/** What covers the page in this version of the WebView, without the page being told. */
fun covers(webView: String): Int {
  val told = (webView.substringBefore('.').toIntOrNull() ?: 0) >= TELLS_THE_BARS
  return if (told) Type.ime() else Type.ime() or Type.systemBars() or Type.displayCutout()
}

class MainActivity : TauriActivity() {
  private lateinit var back: Back
  private lateinit var page: WebView

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    val content = findViewById<View>(android.R.id.content)
    val keyboard = Keyboard(content, covers(version)) { said -> if (::page.isInitialized) page.evaluateJavascript(said, null) }
    ViewCompat.setOnApplyWindowInsetsListener(content, keyboard)
    ViewCompat.setWindowInsetsAnimationCallback(content, keyboard)
  }

  override fun onResume() {
    super.onResume()
    Alerts.opened(this)
  }

  /** The window pauses at once, and Android stops it a second later. A request in between would never ring. */
  override fun onPause() {
    super.onPause()
    if (::back.isInitialized) back.cancel()
    Alerts.left()
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    enableEdgeToEdge()
    window.setBackgroundDrawableResource(R.color.bars)
  }

  /** What waits is on the day. Fleet starts there by itself: only an app that was left on another page has to be told. */
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (intent.action == TAPPED && ::page.isInitialized) page.evaluateJavascript("dispatchEvent(new Event('fleet:day'))", null)
  }

  /** Tauri only hears the back button of the first activity, and Android makes another one for a new size of text. */
  override fun onWebViewCreate(webView: WebView) {
    page = webView
    back = Back(
      Build.VERSION.SDK_INT,
      { resources.displayMetrics.density },
      { script, done ->
        if (done != null) webView.evaluateJavascript(script) { done() }
        else webView.evaluateJavascript(script, null)
      },
      { webView.goBack() },
    )
    onBackPressedDispatcher.addCallback(this, back)
  }

  override fun onWebViewHistoryChanged(webView: WebView) {
    super.onWebViewHistoryChanged(webView)
    val can = webView.canGoBack()
    if (!can) back.cancel()
    back.isEnabled = can
  }

  /** Back ends here with nothing open. Closing would stop the process, and a quick return with it. */
  override fun finishAfterTransition() {
    moveTaskToBack(true)
  }
}
