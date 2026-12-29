package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UrlBarsTest {
    @Test
    fun resourceNamesMatchWholeAndJellyStaysOnItsOwnField() {
        assertTrue(UrlBars.matches("com.android.chrome:id/url_bar"))
        assertFalse(UrlBars.matches("com.android.chrome:id/url_bar_wrapper"))
        assertTrue(UrlBars.matches("com.duckduckgo.mobile.android:id/omnibarTextInputBottom"))
        assertFalse(UrlBars.matches("com.duckduckgo.mobile.android:id/omnibarTextInputClickCatcher"))
        assertTrue(UrlBars.matches("org.lineageos.jelly:id/autoCompleteTextView"))
        assertFalse(UrlBars.matches("com.example.app:id/autoCompleteTextView"))
        assertFalse(UrlBars.matches("org.lineageos.jelly:id/search_bar"))
        assertEquals(
            listOf("org.lineageos.jelly:id/autoCompleteTextView"),
            UrlBars.viewIdsFor("org.lineageos.jelly"),
        )
        assertEquals(
            listOf("com.brave.browser:id/url_bar"),
            UrlBars.viewIdsFor("com.brave.browser"),
        )
        assertEquals(null, UrlBars.viewIdsFor("com.opera.touch"))
    }
}
