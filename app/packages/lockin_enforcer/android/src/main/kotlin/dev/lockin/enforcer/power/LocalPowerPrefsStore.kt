package dev.lockin.enforcer.power

import android.content.Context
import dev.lockin.proto.activity.v1.LocalPowerPrefs
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.CopyOnWriteArrayList

/**
 * Device-local, non-weakening power preferences stored beside the policy bundle.
 * Never mutates [PolicyBundle] and never relaxes active enforcement rules.
 */
object LocalPowerPrefsStore {
    private const val FILE_NAME = "power-prefs.pb"

    @Volatile
    private var cached: LocalPowerPrefs = defaultPrefs()

    @Volatile
    private var loaded: Boolean = false

    private val listeners = CopyOnWriteArrayList<(LocalPowerPrefs) -> Unit>()

    fun defaultPrefs(): LocalPowerPrefs = LocalPowerPrefs.newBuilder()
        .setPauseIdleWatchers(false)
        .setCoalesceHudUpdates(false)
        .setFasterTorDormancy(false)
        .setSkipUnchangedFrames(true)
        .build()

    fun current(): LocalPowerPrefs = cached

    fun addListener(listener: (LocalPowerPrefs) -> Unit) {
        listeners.addIfAbsent(listener)
    }

    fun read(context: Context): LocalPowerPrefs {
        if (loaded) return cached
        val file = prefsFile(context)
        val parsed = if (file.isFile) {
            runCatching { LocalPowerPrefs.parseFrom(file.readBytes()) }.getOrNull()
        } else {
            null
        }
        cached = parsed ?: defaultPrefs()
        loaded = true
        return cached
    }

    fun write(context: Context, prefs: LocalPowerPrefs): LocalPowerPrefs {
        val file = prefsFile(context)
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, "$FILE_NAME.tmp")
        FileOutputStream(tmp).use { out ->
            out.write(prefs.toByteArray())
            out.fd.sync()
        }
        if (!tmp.renameTo(file)) {
            file.writeBytes(prefs.toByteArray())
            tmp.delete()
        }
        cached = prefs
        loaded = true
        for (listener in listeners) {
            runCatching { listener(prefs) }
        }
        return prefs
    }

    fun hudDebounceMs(): Long = if (cached.coalesceHudUpdates) 3_000L else 750L

    fun torDormancyGraceMs(): Long = if (cached.fasterTorDormancy) 20_000L else 60_000L

    fun skipUnchangedFrames(): Boolean = cached.skipUnchangedFrames

    fun pauseIdleWatchers(): Boolean = cached.pauseIdleWatchers

    internal fun setForTest(prefs: LocalPowerPrefs) {
        cached = prefs
        loaded = true
    }

    private fun prefsFile(context: Context): File {
        val base = context.createDeviceProtectedStorageContext().filesDir
        return File(base, FILE_NAME)
    }
}

/** True when any enabled rule in [bundle] references [extensionId] in a SignalGate. */
internal fun extensionReferencedByEnabledRule(bundle: PolicyBundle, extensionId: String): Boolean {
    if (extensionId.isBlank()) return false
    fun walkGate(gate: Gate?): Boolean {
        if (gate == null) return false
        return when (gate.kindCase) {
            Gate.KindCase.ALL -> gate.all.gatesList.any(::walkGate)
            Gate.KindCase.ANY -> gate.any.gatesList.any(::walkGate)
            Gate.KindCase.NEGATE -> walkGate(gate.negate)
            Gate.KindCase.SIGNAL -> gate.signal.extensionId == extensionId
            else -> false
        }
    }
    for (flow in bundle.flowsList) {
        if (!flow.enabled) continue
        if (flow.hasGate() && walkGate(flow.gate)) return true
        if (flow.hasRespond()) {
            for (step in flow.respond.stepsList) {
                if (step.hasGate() && walkGate(step.gate)) return true
            }
        }
    }
    return false
}
