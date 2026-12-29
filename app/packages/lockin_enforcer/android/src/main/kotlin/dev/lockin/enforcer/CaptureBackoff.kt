package dev.lockin.enforcer

/**
 * How long to wait before the next idle capture.
 *
 * Playback and scrolling keep the base interval. A run of unchanged frames doubles it, up to
 * thirty seconds. Productivity apps start one step slower. A scroll, a window change, or a frame
 * that actually changed resets the caller to the base.
 */
internal object CaptureBackoff {
    const val CAP_MS = 30_000L

    enum class Tier { FAST, RELAXED }

    /** Productivity and text apps start slower. Browsers, media, social, and unknown apps do not. */
    fun tierFor(category: String?): Tier =
        if (category == "productivity") Tier.RELAXED else Tier.FAST

    fun intervalMs(baseMs: Long, tier: Tier, droppedStreak: Int): Long {
        val base = baseMs.coerceAtLeast(0L)
        val steps = droppedStreak.coerceAtLeast(0) + if (tier == Tier.RELAXED) 1 else 0
        var interval = base
        repeat(steps.coerceAtMost(MAX_STEPS)) {
            if (interval >= CAP_MS) return CAP_MS
            interval *= 2
        }
        return interval.coerceIn(base, CAP_MS)
    }

    private const val MAX_STEPS = 6
}

/**
 * Keystrokes in a focused text field are not a new picture. A content change is typing noise when
 * the changed node is editable text and it is not an image or a video surface.
 */
internal object TypingDebounce {
    fun isTypingNoise(sourceEditable: Boolean, sourceClass: String): Boolean {
        if (!sourceEditable) return false
        return !MEDIA_CLASSES.any { sourceClass.endsWith(it) }
    }

    private val MEDIA_CLASSES = listOf(
        "ImageView",
        "VideoView",
        "SurfaceView",
        "TextureView",
        "PlayerView",
        "StyledPlayerView",
    )
}
