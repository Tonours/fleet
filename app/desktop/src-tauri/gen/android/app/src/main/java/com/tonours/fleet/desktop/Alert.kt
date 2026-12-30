package com.tonours.fleet.desktop

private const val SEEN = 500
private const val CLOCK_WENT_BACK_MS = 10 * 60_000L
private val ID = Regex("[0-9a-f]{16}")

/** What a message shows. */
sealed interface Alert {
  /** How many requests wait. Without a ring, it only corrects a notification that is still there. */
  data class Waiting(val count: Int, val rings: Boolean) : Alert {
    val text = if (count == 1) "1 demande t’attend" else "$count demandes t’attendent"
  }

  /** Nothing waits any more, so the notification goes away. */
  data object Over : Alert

  data object Test : Alert
}

/** What the phone remembers of the messages: the time of the last state, and the requests that it has seen. */
data class Known(val at: Long, val ids: List<String>) {
  /**
   * What the phone knows after a message, and what it shows. A message for another pairing than [phone], an older one
   * and one of another shape change nothing. While Fleet is [onScreen], it says itself what waits.
   */
  fun after(message: Map<String, String>, phone: String, onScreen: Boolean): Pair<Known, Alert?> {
    val nothing = this to null
    val at = message["at"]?.toLongOrNull() ?: return nothing
    val isOld = this.at - at in 0..CLOCK_WENT_BACK_MS
    if (message["v"] != "1" || message["phone"] != phone || isOld) return nothing
    if (message["test"] == "1") return this to Alert.Test
    val waiting = splitIds(message["waiting"] ?: return nothing)
    if (!waiting.all(ID::matches)) return nothing
    val alert = when {
      waiting.isEmpty() -> Alert.Over
      onScreen -> null
      else -> Alert.Waiting(waiting.size, rings = !ids.containsAll(waiting))
    }
    return Known(at, (ids - waiting.toSet() + waiting).takeLast(SEEN)) to alert
  }
}

fun splitIds(text: String) = if (text.isEmpty()) emptyList() else text.split(' ')
