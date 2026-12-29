package dev.lockin.enforcer

import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.provider.AlarmClock
import android.provider.Settings
import android.view.autofill.AutofillManager
import dev.lockin.enforcer.install.getRoleHolders
import dev.lockin.proto.builtin.v1.AppsConfig
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.IOException
import org.json.JSONException
import org.json.JSONObject

/**
 * Packages that stay open when sensors fail closed.
 * The startup list is kept. Installed dialer, SMS, and emergency role holders are added.
 * The system emergency dialer is [SYSTEM_PHONE], which is not a role holder.
 * A failed or empty role lookup adds nothing.
 * Curated banks come from `catalog/bundle/settings.json`, not a Kotlin allowlist.
 */
internal const val SYSTEM_PHONE = "com.android.phone"
internal const val GOOGLE_WALLET = "com.google.android.apps.walletnfcrel"

private val ESSENTIAL_ROLES = listOf(
    RoleManager.ROLE_DIALER,
    RoleManager.ROLE_SMS,
    RoleManager.ROLE_EMERGENCY,
    RoleManager.ROLE_HOME,
    RoleManager.ROLE_WALLET,
)

private val PINNED_ROLES = listOf(
    RoleManager.ROLE_HOME,
    RoleManager.ROLE_WALLET,
    RoleManager.ROLE_EMERGENCY,
)

internal val LOCKIN_PACKAGES = listOf(
    "chrisalexanderpop.lockin.app",
    "dev.lockin.app",
)

internal val HIDDEN_OPEN_PACKAGES = listOf(
    "com.android.systemui",
    "com.android.permissioncontroller",
    "com.google.android.permissioncontroller",
    "com.google.android.gms",
    "com.android.packageinstaller",
    "com.google.android.packageinstaller",
    "android",
)

internal const val SYSTEM_EMERGENCY = "com.android.emergency"

internal fun mergeEssentialApps(
    seed: List<String>,
    roleHolders: (String) -> List<String>,
    phoneInstalled: Boolean,
): List<String> {
    val merged = LinkedHashSet<String>()
    for (id in seed) {
        if (id.isNotEmpty()) merged.add(id)
    }
    for (role in ESSENTIAL_ROLES) {
        val holders = try {
            roleHolders(role)
        } catch (_: Exception) {
            emptyList()
        }
        for (holder in holders) {
            if (holder.isNotEmpty()) merged.add(holder)
        }
    }
    if (phoneInstalled) merged.add(SYSTEM_PHONE)
    return merged.toList()
}

internal fun mergePinnedApps(
    seed: List<String>,
    roleHolders: (String) -> List<String>,
    walletInstalled: Boolean,
    lockInPackage: String,
    userOpen: List<String> = emptyList(),
    dismissed: List<String> = emptyList(),
    installed: (String) -> Boolean = { false },
    extraHard: List<String> = emptyList(),
    curated: List<String> = emptyList(),
): List<String> {
    val skipped = dismissed.filter { it.isNotEmpty() }.toSet()
    val merged = LinkedHashSet<String>()
    fun add(id: String, force: Boolean = false) {
        if (id.isEmpty()) return
        if (!force && id in skipped) return
        merged.add(id)
    }
    for (id in LOCKIN_PACKAGES) add(id, force = true)
    add(lockInPackage, force = true)
    for (role in PINNED_ROLES) {
        val holders = try {
            roleHolders(role)
        } catch (_: Exception) {
            emptyList()
        }
        for (holder in holders) add(holder, force = true)
    }
    if (walletInstalled || installed(GOOGLE_WALLET)) add(GOOGLE_WALLET, force = true)
    if (installed(SYSTEM_EMERGENCY)) add(SYSTEM_EMERGENCY, force = true)
    for (id in HIDDEN_OPEN_PACKAGES) {
        if (installed(id)) add(id, force = true)
    }
    for (id in extraHard) add(id, force = true)
    for (id in curated) {
        if (installed(id)) add(id)
    }
    for (id in userOpen) add(id, force = true)
    for (id in seed) {
        if (installed(id) || id in LOCKIN_PACKAGES || id == lockInPackage) add(id)
    }
    return merged.toList()
}

/** Installed curated defaults from `catalog/bundle/settings.json`. */
internal fun curatedOpenPackagesFromJson(text: String): List<String> {
    val ids = try {
        JSONObject(text).optJSONArray("curatedOpenAppIds")
    } catch (_: JSONException) {
        return emptyList()
    } ?: return emptyList()
    val out = ArrayList<String>(ids.length())
    for (index in 0 until ids.length()) {
        val id = ids.optString(index).trim()
        if (id.isNotEmpty()) out.add(id)
    }
    return out
}

private fun curatedOpenPackages(context: Context): List<String> =
    try {
        context.assets.open(CURATED_OPEN_ASSET).bufferedReader().use { reader ->
            curatedOpenPackagesFromJson(reader.readText())
        }
    } catch (_: IOException) {
        emptyList()
    } catch (_: JSONException) {
        emptyList()
    }

private const val CURATED_OPEN_ASSET = "bundle/settings.json"

internal fun installedEssentialPackages(context: Context, seed: List<String>): List<String> {
    val roles = try {
        context.getSystemService(RoleManager::class.java)
    } catch (_: RuntimeException) {
        null
    }
    return mergeEssentialApps(
        seed,
        roleHolders = { role ->
            if (roles == null) {
                emptyList()
            } else {
                roles.getRoleHolders(role).filter { packageInstalled(context, it) }
            }
        },
        phoneInstalled = packageInstalled(context, SYSTEM_PHONE),
    )
}

internal fun mergeEssentialBundle(context: Context, encoded: ByteArray): ByteArray =
    bundleWithEssentialApps(encoded, { seed -> installedEssentialPackages(context, seed) }) { config ->
        installedPinnedPackages(
            context,
            config.pinnedOpenAppIdsList,
            config.userOpenAppIdsList,
            config.dismissedOpenAppIdsList,
        )
    }

fun packagesThatStayOpen(context: Context): Set<String> {
    val config = try {
        val encoded = PolicyBundleFile.read(context)
        if (encoded.isEmpty()) {
            null
        } else {
            PolicyBundle.parseFrom(encoded).takeIf { it.hasApps() }?.apps
        }
    } catch (_: Exception) {
        null
    }
    return installedPinnedPackages(
        context,
        config?.pinnedOpenAppIdsList ?: emptyList(),
        config?.userOpenAppIdsList ?: emptyList(),
        config?.dismissedOpenAppIdsList ?: emptyList(),
    ).toSet()
}

internal fun installedPinnedPackages(
    context: Context,
    seed: List<String>,
    userOpen: List<String> = emptyList(),
    dismissed: List<String> = emptyList(),
): List<String> {
    val roles = try {
        context.getSystemService(RoleManager::class.java)
    } catch (_: RuntimeException) {
        null
    }
    return mergePinnedApps(
        seed,
        roleHolders = { role ->
            if (roles == null) {
                emptyList()
            } else {
                roles.getRoleHolders(role).filter { packageInstalled(context, it) }
            }
        },
        walletInstalled = packageInstalled(context, GOOGLE_WALLET),
        lockInPackage = context.packageName,
        userOpen = userOpen,
        dismissed = dismissed,
        installed = { packageInstalled(context, it) },
        extraHard = resolvedOpenPackages(context),
        curated = curatedOpenPackages(context),
    )
}

internal fun bundleWithEssentialApps(
    encoded: ByteArray,
    resolve: (List<String>) -> List<String>,
): ByteArray = bundleWithEssentialApps(encoded, resolve) { config ->
    resolve(config.pinnedOpenAppIdsList)
}

internal fun bundleWithEssentialApps(
    encoded: ByteArray,
    resolveEssential: (List<String>) -> List<String>,
    resolvePinned: (AppsConfig) -> List<String>,
): ByteArray {
    val bundle = try {
        PolicyBundle.parseFrom(encoded)
    } catch (_: Exception) {
        return encoded
    }
    if (!bundle.hasApps()) return encoded
    val config = bundle.apps
    val essential = resolveEssential(config.essentialAppIdsList)
    val pinned = resolvePinned(config)
    if (essential == config.essentialAppIdsList && pinned == config.pinnedOpenAppIdsList) {
        return encoded
    }
    val updated = config.toBuilder()
        .clearEssentialAppIds()
        .addAllEssentialAppIds(essential)
        .clearPinnedOpenAppIds()
        .addAllPinnedOpenAppIds(pinned)
        .build()
    return bundle.toBuilder().setApps(updated).build().toByteArray()
}

private fun resolvedOpenPackages(context: Context): List<String> {
    val ids = LinkedHashSet<String>()
    try {
        val ime = Settings.Secure.getString(
            context.contentResolver,
            Settings.Secure.DEFAULT_INPUT_METHOD,
        )
        val imePackage = ime?.substringBefore('/')?.trim().orEmpty()
        if (imePackage.isNotEmpty()) ids.add(imePackage)
    } catch (_: RuntimeException) {
    }
    try {
        val alarm = context.packageManager.resolveActivity(
            Intent(AlarmClock.ACTION_SHOW_ALARMS),
            PackageManager.MATCH_DEFAULT_ONLY,
        )?.activityInfo?.packageName
        if (!alarm.isNullOrEmpty()) ids.add(alarm)
    } catch (_: RuntimeException) {
    }
    try {
        val autofill = context.getSystemService(AutofillManager::class.java)
            ?.autofillServiceComponentName
            ?.packageName
        if (!autofill.isNullOrEmpty()) ids.add(autofill)
    } catch (_: RuntimeException) {
    }
    try {
        val home = context.packageManager.resolveActivity(
            Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME),
            PackageManager.MATCH_DEFAULT_ONLY,
        )?.activityInfo?.packageName
        if (!home.isNullOrEmpty()) ids.add(home)
    } catch (_: RuntimeException) {
    }
    return ids.toList()
}

private fun packageInstalled(context: Context, packageName: String): Boolean {
    if (packageName.isEmpty()) return false
    return try {
        context.packageManager.getPackageInfo(
            packageName,
            PackageManager.PackageInfoFlags.of(0),
        )
        true
    } catch (_: PackageManager.NameNotFoundException) {
        false
    } catch (_: RuntimeException) {
        false
    }
}
