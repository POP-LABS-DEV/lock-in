package dev.lockin.enforcer

import dev.lockin.proto.settings.v1.BlockScreenAppearance
import dev.lockin.proto.settings.v1.BlockScreenStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BlockCoverTest {
    @Test
    fun askSetsTheFlagAndDoesNotHide() {
        val actions = actions()
        actions.askForPass()
        assertTrue(actions.revealAsk)
        assertEquals(0, actions.hides)
    }

    @Test
    fun mainActivityPlusTheFlagHidesOnce() {
        val actions = actions()
        actions.askForPass()
        assertTrue(actions.hideForAsk(ASK_ACTIVITY))
        assertFalse(actions.revealAsk)
        assertFalse(actions.hideForAsk(ASK_ACTIVITY))
        assertEquals(0, actions.hides)
    }

    @Test
    fun qualifiedMainActivityPlusTheFlagHidesOnce() {
        val actions = actions()
        actions.askForPass()
        assertTrue(actions.hideForAsk("chrisalexanderpop.lockin.app.MainActivity"))
        assertFalse(actions.revealAsk)
        assertFalse(actions.hideForAsk("chrisalexanderpop.lockin.app.MainActivity"))
    }

    @Test
    fun ourPackageWithoutTheFlagDoesNotHide() {
        val actions = actions()
        assertFalse(actions.hideForAsk(ASK_ACTIVITY))
        assertFalse(actions.hideForAsk("chrisalexanderpop.lockin.app.OtherActivity"))
    }

    @Test
    fun aNullOrNonActivityClassDoesNotHide() {
        val actions = actions()
        actions.askForPass()
        assertFalse(actions.hideForAsk(null))
        assertFalse(actions.hideForAsk(""))
        assertFalse(actions.hideForAsk("android.widget.FrameLayout"))
        assertTrue(actions.revealAsk)
    }

    @Test
    fun backAndLaunchDoNotHide() {
        val actions = actions()
        actions.goBack()
        actions.openMeant("com.example.books")
        assertEquals(listOf("back", "launch:com.example.books"), actions.calls)
        assertEquals(0, actions.hides)
    }

    @Test
    fun leaveToHomeHidesThenOpensHome() {
        val actions = actions()
        actions.leaveToHome()
        assertEquals(1, actions.hides)
        assertEquals(listOf("home"), actions.calls)
    }

    @Test
    fun askClearsTheFlagWhenStartThrows() {
        val actions = actions(askThrows = true)
        actions.askForPass()
        assertFalse(actions.revealAsk)
        assertEquals(0, actions.hides)
    }

    @Test
    fun continueHidesWhenTheFreshVerdictIsNotABlock() {
        val actions = actions(block = false, foreground = "com.instagram.android")
        actions.continueMoment()
        assertEquals(1, actions.hides)
        assertTrue(actions.coverSuppressed("com.instagram.android"))
        actions.noteForeground("com.android.chrome")
        assertFalse(actions.coverSuppressed("com.instagram.android"))
    }

    @Test
    fun continueDoesNotHideWhenTheFreshVerdictIsABlock() {
        val actions = actions(block = true)
        actions.continueMoment()
        assertEquals(0, actions.hides)
        assertFalse(actions.coverSuppressed("com.instagram.android"))
    }

    @Test
    fun imageIdsThatLeaveTheDirectoryAreRejected() {
        assertFalse(BlockLook.imageIdOk("../x"))
        assertFalse(BlockLook.imageIdOk("a/b"))
        assertFalse(BlockLook.imageIdOk("http://x"))
        assertFalse(BlockLook.imageIdOk(""))
        assertTrue(BlockLook.imageIdOk("img1"))
    }

    @Test
    fun calmBlueResolvesToTheThreeStops() {
        assertEquals(
            listOf(0xFF1A237E.toInt(), 0xFF283593.toInt(), 0xFF37474F.toInt()),
            BlockLook.themeStops("calm_blue"),
        )
    }

    @Test
    fun solidBeatsThemeId() {
        val fill = BlockLook.resolve(
            BlockScreenAppearance.newBuilder()
                .setStyle(BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID)
                .addColors(0xFF4A148C.toInt())
                .setThemeId("calm_blue")
                .build(),
        )
        assertEquals(BlockFill.Solid(0xFF4A148C.toInt()), fill)
    }

    @Test
    fun unsetStylePlusCalmBlueIsTheTheme() {
        val fill = BlockLook.resolve(
            BlockScreenAppearance.newBuilder()
                .setThemeId("calm_blue")
                .build(),
        )
        assertEquals(
            BlockFill.Gradient(listOf(0xFF1A237E.toInt(), 0xFF283593.toInt(), 0xFF37474F.toInt())),
            fill,
        )
    }

    @Test
    fun anUnknownThemeIdIsTheDefaultFill() {
        val fill = BlockLook.resolve(
            BlockScreenAppearance.newBuilder()
                .setThemeId("not_a_theme")
                .build(),
        )
        assertEquals(BlockFill.Default, fill)
    }

    @Test
    fun twoPhotosRotateAndASinglePhotoHolds() {
        val cycling = BlockLook.album(
            BlockScreenAppearance.newBuilder()
                .addAllImageIds(listOf("img1", "img2"))
                .setCycleSeconds(15)
                .build(),
        )
        assertEquals(listOf("img1", "img2"), cycling.ids)
        assertEquals(15_000L, cycling.everyMs)

        val held = BlockLook.album(
            BlockScreenAppearance.newBuilder()
                .setImageId("img1")
                .setCycleSeconds(15)
                .build(),
        )
        assertEquals(listOf("img1"), held.ids)
        assertEquals(0L, held.everyMs)
    }

    @Test
    fun aShortCycleIsAtLeastThreeSeconds() {
        val album = BlockLook.album(
            BlockScreenAppearance.newBuilder()
                .addImageIds("img1")
                .addImageIds("img2")
                .setCycleSeconds(1)
                .build(),
        )
        assertEquals(3_000L, album.everyMs)
    }

    @Test
    fun aBadPhotoIdIsDropped() {
        val album = BlockLook.album(
            BlockScreenAppearance.newBuilder()
                .addImageIds("../x")
                .addImageIds("img1")
                .build(),
        )
        assertEquals(listOf("img1"), album.ids)
    }

    @Test
    fun oneGradientColorIsSolid() {
        val fill = BlockLook.resolve(
            BlockScreenAppearance.newBuilder()
                .setStyle(BlockScreenStyle.BLOCK_SCREEN_STYLE_GRADIENT)
                .addColors(0xFF4A148C.toInt())
                .build(),
        )
        assertEquals(BlockFill.Solid(0xFF4A148C.toInt()), fill)
    }

    @Test
    fun defaultFillAndResolvedColorsAreFullyOpaque() {
        assertEquals(0xFF, (BlockLook.FILL ushr 24) and 0xFF)
        assertEquals(0xFF, (BlockLook.PANEL ushr 24) and 0xFF)
        val fill = BlockLook.resolve(
            BlockScreenAppearance.newBuilder()
                .setStyle(BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID)
                .addColors(0x804A148C.toInt())
                .build(),
        )
        assertEquals(BlockFill.Solid(0xFF4A148C.toInt()), fill)
    }

    private class Recording(
        var hides: Int = 0,
        val calls: MutableList<String> = mutableListOf(),
    )

    private fun actions(
        block: Boolean = false,
        foreground: String = "com.instagram.android",
        askThrows: Boolean = false,
    ): BlockActions {
        val recording = Recording()
        return BlockActions(
            back = { recording.calls.add("back") },
            goHome = { recording.calls.add("home") },
            launch = { recording.calls.add("launch:$it") },
            openAsk = {
                recording.calls.add("ask")
                if (askThrows) error("no activity")
            },
            freshIsBlock = { block },
            hide = { recording.hides += 1 },
            foregroundPackage = { foreground },
        ).also { holder = recording }
    }

    private val BlockActions.hides: Int
        get() = holder.hides

    private val BlockActions.calls: List<String>
        get() = holder.calls

    private lateinit var holder: Recording
}
