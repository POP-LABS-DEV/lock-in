package dev.lockin.enforcer

/**
 * One screen hit is a candidate. A later matching frame confirms it.
 * A clean intervening frame does not cancel the remaining recheck.
 */
internal class ScreenConfirm {
    var packageName: String = ""
        private set
    var rechecksLeft: Int = 0
        private set

    val pending: Boolean
        get() = rechecksLeft > 0

    fun reset() {
        packageName = ""
        rechecksLeft = 0
    }

    /** True when this block may be enforced now. */
    fun onBlock(packageName: String, instant: Boolean): Boolean {
        if (instant) {
            reset()
            return true
        }
        if (pending && this.packageName == packageName) {
            reset()
            return true
        }
        this.packageName = packageName
        rechecksLeft = RECHECKS
        return false
    }

    /** True when another recheck should run. */
    fun onMiss(packageName: String): Boolean {
        if (!pending || this.packageName != packageName) {
            reset()
            return false
        }
        rechecksLeft -= 1
        if (rechecksLeft <= 0) {
            reset()
            return false
        }
        return true
    }

    companion object {
        const val RECHECKS = 2
        const val SPACING_MS = 500L
        const val INSTANT_MARQO = 0.90f
        const val INSTANT_HIGH = 0.85f

        fun instant(marqo: Float?, freepikHigh: Float?): Boolean =
            marqo != null &&
                freepikHigh != null &&
                marqo >= INSTANT_MARQO &&
                freepikHigh >= INSTANT_HIGH

        fun freepikHigh(parts: String): Float? {
            val tokens = parts.split(',')
            // Modern Freepik observations always include `n=`; legacy five-class uses `h=` for hentai.
            if (tokens.none { it.startsWith("n=") }) return null
            val raw = tokens.firstOrNull { it.startsWith("h=") }?.removePrefix("h=")
            return raw?.toFloatOrNull()
        }
    }
}
