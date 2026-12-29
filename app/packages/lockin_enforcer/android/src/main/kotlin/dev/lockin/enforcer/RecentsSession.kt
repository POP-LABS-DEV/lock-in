package dev.lockin.enforcer

/** Main owns transitions. Workers only read the epoch before scoring or delivering a result. */
internal class RecentsSession {
    @Volatile private var epoch = 0L
    @Volatile private var paused = false
    private var closed = false
    private var scanning = false
    private var rescan = false

    fun current(): Long? = if (paused) null else epoch

    fun valid(token: Long): Boolean = epoch == token && !paused

    fun begin(carouselMoved: Boolean): Long? {
        val token = current() ?: return null
        if (scanning) {
            if (carouselMoved) rescan = true
            return null
        }
        scanning = true
        return token
    }

    /** A late completion cannot release a newer screenshot's slot. */
    fun finish(token: Long): Boolean {
        if (!valid(token) || !scanning) return false
        scanning = false
        return rescan.also { rescan = false }
    }

    fun leave() {
        epoch++
        scanning = false
        rescan = false
    }

    fun pause() {
        paused = true
        leave()
    }

    fun resume() {
        if (!closed) paused = false
    }

    fun close() {
        closed = true
        pause()
    }
}
