package dev.lockin.v2.harness

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import dev.lockin.enforcer.prepareScreenFixture
import dev.lockin.enforcer.writeActivityBundle
import dev.lockin.enforcer.writeBlockBundle
import dev.lockin.enforcer.writeScreenBundle
import dev.lockin.enforcer.writeSurfaceBundle
import dev.lockin.enforcer.writeUncoveredBundle

/**
 * Shell broadcasts a package, an activity, or a view id. The next window event reads the new bundle.
 * This receiver is in the harness flavor only.
 */
class BlockInjectReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_BLOCK -> {
                val appId = intent.getStringExtra(EXTRA_APP)?.takeIf { it.isNotEmpty() } ?: return
                writeBlockBundle(context, appId)
                Log.i(TAG, "injected block for $appId")
            }
            ACTION_ACTIVITY -> {
                val appId = intent.getStringExtra(EXTRA_APP)?.takeIf { it.isNotEmpty() } ?: return
                val activity = intent.getStringExtra(EXTRA_ACTIVITY)?.takeIf { it.isNotEmpty() } ?: return
                writeActivityBundle(context, appId, activity)
                Log.i(TAG, "injected activity block for $activity")
            }
            ACTION_SURFACE -> {
                val viewId = intent.getStringExtra(EXTRA_VIEW_ID)?.takeIf { it.isNotEmpty() } ?: return
                writeSurfaceBundle(context, viewId)
                Log.i(TAG, "injected surface block for $viewId")
            }
            ACTION_UNCOVERED -> {
                writeUncoveredBundle(context)
                Log.i(TAG, "injected uncovered settings fallback")
            }
            ACTION_SCREEN -> {
                val mode = intent.getStringExtra(EXTRA_MODE)?.takeIf { it.isNotEmpty() } ?: "fixture"
                val variant = intent.getStringExtra(EXTRA_VARIANT) ?: "int8"
                val adult = intent.getStringExtra(EXTRA_ADULT) ?: "0.10"
                val clip = intent.getStringExtra(EXTRA_CLIP) ?: "0.10"
                val text = intent.getStringExtra(EXTRA_TEXT) ?: "0.10"
                val exempt = intent.getStringExtra(EXTRA_EXEMPT) ?: "com.instagram.android"
                prepareScreenFixture(context, mode, variant, adult, clip, text)
                writeScreenBundle(context, exempt, SETTLE_MS, SCROLL_SAMPLE_MS)
                Log.i(TAG, "injected screen mode=$mode variant=$variant exempt=$exempt")
            }
        }
    }

    companion object {
        const val ACTION_BLOCK = "dev.lockin.v2.harness.INJECT_BLOCK"
        const val ACTION_ACTIVITY = "dev.lockin.v2.harness.INJECT_ACTIVITY"
        const val ACTION_SURFACE = "dev.lockin.v2.harness.INJECT_SURFACE"
        const val ACTION_UNCOVERED = "dev.lockin.v2.harness.INJECT_UNCOVERED"
        const val ACTION_SCREEN = "dev.lockin.v2.harness.INJECT_SCREEN"
        const val EXTRA_MODE = "mode"
        const val EXTRA_VARIANT = "variant"
        const val EXTRA_ADULT = "adult"
        const val EXTRA_CLIP = "clip"
        const val EXTRA_TEXT = "text"
        const val EXTRA_EXEMPT = "exempt"
        const val SETTLE_MS = 200
        const val SCROLL_SAMPLE_MS = 800
        const val EXTRA_APP = "app"
        const val EXTRA_ACTIVITY = "activity"
        const val EXTRA_VIEW_ID = "view_id"
        private const val TAG = "LockinHarness"
    }
}
