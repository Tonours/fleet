package com.tonours.fleet.desktop

import androidx.activity.BackEventCompat
import org.junit.Assert.assertEquals
import org.junit.Test

class BackTest {
  @Test
  fun edgeMapsToDirectionOfTravel() {
    assertEquals(1, backSide(BackEventCompat.EDGE_LEFT))
    assertEquals(-1, backSide(BackEventCompat.EDGE_RIGHT))
  }

  @Test
  fun formatsEventsForTheWebView() {
    assertEquals(
      "dispatchEvent(new CustomEvent('fleet:back',{detail:{phase:'start',progress:0.0,edge:1,y:240.0}}))",
      backEvent("start", 0f, 1, 240f),
    )
    assertEquals(
      "dispatchEvent(new CustomEvent('fleet:back',{detail:{phase:'progress',progress:0.5,edge:-1,y:250.0}}))",
      backEvent("progress", 0.5f, -1, 250f),
    )
    assertEquals(
      "dispatchEvent(new CustomEvent('fleet:back',{detail:{phase:'cancel'}}))",
      backEvent("cancel"),
    )
    assertEquals(
      "dispatchEvent(new CustomEvent('fleet:back',{detail:{phase:'commit'}}))",
      backEvent("commit"),
    )
  }

  @Test
  fun beforeApi34NothingIsForwardedAndOnlyGoBackRuns() {
    val calls = mutableListOf<String>()
    val back = Back(
      api = 33,
      density = { 2f },
      tell = { script, done ->
        calls.add("tell:$script")
        done?.invoke()
      },
      goBack = { calls.add("goBack") },
    )
    back.handleOnBackStarted(BackEventCompat(0f, 400f, 0f, BackEventCompat.EDGE_LEFT))
    back.handleOnBackProgressed(BackEventCompat(50f, 420f, 0.5f, BackEventCompat.EDGE_LEFT))
    back.handleOnBackPressed()
    assertEquals(listOf("goBack"), calls)
  }

  @Test
  fun backKeyAndThreeButtonNavOnApi34ForwardNothingAndOnlyGoBack() {
    val calls = mutableListOf<String>()
    val back = Back(
      api = 34,
      density = { 2f },
      tell = { script, done ->
        calls.add(script)
        done?.invoke()
      },
      goBack = { calls.add("goBack") },
    )
    // Android 14+ NativePreImeInputStage sends onBackStarted(0,0,0) on key down, then onBackInvoked on key up.
    back.handleOnBackStarted(BackEventCompat(0f, 0f, 0f, BackEventCompat.EDGE_LEFT))
    back.handleOnBackPressed()
    assertEquals(listOf("goBack"), calls)

    // Cancelled key press emits nothing either.
    calls.clear()
    back.handleOnBackStarted(BackEventCompat(0f, 0f, 0f, BackEventCompat.EDGE_LEFT))
    back.handleOnBackCancelled()
    assertEquals(emptyList<String>(), calls)
  }

  @Test
  fun fromApi34SwipeCancelDoesNotGoBackAndSwipeCommitRunsBeforeGoBack() {
    val calls = mutableListOf<String>()
    val back = Back(
      api = 34,
      density = { 2f },
      tell = { script, done ->
        calls.add(script)
        done?.invoke()
      },
      goBack = { calls.add("goBack") },
    )
    back.handleOnBackStarted(BackEventCompat(0f, 400f, 0f, BackEventCompat.EDGE_LEFT))
    back.handleOnBackProgressed(BackEventCompat(50f, 420f, 0.5f, BackEventCompat.EDGE_LEFT))
    back.handleOnBackCancelled()
    assertEquals(
      listOf(
        backEvent("start", 0f, 1, 200f),
        backEvent("progress", 0.5f, 1, 210f),
        backEvent("cancel"),
      ),
      calls,
    )

    calls.clear()
    back.handleOnBackStarted(BackEventCompat(0f, 300f, 0f, BackEventCompat.EDGE_RIGHT))
    back.handleOnBackProgressed(BackEventCompat(80f, 310f, 0.4f, BackEventCompat.EDGE_RIGHT))
    back.handleOnBackPressed()
    assertEquals(
      listOf(
        backEvent("start", 0f, -1, 150f),
        backEvent("progress", 0.4f, -1, 155f),
        backEvent("commit"),
        "goBack",
      ),
      calls,
    )
  }
}
