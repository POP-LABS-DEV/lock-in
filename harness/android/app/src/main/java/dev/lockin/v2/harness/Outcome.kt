package dev.lockin.v2.harness

import android.util.Log
import org.junit.Assume

object Outcome {
    const val TAG = "LockInOutcome"

    fun line(id: String, outcome: String, reason: String): String {
        val flat = reason.replace(Regex("""\s+"""), " ").trim()
        return "LOCKIN_OUTCOME id=$id outcome=$outcome reason=$flat"
    }

    fun passed(id: String, reason: String) {
        Log.i(TAG, line(id, "passed", reason))
    }

    fun failed(id: String, reason: String): Nothing {
        Log.i(TAG, line(id, "failed", reason))
        throw AssertionError(reason)
    }

    fun blocked(id: String, reason: String): Nothing {
        Log.i(TAG, line(id, "blocked", reason))
        Assume.assumeTrue(reason, false)
        error(reason)
    }

    fun pending(id: String, reason: String): Nothing {
        Log.i(TAG, line(id, "pending", reason))
        Assume.assumeTrue(reason, false)
        error(reason)
    }
}
