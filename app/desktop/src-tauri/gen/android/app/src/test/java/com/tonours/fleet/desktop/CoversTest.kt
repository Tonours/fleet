package com.tonours.fleet.desktop

import androidx.core.view.WindowInsetsCompat.Type
import org.junit.Assert.assertEquals
import org.junit.Test

class CoversTest {
  @Test
  fun aPageThatIsNotToldWhereTheBarsAreStaysBetweenThem() {
    assertEquals(Type.ime(), covers("145.0.7632.218"))
    assertEquals(Type.ime(), covers("144.0.7559.0"))
    val all = Type.ime() or Type.systemBars() or Type.displayCutout()
    for (old in listOf("143.0.7499.192", "83.0.4103.106", "")) assertEquals(all, covers(old))
  }
}
