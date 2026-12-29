package dev.lockin.v2.harness

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import dev.lockin.enforcer.install.InstallProbe
import dev.lockin.enforcer.install.installProbeBundle
import dev.lockin.enforcer.install.probeCatalog
import dev.lockin.enforcer.writePolicyBundle

/**
 * Shell broadcasts an install or a BrowserWelcome. The receiver calls [InstallProbe],
 * which is [dev.lockin.enforcer.install.InstallGate], and logs the verdict.
 * A real package add goes through [dev.lockin.enforcer.ForegroundEnforcer].
 * This receiver is in the harness flavor only.
 */
class InstallProbeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION) return
        val op = intent.getStringExtra(EXTRA_OP) ?: return
        if (op == OP_RESET) {
            probe = InstallProbe(probeCatalog())
            writePolicyBundle(context, installProbeBundle())
            Log.i(TAG, "op=reset")
            return
        }
        val appId = intent.getStringExtra(EXTRA_APP).orEmpty()
        val at = intent.getLongExtra(EXTRA_AT, 0L)
        val current = probe ?: InstallProbe(probeCatalog()).also { probe = it }
        try {
            val line = when (op) {
                OP_INSTALL -> current.onInstall(
                    appId,
                    at,
                    intent.getBooleanExtra(EXTRA_BROWSER_LIKE, false),
                    intent.getStringExtra(EXTRA_HOST).orEmpty(),
                )
                OP_HELLO -> current.onHello(
                    appId,
                    intent.getStringExtra(EXTRA_VERSION).orEmpty(),
                    at,
                )
                else -> return
            }
            Log.i(TAG, line)
        } catch (error: Exception) {
            Log.i(TAG, "decision=error detail=${error.message ?: "install probe failed"}")
        }
    }

    companion object {
        const val ACTION = "dev.lockin.v2.harness.PROBE_INSTALL"
        const val EXTRA_OP = "op"
        const val EXTRA_APP = "app"
        const val EXTRA_AT = "at"
        const val EXTRA_HOST = "host"
        const val EXTRA_BROWSER_LIKE = "browser_like"
        const val EXTRA_VERSION = "version"
        private const val OP_RESET = "reset"
        private const val OP_INSTALL = "install"
        private const val OP_HELLO = "hello"
        private const val TAG = "LockinInstallProbe"

        private var probe: InstallProbe? = null
    }
}
