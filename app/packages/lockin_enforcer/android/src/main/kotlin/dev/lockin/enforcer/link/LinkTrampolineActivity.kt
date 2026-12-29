package dev.lockin.enforcer.link

import android.app.Activity
import android.app.role.RoleManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import dev.lockin.enforcer.PolicyBundleFile
import uniffi.lockin_ffi.CoreException

/**
 * Receives http and https VIEW intents when Lock-In is the default browser.
 * The policy crate decides. A named browser opens directly. A choice goes to /link.
 */
class LinkTrampolineActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val uri = intent?.data
        val scheme = uri?.scheme?.lowercase()
        if (scheme == null || scheme !in setOf("http", "https")) {
            finish()
            return
        }
        val url = intent?.dataString.orEmpty()
        if (url.isEmpty()) {
            finish()
            return
        }
        val handoff = try {
            decodeLinkHandoff(
                uniffi.lockin_ffi.linkHandoff(PolicyBundleFile.read(this), url),
                url,
            )
        } catch (_: CoreException) {
            finish()
            return
        }
        LinkTrampoline(
            openBrowser = { appId, link -> openBrowser(appId, link, handoff.privateBrowsing) },
            showPicker = { link, allowed, privateChoice ->
                showLink(link, allowed, privateChoice)
            },
        ).apply(handoff, packageName)
        finish()
    }

    private fun openBrowser(appId: String, url: String, privateChoice: Int) {
        val view = Intent(Intent.ACTION_VIEW, Uri.parse(url)).setPackage(appId)
        view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            startActivity(view)
        } catch (_: ActivityNotFoundException) {
            showLink(url, listOf(appId), privateChoice)
        }
    }

    private fun showLink(url: String, allowed: List<String>, privateChoice: Int) {
        LinkInbox.offer(url, allowed, privateChoice)
        val chooser = Intent(linkChooserAction).setPackage(packageName).apply {
            addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TASK or
                    Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS or
                    Intent.FLAG_ACTIVITY_NO_HISTORY,
            )
        }
        if (chooser.resolveActivity(packageManager) != null) {
            startActivity(chooser)
            return
        }
        val launch = packageManager.getLaunchIntentForPackage(packageName) ?: return
        launch.putExtra(linkRouteExtra, linkRoute)
        launch.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        startActivity(launch)
    }
}

/**
 * System dialog that asks the user to make Lock-In the default browser.
 * Null when the role is missing or already held. The trampoline toggle starts this.
 * An opened link does not.
 */
fun browserRoleRequest(context: Context): Intent? {
    val roles = context.getSystemService(RoleManager::class.java) ?: return null
    val available = roles.isRoleAvailable(RoleManager.ROLE_BROWSER)
    if (!available || roles.isRoleHeld(RoleManager.ROLE_BROWSER)) {
        return null
    }
    return roles.createRequestRoleIntent(RoleManager.ROLE_BROWSER)
}
