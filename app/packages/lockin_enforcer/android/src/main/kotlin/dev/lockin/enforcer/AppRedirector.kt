package dev.lockin.enforcer

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.util.Log

/**
 * Dispatches Android launch Intent for redirected targets.
 *
 * Configures [Intent.FLAG_ACTIVITY_NEW_TASK] or [Intent.FLAG_ACTIVITY_CLEAR_TOP].
 * If target is unresolvable or self, provides safe fallback to reflection/ask screen
 * or the home launcher.
 */
object AppRedirector {
    private const val TAG = "AppRedirector"

    /**
     * Builds a launch Intent for [targetPackage] with FLAG_ACTIVITY_NEW_TASK or FLAG_ACTIVITY_CLEAR_TOP.
     * Returns null if [targetPackage] is blank, equals [context.packageName], or cannot be resolved by PackageManager.
     */
    fun buildRedirectIntent(context: Context, targetPackage: String): Intent? {
        if (targetPackage.isBlank() || targetPackage == context.packageName) {
            return null
        }
        val pm = context.packageManager ?: return null
        val launchIntent = pm.getLaunchIntentForPackage(targetPackage) ?: return null
        launchIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        return launchIntent
    }

    /**
     * Builds the fallback home launcher intent.
     */
    fun buildHomeIntent(): Intent =
        Intent(Intent.ACTION_MAIN).apply {
            addCategory(Intent.CATEGORY_HOME)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }

    /**
     * Dispatches redirection to [targetPackage].
     * If the target is resolvable and not self, launches it.
     * If unresolvable or self, falls back to the reflection screen (ask screen) if copy has a flow/app,
     * or the home launcher.
     */
    internal fun redirect(
        context: Context,
        targetPackage: String,
        copy: BlockCopy? = null,
    ): Boolean {
        val redirectIntent = buildRedirectIntent(context, targetPackage)
        if (redirectIntent != null) {
            try {
                context.startActivity(redirectIntent)
                return true
            } catch (error: ActivityNotFoundException) {
                Log.w(TAG, "Redirect target package not found: $targetPackage", error)
            } catch (error: Exception) {
                Log.e(TAG, "Error launching redirect target: $targetPackage", error)
            }
        }

        // Safe fallback: try reflection / ask screen if copy is provided
        if (copy != null && (copy.flowId.isNotBlank() || copy.appId.isNotBlank())) {
            try {
                openAskScreen(context, askRoute(copy.flowId, copy.appId))
                return true
            } catch (error: Exception) {
                Log.w(TAG, "Fallback to reflection screen failed", error)
            }
        }

        // Safe fallback: home launcher
        return try {
            context.startActivity(buildHomeIntent())
            true
        } catch (error: Exception) {
            Log.e(TAG, "Fallback to home launcher failed", error)
            false
        }
    }
}
