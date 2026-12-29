package dev.lockin.v2.harness

import android.os.SystemClock
import android.util.Log

object Marks {
    private const val tag = "LockInMark"

    // Harness log scrapers match this line exactly. kind and id are caller-supplied.
    fun mark(kind: String, id: String) {
        Log.i(tag, "LOCKIN_MARK kind=$kind id=$id t=${SystemClock.elapsedRealtimeNanos()}")
    }
}
