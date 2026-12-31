package com.tonours.fleet.desktop

import org.junit.Assert.assertEquals
import org.junit.Test

class KeyboardTest {
  @Test
  fun aPageIsLaidOutOnceAroundTheWayOfItsKeyboard() {
    assertEquals("one that comes finds it whole", 0, roomUnder(0, 900, moves = true))
    assertEquals("and leaves it less once it stands", 900, roomUnder(0, 900, moves = false))
    assertEquals("one that goes leaves it whole at once", 0, roomUnder(900, 0, moves = true))
    assertEquals("a page between the bars goes back between them", 63, roomUnder(900, 63, moves = true))
  }

  @Test
  fun aFingerTellsBothThePresentHeightAndTheEndOfItsWay() {
    assertEquals(
      "dispatchEvent(new CustomEvent('fleet:keyboard',{detail:{from:780.0,to:600.0,time:0,since:123,curve:[0,1],held:456.0}}))",
      tells(780f, 600f, 0, 123, 456f) { it },
    )
  }

  @Test
  fun thePageIsToldTheWholeWayBeforeItBegins() {
    val curve = List(24) { "0.0" } + "1.0"
    val way = "from:844.0,to:544.5,time:285,since:1767225600000,curve:[${curve.joinToString(",")}]"
    assertEquals(
      "dispatchEvent(new CustomEvent('fleet:keyboard',{detail:{$way}}))",
      tells(844f, 544.5f, 285, 1767225600000) { if (it < 1f) 0f else 1f },
    )
  }
}
