package dev.lockin.enforcer

import dev.lockin.proto.sync.v1.PolicyBundle

/**
 * Whether the foreground app is playing video, and how soon to look again.
 *
 * The signal is a player in the accessibility tree: `android.widget.VideoView`,
 * a Media3 `PlayerView`, or an ExoPlayer `PlayerView` / `StyledPlayerView`.
 * A bare `SurfaceView` or `TextureView` counts only when this package also has
 * a playing MediaSession, so a map or a camera preview is not video and a
 * custom player that publishes a session still is.
 *
 * A MediaSession for this package that is not playing stops sampling even if
 * the view is still up. A playing session with no video surface, such as
 * music, does not start it. When the platform will not hand over sessions,
 * the named player view is the signal on its own.
 *
 * [intervalMs] uses the GCD of all enabled screen-watch flows' intervals.
 * Zero means about every five seconds, for as long as the video keeps playing.
 * There is no second policy.
 */
internal object VideoSample {
    private const val DEFAULT_INTERVAL_MS = 5_000L

    fun intervalMs(bundle: PolicyBundle, packageName: String): Long {
        return captureFloorMs(bundle, packageName)
    }

    fun playing(packageName: String, nodes: List<CapturedNode>, sessions: List<Playback>): Boolean {
        if (packageName.isEmpty()) return false
        val ours = sessions.filter { session -> session.packageName == packageName }
        if (ours.isNotEmpty()) {
            if (ours.none { session -> session.playing }) return false
            return namedPlayer(nodes) || videoHost(nodes)
        }
        return namedPlayer(nodes)
    }

    /**
     * Same app still in front and not latched-blocked.
     * [playing] is retained for callers; interval screen-watch continues even when idle.
     */
    fun keepGoing(foreground: String, armed: String, playing: Boolean, blocked: Boolean): Boolean =
        foreground.isNotEmpty() && foreground == armed && !blocked

    private fun namedPlayer(nodes: List<CapturedNode>): Boolean =
        nodes.any { node -> isNamedPlayer(node.className) }

    private fun videoHost(nodes: List<CapturedNode>): Boolean =
        nodes.any { node ->
            node.className == "android.view.SurfaceView" || node.className == "android.view.TextureView"
        }

    internal fun isNamedPlayer(className: String): Boolean {
        if (className == "android.widget.VideoView") return true
        val simple = className.substringAfterLast('.')
        return simple == "PlayerView" || simple == "StyledPlayerView"
    }
}

internal data class Playback(val packageName: String, val playing: Boolean)
