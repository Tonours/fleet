package com.tonours.fleet.desktop

import android.content.res.Configuration
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.addCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private lateinit var back: OnBackPressedCallback

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    ViewCompat.setOnApplyWindowInsetsListener(findViewById<View>(android.R.id.content)) { content, insets ->
      val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
      content.setPadding(0, 0, 0, keyboard)
      insets.inset(0, 0, 0, keyboard)
    }
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    enableEdgeToEdge()
  }

  /** Tauri only hears the back button of the first activity, and Android makes another one for a new size of text. */
  override fun onWebViewCreate(webView: WebView) {
    back = onBackPressedDispatcher.addCallback(this, enabled = false) { webView.goBack() }
  }

  override fun onWebViewHistoryChanged(webView: WebView) {
    super.onWebViewHistoryChanged(webView)
    back.isEnabled = webView.canGoBack()
  }

  /** Back ends here with nothing open. Closing would stop the process, and a quick return with it. */
  override fun finishAfterTransition() {
    moveTaskToBack(true)
  }
}
