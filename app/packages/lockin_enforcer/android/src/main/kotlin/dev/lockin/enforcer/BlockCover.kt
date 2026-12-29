package dev.lockin.enforcer

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import dev.lockin.proto.settings.v1.BlockScreenAppearance
import dev.lockin.proto.settings.v1.BlockScreenStyle

internal const val ASK_ACTIVITY = "MainActivity"
internal const val ASK_ROUTE = "/buddy/ask"

/**
 * Button clicks without a window. Back, launch, and ask do not hide.
 * Go home clears the cover first so a latched screen block cannot stick on the launcher.
 * Continue hides only when a fresh verdict is not a block (includes screen latch).
 * The cover hides for our activity only when ask set the flag.
 */
internal class BlockActions(
    private val back: () -> Unit,
    private val goHome: () -> Unit,
    private val launch: (String) -> Unit,
    private val openAsk: () -> Unit,
    private val freshIsBlock: () -> Boolean,
    private val hide: () -> Unit,
    private val foregroundPackage: () -> String,
) {
    var revealAsk: Boolean = false
        private set

    private var exemptPackage: String? = null

    fun goBack() {
        back()
    }

    /** Drop any latched screen cover, then open the launcher. */
    fun leaveToHome() {
        hide()
        goHome()
    }

    fun openMeant(packageName: String) {
        launch(packageName)
    }

    fun askForPass() {
        revealAsk = true
        try {
            openAsk()
        } catch (_: Exception) {
            revealAsk = false
        }
    }

    fun continueMoment() {
        if (freshIsBlock()) return
        val packageName = foregroundPackage()
        exemptPackage = packageName.ifEmpty { null }
        hide()
    }

    fun hideForAsk(activityClass: String?): Boolean {
        if (!revealAsk || !isAskActivityClass(activityClass)) return false
        revealAsk = false
        return true
    }

    fun noteForeground(packageName: String) {
        val exempt = exemptPackage ?: return
        if (packageName != exempt) exemptPackage = null
    }

    fun coverSuppressed(packageName: String): Boolean = exemptPackage == packageName
}

internal fun launchBlockedPackage(context: Context, packageName: String) {
    if (packageName.isEmpty()) return
    val intent = context.packageManager.getLaunchIntentForPackage(packageName) ?: return
    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        context.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        // A missing launch leaves the cover up.
    }
}

internal fun askRoute(flowId: String, appId: String): String {
    if (appId.isEmpty()) return ASK_ROUTE
    val id = Uri.encode(appId)
    return when (flowId) {
        "hold-installs", "classify-block" -> "/rules/classify?app=$id"
        else -> ASK_ROUTE
    }
}

internal fun isAskActivityClass(activityClass: String?): Boolean {
    if (activityClass.isNullOrEmpty()) return false
    return activityClass == ASK_ACTIVITY || activityClass.endsWith(".$ASK_ACTIVITY")
}

internal fun openAskScreen(context: Context, route: String = ASK_ROUTE) {
    val intent = context.packageManager.getLaunchIntentForPackage(context.packageName)
        ?: Intent().setClassName(context.packageName, "${context.packageName}.$ASK_ACTIVITY")
    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    intent.putExtra("route", route)
    context.startActivity(intent)
}

internal sealed interface BlockFill {
    data object Default : BlockFill

    data class Solid(val color: Int) : BlockFill

    data class Gradient(val colors: List<Int>) : BlockFill

    data class Image(val id: String) : BlockFill
}

/** Photos the cover picks from at random. [everyMs] of 0 holds one. */
internal data class BlockAlbumSpec(val ids: List<String>, val everyMs: Long)

internal object BlockLook {
    const val FILL = 0xFF111214.toInt()
    const val BODY = 0xFFF2EEE8.toInt()
    const val MUTED = 0xFFA29D96.toInt()
    const val FAINT = 0xFF6F6B66.toInt()
    const val PANEL = 0xFF1A1B1E.toInt()
    const val INSET = 0xFF141518.toInt()
    const val SURFACE_HIGH = 0xFF25272B.toInt()
    const val SURFACE_HIGH_PRESSED = 0xFF2F3238.toInt()
    const val LINE = 0xFF2A2C30.toInt()
    const val LINE_STRONG = 0xFF383B42.toInt()
    const val ACCENT = 0xFFE8C4A2.toInt()
    const val ACCENT_PRESSED = 0xFFDCB590.toInt()
    const val ON_ACCENT = 0xFF2B1F15.toInt()
    const val INFO = 0xFFAEBFD6.toInt()
    const val DANGER = 0xFFE5A197.toInt()
    const val PHOTO_SCRIM = 0x99111214.toInt()

    fun opaque(color: Int): Int = color or 0xFF000000.toInt()

    fun withAlpha(color: Int, alpha: Int): Int =
        ((alpha.coerceIn(0, 255)) shl 24) or (color and 0x00FFFFFF)

    private val imageId = Regex("^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")

    fun imageIdOk(id: String): Boolean = imageId.matches(id)

    fun album(appearance: BlockScreenAppearance): BlockAlbumSpec {
        val listed = appearance.imageIdsList.filter { imageIdOk(it) }
        val ids = when {
            listed.isNotEmpty() -> listed
            imageIdOk(appearance.imageId) -> listOf(appearance.imageId)
            else -> emptyList()
        }
        return BlockAlbumSpec(ids, cycleMillis(appearance.cycleSeconds, ids.size))
    }

    /** One photo, or a cycle of 0, holds. Anything else is clamped to 3..120 seconds. */
    fun cycleMillis(seconds: Int, count: Int): Long {
        if (count < 2 || seconds <= 0) return 0L
        return seconds.coerceIn(3, 120) * 1000L
    }

    fun themeStops(themeId: String): List<Int>? = when (themeId) {
        "calm_blue" -> listOf(0xFF1A237E.toInt(), 0xFF283593.toInt(), 0xFF37474F.toInt())
        "forest" -> listOf(0xFF1B5E20.toInt(), 0xFF2E7D32.toInt(), 0xFF004D40.toInt())
        "sunset" -> listOf(0xFF6A1B9A.toInt(), 0xFFC2185B.toInt(), 0xFFE65100.toInt())
        "slate" -> listOf(0xFF263238.toInt(), 0xFF37474F.toInt(), 0xFF455A64.toInt())
        "ocean" -> listOf(0xFF01579B.toInt(), 0xFF0277BD.toInt(), 0xFF006064.toInt())
        else -> null
    }

    fun resolve(appearance: BlockScreenAppearance): BlockFill {
        val colors = appearance.colorsList.map(::opaque)
        return when (appearance.style) {
            BlockScreenStyle.BLOCK_SCREEN_STYLE_SOLID ->
                colors.firstOrNull()?.let { BlockFill.Solid(it) } ?: BlockFill.Default
            BlockScreenStyle.BLOCK_SCREEN_STYLE_GRADIENT -> when {
                colors.size >= 2 -> BlockFill.Gradient(colors)
                colors.size == 1 -> BlockFill.Solid(colors[0])
                else -> BlockFill.Default
            }
            BlockScreenStyle.BLOCK_SCREEN_STYLE_IMAGE -> {
                val first = album(appearance).ids.firstOrNull()
                if (first == null) BlockFill.Default else BlockFill.Image(first)
            }
            else -> when {
                colors.size >= 2 -> BlockFill.Gradient(colors)
                colors.size == 1 -> BlockFill.Solid(colors[0])
                imageIdOk(appearance.imageId) -> BlockFill.Image(appearance.imageId)
                else -> themeStops(appearance.themeId)?.let { BlockFill.Gradient(it) } ?: BlockFill.Default
            }
        }
    }
}
