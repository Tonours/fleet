package com.tonours.fleet.desktop

import org.junit.Assert.assertEquals
import org.junit.Test

class AlertTest {
  private val start = 1_798_646_400_000

  private fun id(number: Int) = "%016x".format(number)

  private fun state(at: Long, vararg ids: Int) =
    mapOf("v" to "1", "phone" to "ph-1", "at" to "$at", "waiting" to ids.joinToString(" ", transform = ::id))

  private fun known(at: Long, vararg ids: Int) = Known(at, ids.map(::id))

  private fun Known.after(message: Map<String, String>, onScreen: Boolean = false) = after(message, "ph-1", onScreen)

  @Test
  fun aNewRequestRingsWithTheNumberOfAllThatWait() {
    val (first, alert) = Known(0, emptyList()).after(state(start, 1))
    assertEquals(known(start, 1) to Alert.Waiting(1, rings = true), first to alert)
    assertEquals(known(start + 1, 1, 2, 3) to Alert.Waiting(3, rings = true), first.after(state(start + 1, 1, 2, 3)))
    assertEquals("1 demande t’attend", Alert.Waiting(1, rings = true).text)
    assertEquals("3 demandes t’attendent", Alert.Waiting(3, rings = true).text)
  }

  @Test
  fun withoutANewRequestTheNumberChangesInSilence() {
    val seen = known(start, 1, 2, 3)
    assertEquals(known(start + 1, 1, 2, 3) to Alert.Waiting(3, rings = false), seen.after(state(start + 1, 1, 2, 3)))
    assertEquals(known(start + 1, 1, 2, 3) to Alert.Waiting(2, rings = false), seen.after(state(start + 1, 2, 3)))
    assertEquals(known(start + 1, 1, 2, 3) to Alert.Over, seen.after(state(start + 1)))
  }

  @Test
  fun aRequestThatComesBackDoesNotRingAgain() {
    val numbers = IntArray(500) { it }
    val seen = known(start, *numbers)
    val (after, _) = seen.after(state(start + 1, 0, 1000))
    assertEquals(500, after.ids.size)
    assertEquals(Alert.Waiting(3, rings = false), after.after(state(start + 2, 0, 2, 1000)).second)
    assertEquals(Alert.Waiting(1, rings = true), after.after(state(start + 2, 1)).second)
  }

  @Test
  fun anOlderStateChangesNothingUntilTheClockWentBack() {
    val seen = known(start, 1)
    for (late in listOf(0L, 1L, 600_000L)) assertEquals(seen to null, seen.after(state(start - late, 1, 2)))
    val early = start - 600_001
    assertEquals(known(early, 1, 2) to Alert.Waiting(2, rings = true), seen.after(state(early, 1, 2)))
  }

  @Test
  fun aMessageOfAnotherPairingOrShapeChangesNothing() {
    val seen = known(start, 1)
    val good = state(start + 1, 1, 2)
    val others = listOf(
      good + ("phone" to "ph-0"),
      good - "phone",
      good + ("v" to "2"),
      good - "v",
      good + ("at" to "soon"),
      good - "at",
      good - "waiting",
      good + ("waiting" to "1 2"),
      good + ("waiting" to " " + id(2)),
      good + ("waiting" to "Réponds à la question"),
      good - "waiting" + ("test" to "2"),
      emptyMap(),
    )
    for (other in others) assertEquals("$other", seen to null, seen.after(other))
  }

  @Test
  fun aTestRingsAndIsNoRequest() {
    val seen = known(start, 1)
    val test = state(start + 1) - "waiting" + ("test" to "1")
    for (onScreen in listOf(false, true)) assertEquals(seen to Alert.Test, seen.after(test, onScreen))
    assertEquals(seen to null, seen.after(test + ("phone" to "ph-0")))
  }

  @Test
  fun onTheScreenTheRequestsCountAsSeen() {
    val seen = known(start, 1)
    val (after, alert) = seen.after(state(start + 1, 1, 2), onScreen = true)
    assertEquals(known(start + 1, 1, 2) to null, after to alert)
    assertEquals(Alert.Waiting(2, rings = false), after.after(state(start + 2, 1, 2)).second)
    assertEquals(Alert.Over, seen.after(state(start + 1), onScreen = true).second)
  }
}
