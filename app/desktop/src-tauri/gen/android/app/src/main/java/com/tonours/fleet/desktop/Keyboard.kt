package com.tonours.fleet.desktop

import android.provider.Settings
import android.view.View
import androidx.core.graphics.Insets
import androidx.core.view.OnApplyWindowInsetsListener
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsCompat.Type

/** In how many steps the page is told the curve of the keyboard. */
private const val STEPS = 24

/** How long after its time a way is over even if nobody said so, in milliseconds. */
private const val LATE = 200L

/** The room under the page: while the keyboard moves, the page is as high as at the end of its way where it covers least. */
fun roomUnder(now: Int, next: Int, moves: Boolean) = if (moves) minOf(now, next) else next

/**
 * Tells the page where the top of the keyboard goes: from one height to another, counted from the top of the page in its
 * own pixels, in how many milliseconds, since when, and on which curve.
 */
fun tells(from: Float, to: Float, time: Long, since: Long, held: Float? = null, curve: (Float) -> Float): String {
  val target = held?.let { ",held:$it" } ?: ""
  val steps = if (held != null) "0,1" else (0..STEPS).joinToString(",") { "${curve(it / STEPS.toFloat())}" }
  return "dispatchEvent(new CustomEvent('fleet:keyboard',{detail:{from:$from,to:$to,time:$time,since:$since,curve:[$steps]$target}}))"
}

/**
 * The keyboard comes over the page, which hears of it before anything moves and goes with it by itself
 * (`softKeyboard.ts`). The page is laid out once: when the keyboard stands, or as it leaves.
 */
class Keyboard(private val content: View, private val covers: Int, private val tell: (String) -> Unit) :
  WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_STOP), OnApplyWindowInsetsListener {
  /** The way that it is on. */
  private var way: WindowInsetsAnimationCompat? = null

  /** What the page was last told that it covers, from the bottom of the window. */
  private var high = 0
  private var target = 0

  /** Android 11 says nothing of a way that is given up before it starts. */
  private val over = Runnable { stands() }

  /** A finger that goes back leads it by hand: Android then gives neither its time nor its curve, only where it is. */
  private val WindowInsetsAnimationCompat.held get() = durationMillis < 0 || interpolator == null

  /** The owner can have all that moves on their phone go faster, slower or not at all. */
  private val WindowInsetsAnimationCompat.time: Long
    get() = (durationMillis * Settings.Global.getFloat(content.context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f)).toLong()

  override fun onPrepare(animation: WindowInsetsAnimationCompat) {
    if (animation.typeMask and Type.ime() == 0) return
    way = animation
    waitFor(animation)
  }

  override fun onApplyWindowInsets(view: View, insets: WindowInsetsCompat): WindowInsetsCompat {
    val next = insets.getInsets(covers)
    val room = Insets.of(next.left, next.top, next.right, roomUnder(view.paddingBottom, next.bottom, way != null))
    val way = way
    target = next.bottom
    if (way?.held == true) goes(high, way)
    else if (next.bottom != high && (way != null || room.bottom == view.paddingBottom)) goes(next.bottom, way)
    else high = next.bottom
    view.setPadding(room.left, room.top, room.right, room.bottom)
    /** A WebView that hears of a keyboard makes its own room for it. */
    val rest = if (room == next) insets else WindowInsetsCompat.Builder(insets).setInsets(Type.ime(), Insets.NONE).build()
    return rest.inset(room)
  }

  override fun onStart(animation: WindowInsetsAnimationCompat, bounds: WindowInsetsAnimationCompat.BoundsCompat): WindowInsetsAnimationCompat.BoundsCompat {
    if (animation === way) waitFor(animation)
    return bounds
  }

  override fun onProgress(insets: WindowInsetsCompat, running: List<WindowInsetsAnimationCompat>): WindowInsetsCompat {
    if (way?.held == true) goes(insets.getInsets(covers).bottom, way)
    return insets
  }

  override fun onEnd(animation: WindowInsetsAnimationCompat) {
    if (animation === way) stands()
  }

  private fun goes(to: Int, way: WindowInsetsAnimationCompat?) {
    val from = high
    high = to
    val top = { covered: Int -> (content.height - content.paddingTop - covered) / content.resources.displayMetrics.density }
    val curve = way?.takeUnless { it.held }
    val held = if (way?.held == true) top(target) else null
    tell(tells(top(from), top(to), curve?.time ?: 0, System.currentTimeMillis(), held) { curve?.interpolator?.getInterpolation(it) ?: it })
  }

  private fun waitFor(way: WindowInsetsAnimationCompat) {
    content.removeCallbacks(over)
    if (!way.held) content.postDelayed(over, way.time + LATE)
  }

  private fun stands() {
    content.removeCallbacks(over)
    if (way?.held == true) goes(high, null)
    way = null
    ViewCompat.requestApplyInsets(content)
  }
}
