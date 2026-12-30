package com.tonours.fleet.desktop

import android.content.res.Configuration
import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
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

  /** Back ends here with nothing open. Closing would stop the process, and a quick return with it. */
  override fun finishAfterTransition() {
    moveTaskToBack(true)
  }
}
