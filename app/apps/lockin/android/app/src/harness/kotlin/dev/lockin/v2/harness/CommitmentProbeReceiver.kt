package dev.lockin.v2.harness

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import dev.lockin.enforcer.commitmentProbeLine
import java.io.File

/**
 * Shell broadcasts raise, request_lower, and complete_lower with a fixed clock.
 * The policy core applies the transition. This receiver is in the harness flavor only.
 */
class CommitmentProbeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION) return
        val op = intent.getStringExtra(EXTRA_OP) ?: return
        val line = commitmentProbeLine(
            file = File(context.filesDir, FILE_NAME),
            op = op,
            toLevelId = intent.getStringExtra(EXTRA_TO).orEmpty(),
            nowUnixMs = intent.getLongExtra(EXTRA_NOW, 0L),
            midDelayMinutes = intent.getIntExtra(EXTRA_MID_DELAY, -1),
            highDelayMinutes = intent.getIntExtra(EXTRA_HIGH_DELAY, -1),
        )
        if (line.isNotEmpty()) Log.i(TAG, line)
    }

    companion object {
        const val ACTION = "dev.lockin.v2.harness.PROBE_COMMITMENT"
        private const val TAG = "LockinCommitmentProbe"
        private const val FILE_NAME = "commitment-probe.pb"
        private const val EXTRA_OP = "op"
        private const val EXTRA_TO = "to"
        private const val EXTRA_NOW = "now"
        private const val EXTRA_MID_DELAY = "mid_delay"
        private const val EXTRA_HIGH_DELAY = "high_delay"
    }
}
