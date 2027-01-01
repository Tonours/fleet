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
 * From Android 14 (API 34), forwards a real edge-swipe back gesture to the WebView so the page behind shows under the
 * finger. Hardware BACK keys and 3-button navigation also invoke `handleOnBackStarted(0,0,0)` on API 34+ without ever
 * calling `handleOnBackProgressed`, so nothing is forwarded until the first non-zero progress event arrives.
 */
class Back(
  private val api: Int,
  private val density: () -> Float,
  private val tell: (String, (() -> Unit)?) -> Unit,
  private val goBack: () -> Unit,
) : OnBackPressedCallback(false) {
  private var started = false
  private var dragging = false
  private var startEdge = 1
  private var startY = 0f
  private val predictive get() = api >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

  override fun handleOnBackStarted(backEvent: BackEventCompat) {
    if (!predictive) return
    started = true
    dragging = false
    startEdge = backSide(backEvent.swipeEdge)
    startY = backEvent.touchY / density().coerceAtLeast(1f)
  }

  override fun handleOnBackProgressed(backEvent: BackEventCompat) {
    if (!predictive || !started) return
    if (!dragging && backEvent.progress <= 0f) return
    val y = backEvent.touchY / density().coerceAtLeast(1f)
    val edge = backSide(backEvent.swipeEdge)
    if (!dragging) {
      dragging = true
      tell(backEvent("start", 0f, startEdge, startY), null)
    }
    tell(backEvent("progress", backEvent.progress, edge, y), null)
  }

  override fun handleOnBackCancelled() {
    cancel()
  }

  override fun handleOnBackPressed() {
    started = false
    if (dragging) {
      dragging = false
      // Serialize the commit event before `goBack()` so `popstate` never races ahead of the leaving picture.
      tell(backEvent("commit"), goBack)
    } else {
      goBack()
    }
  }

  /** Ends an in-flight gesture when history empties or the activity pauses. */
  fun cancel() {
    started = false
    if (!dragging) return
    dragging = false
    tell(backEvent("cancel"), null)
  }
}
