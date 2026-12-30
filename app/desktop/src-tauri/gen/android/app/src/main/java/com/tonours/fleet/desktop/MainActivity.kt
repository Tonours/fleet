package com.tonours.fleet.desktop

import android.content.res.Configuration
import android.os.Bundle
import android.view.View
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
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    val covers = covers(version)
    ViewCompat.setOnApplyWindowInsetsListener(findViewById<View>(android.R.id.content)) { content, insets ->
      val room = insets.getInsets(covers)
      content.setPadding(room.left, room.top, room.right, room.bottom)
      insets.inset(room)
    }
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    enableEdgeToEdge()
    window.setBackgroundDrawableResource(R.color.bars)
  }

  /** Back ends here with nothing open. Closing would stop the process, and a quick return with it. */
  override fun finishAfterTransition() {
    moveTaskToBack(true)
  }
}
