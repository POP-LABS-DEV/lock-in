package dev.lockin.enforcer

/**
 * When the next capture is due.
 * A content change waits [settleMs] after the last one, and the caller resets that wait.
 * A scroll samples immediately the first time, then at most every [scrollSampleMs],
 * without waiting for the scroll to stop.
 * A playing video asks again about every 5 seconds. The clock starts at the last
 * capture, so a safe score does not cancel the next shot and an unchanged
 * frame only waits out the remainder.
 */
internal class ScreenSchedule {
    private var lastCaptureMs = 0L

    fun delayMs(scrolled: Boolean, nowMs: Long, settleMs: Int, scrollSampleMs: Int): Long {
        val settle = settleMs.coerceAtLeast(0).toLong()
        if (!scrolled) return settle
        if (lastCaptureMs == 0L) return 0L
        val scroll = scrollSampleMs.coerceAtLeast(0).toLong()
        return (lastCaptureMs + scroll - nowMs).coerceAtLeast(0L)
    }

    fun videoDelayMs(nowMs: Long, intervalMs: Long): Long {
        val interval = intervalMs.coerceAtLeast(0L)
        if (lastCaptureMs == 0L) return interval
        return (lastCaptureMs + interval - nowMs).coerceAtLeast(0L)
    }

    fun markCaptured(nowMs: Long) {
        lastCaptureMs = nowMs
    }
}
