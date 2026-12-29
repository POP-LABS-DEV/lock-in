package dev.lockin.enforcer.link

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import dev.lockin.proto.builtin.v1.LinkPrivateChoice
import dev.lockin.proto.device.v1.PendingLink
import org.json.JSONException
import org.json.JSONObject
import java.io.IOException

/** Intent extra Flutter reads as the initial route. */
const val linkRouteExtra = "route"

/** Chooser route. Not the system browser picker. */
const val linkRoute = "/link"

/** Internal action for the standalone, one-and-done link chooser activity. */
const val linkChooserAction = "dev.lockin.action.OPEN_LINK_CHOOSER"

/**
 * The link waiting for the chooser. [bind] is how a running app hears about
 * the next one. Empty url means nothing is waiting.
 */
object LinkInbox {
    private val gate = Any()
    private var pending: ByteArray = emptyPending()
    private var push: ((ByteArray) -> Unit)? = null

    fun bind(push: (ByteArray) -> Unit): ByteArray = synchronized(gate) {
        this.push = push
        pending
    }

    fun offer(url: String, allowed: List<String>, privateChoice: Int) {
        val bytes = encodePending(url, allowed, privateChoice)
        val listener = synchronized(gate) {
            pending = bytes
            push
        }
        listener?.invoke(bytes)
    }

    fun clear() {
        synchronized(gate) {
            pending = emptyPending()
        }
    }
}

private fun emptyPending(): ByteArray = encodePending("", emptyList(), 0)

private fun encodePending(url: String, allowed: List<String>, privateChoice: Int): ByteArray {
    val builder = PendingLink.newBuilder()
        .setUrl(url)
        .addAllAllowedAppIds(allowed)
    val choice = LinkPrivateChoice.forNumber(privateChoice)
    if (choice != null && choice != LinkPrivateChoice.UNRECOGNIZED) {
        builder.setPrivateChoice(choice)
    }
    return builder.build().toByteArray()
}

/**
 * Opens [url] in [appId]. A private tab sets the catalog boolean extra when
 * that browser accepts one from another app. Then the chooser finishes so
 * the caller, not Lock-In home, is what comes back.
 */
fun openChosenLink(context: Context, appId: String, url: String, privateTab: Boolean): Boolean {
    if (appId.isEmpty() || url.isEmpty()) return false
    val isLocalSetup = url.startsWith("http://127.0.0.1:${dev.lockin.enforcer.install.BROWSER_HOST_PORT}/")
    if (isLocalSetup) {
        dev.lockin.enforcer.install.InstallRegistry.noteSetupTransition(appId)
    }
    val view = Intent(Intent.ACTION_VIEW, Uri.parse(url)).setPackage(appId)
    if (privateTab) {
        val extra = privateTabExtra(context, appId)
        if (!extra.isNullOrEmpty()) view.putExtra(extra, true)
    }
    view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    return try {
        context.startActivity(view)
        if (!isLocalSetup) {
            LinkInbox.clear()
            (context as? Activity)?.finishAndRemoveTask()
        }
        true
    } catch (_: ActivityNotFoundException) {
        false
    }
}

private fun privateTabExtra(context: Context, appId: String): String? {
    val text = try {
        context.assets.open("browsers.json").bufferedReader().use { it.readText() }
    } catch (_: IOException) {
        return null
    }
    return try {
        extraFromCatalog(text, appId)
    } catch (_: JSONException) {
        null
    }
}

private fun extraFromCatalog(text: String, appId: String): String? {
    val entries = JSONObject(text).optJSONArray("entries") ?: return null
    for (index in 0 until entries.length()) {
        val entry = entries.optJSONObject(index) ?: continue
        if (!listsApp(entry, appId)) continue
        val tab = entry.optJSONObject("privateTab") ?: return null
        if (!tab.optBoolean("acceptedFromOtherApps")) return null
        return tab.optString("booleanExtra").takeIf { it.isNotEmpty() }
    }
    return null
}

private fun listsApp(entry: JSONObject, appId: String): Boolean {
    val ids = entry.optJSONArray("appIds") ?: return false
    for (index in 0 until ids.length()) {
        if (ids.optString(index) == appId) return true
    }
    return false
}
