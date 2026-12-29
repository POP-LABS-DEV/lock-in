package dev.lockin.enforcer.link

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LinkTrampolineTest {
    @Test
    fun trampolineOffDoesNotIntercept() {
        val opened = mutableListOf<String>()
        val picked = mutableListOf<List<String>>()
        trampoline(opened, picked).apply(decodeLinkHandoff("pass 0", URL), SELF)
        assertTrue(opened.isEmpty())
        assertTrue(picked.isEmpty())
    }

    @Test
    fun fixedAllowedBrowserIsNamed() {
        val opened = mutableListOf<String>()
        val picked = mutableListOf<List<String>>()
        trampoline(opened, picked).apply(decodeLinkHandoff("open 0 $FIREFOX", URL), SELF)
        assertEquals(listOf(FIREFOX), opened)
        assertTrue(picked.isEmpty())
    }

    @Test
    fun askNamesThePicker() {
        val opened = mutableListOf<String>()
        val picked = mutableListOf<List<String>>()
        trampoline(opened, picked).apply(decodeLinkHandoff("picker 0 $FIREFOX", URL), SELF)
        assertTrue(opened.isEmpty())
        assertEquals(listOf(listOf(FIREFOX)), picked)
    }

    @Test
    fun browserTheFlowDoesNotAllowIsNotChosen() {
        val opened = mutableListOf<String>()
        val picked = mutableListOf<List<String>>()
        trampoline(opened, picked).apply(decodeLinkHandoff("picker 0 $FIREFOX", URL), SELF)
        assertFalse(opened.contains(CHROME))
        assertEquals(listOf(listOf(FIREFOX)), picked)
    }

    private fun trampoline(
        opened: MutableList<String>,
        picked: MutableList<List<String>>,
    ) = LinkTrampoline(
        openBrowser = { appId, _ -> opened.add(appId) },
        showPicker = { _, allowed, _ -> picked.add(allowed) },
    )

    private companion object {
        const val URL = "https://example.com/a"
        const val FIREFOX = "org.mozilla.firefox"
        const val CHROME = "com.android.chrome"
        const val SELF = "chrisalexanderpop.lockin.app"
    }
}
