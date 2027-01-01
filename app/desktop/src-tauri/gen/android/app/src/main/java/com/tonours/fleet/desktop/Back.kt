package com.tonours.fleet.desktop

import android.os.Build
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback

/** Which side the page moves towards: right from the left edge, left from the right edge. */
fun backSide(swipeEdge: Int) = if (swipeEdge == BackEventCompat.EDGE_RIGHT) -1 else 1

/** Tells the page where the back gesture stands, in its own pixels (`leaving.ts`). */
fun backEvent(phase: String, progress: Float? = null, edge: Int? = null, y: Float? = null): String {
  val body = buildList {
    add("phase:'$phase'")
    if (progress != null) add("progress:$progress")
    if (edge != null) add("edge:$edge")
    if (y != null) add("y:$y")
  }.joinToString(",")
  return "dispatchEvent(new CustomEvent('fleet:back',{detail:{$body}}))"
}

/**
 * From Android 14 (API 34), forwards the predictive back gesture to the WebView so the page behind shows under the
 * finger. Before API 34, and for non-predictive presses, only calls `goBack()`.
 */
class Back(
  private val api: Int,
  private val density: () -> Float,
  private val tell: (String, (() -> Unit)?) -> Unit,
  private val goBack: () -> Unit,
) : OnBackPressedCallback(false) {
  private var started = false
  private val predictive get() = api >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

  override fun handleOnBackStarted(backEvent: BackEventCompat) {
    if (!predictive) return
    started = true
    tell(backEvent("start", backEvent.progress, backSide(backEvent.swipeEdge), backEvent.touchY / density().coerceAtLeast(1f)), null)
  }

  override fun handleOnBackProgressed(backEvent: BackEventCompat) {
    if (!predictive || !started) return
    tell(backEvent("progress", backEvent.progress, backSide(backEvent.swipeEdge), backEvent.touchY / density().coerceAtLeast(1f)), null)
  }

  override fun handleOnBackCancelled() {
    cancel()
  }

  override fun handleOnBackPressed() {
    if (started) {
      started = false
      // Serialize the commit event before `goBack()` so `popstate` never races ahead of the leaving picture.
      tell(backEvent("commit"), goBack)
    } else {
      goBack()
    }
  }

  /** Ends an in-flight gesture when history empties or the activity pauses. */
  fun cancel() {
    if (!started) return
    started = false
    tell(backEvent("cancel"), null)
  }
}
