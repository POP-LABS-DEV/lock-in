package dev.lockin.enforcer

import android.content.Context
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.database.Cursor
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import dev.lockin.enforcer.power.LocalPowerPrefsStore
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.power.extensionReferencedByEnabledRule
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.common.v1.ValueType
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.ExternalCompanionConfig
import dev.lockin.proto.extension.v1.SignalSpec
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.sync.v1.PolicyBundle
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Full protobuf name stored in [ExtensionManifest.configType] for external companions. */
internal const val EXTERNAL_COMPANION_CONFIG_TYPE = "lockin.extension.v1.ExternalCompanionConfig"

/** One enabled third-party/user companion parsed from [PolicyBundle]. */
internal data class ExternalCompanionSpec(
    val extensionId: String,
    val manifest: ExtensionManifest,
    val config: ExternalCompanionConfig,
)

/** One row read from a companion ContentProvider cursor. */
internal data class CompanionCursorRow(
    val signalId: String,
    val key: String = "",
    val valueType: String = "",
    val boolValue: Boolean? = null,
    val intValue: Long? = null,
    val doubleValue: Double? = null,
    val stringValue: String? = null,
    val observedAtUnixMs: Long = 0L,
    val expiresAtUnixMs: Long = 0L,
)

/**
 * Discovers enabled [ExternalCompanionConfig] extensions from [PolicyBundle], verifies
 * their ContentProvider package ownership and optional APK signing certificates, observes
 * changes dynamically, validates emitted rows against declared [SignalSpec]s, and publishes
 * typed [SignalValue]s into [SignalHub].
 */
object ExternalCompanionWatch {
    private const val TAG = "ExternalCompanion"
    private val io = Executors.newSingleThreadScheduledExecutor { runnable ->
        Thread(runnable, "external-companion").apply { isDaemon = true }
    }
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private val byExtension = ConcurrentHashMap<String, List<SignalValue>>()
    private val observers = ConcurrentHashMap<String, Pair<Uri, ContentObserver>>()
    private val pollTasks = ConcurrentHashMap<String, Pair<Int, ScheduledFuture<*>>>()
    private val hasSnapshot = AtomicBoolean(false)
    private val lastFingerprint = AtomicReference<Map<String, String>>(emptyMap())

    /** Flutter registers this so companion signal changes sync immediately. */
    var onCompanionSignalsChanged: (() -> Unit)? = null

    fun current(): List<SignalValue> = latest.get()

    /**
     * Loads live companion signals before alarm evaluation when [latest] is empty.
     */
    fun prime(context: Context) {
        if (latest.get().isNotEmpty()) return
        currentOrQuery(context)
    }

    /**
     * Returns live companion signals, querying configured providers directly if [latest]
     * is empty (e.g. before the first tick or while idle-paused).
     */
    fun currentOrQuery(context: Context): List<SignalValue> {
        val cached = latest.get()
        if (cached.isNotEmpty()) return cached
        val app = context.applicationContext
        val bundle = readBundle(app) ?: return emptyList()
        val specs = parseCompanionSpecs(bundle)
        if (specs.isEmpty()) return emptyList()
        val now = System.currentTimeMillis()
        val combined = ArrayList<SignalValue>()
        for (spec in specs) {
            val values = queryCompanion(app, spec, now)
            byExtension[spec.extensionId] = values
            combined.addAll(values)
        }
        latest.set(combined)
        return combined
    }

    fun start(context: Context) {
        refresh(context.applicationContext)
    }

    fun refresh(context: Context) {
        val app = context.applicationContext
        io.execute { refreshNow(app) }
    }

    private fun refreshNow(context: Context) {
        val bundle = readBundle(context)
        val specs = if (bundle != null) parseCompanionSpecs(bundle) else emptyList()
        val activeIds = specs.map { it.extensionId }.toSet()

        // Drop observers, poll timers, and cached values for removed/disabled companions.
        for (staleId in byExtension.keys.toList()) {
            if (staleId !in activeIds) {
                byExtension.remove(staleId)
            }
        }
        for (staleId in observers.keys.toList()) {
            if (staleId !in activeIds) {
                unregisterObserver(context, staleId)
            }
        }
        for (staleId in pollTasks.keys.toList()) {
            if (staleId !in activeIds) {
                cancelPoll(staleId)
            }
        }

        if (specs.isEmpty()) {
            val hadAny = latest.getAndSet(emptyList()).isNotEmpty()
            lastFingerprint.set(emptyMap())
            if (hadAny) {
                ForegroundEnforcer.reconsider()
                refreshNetworkRulesAsync(context)
                AlarmRegistrar.sync(context)
            }
            return
        }

        val now = System.currentTimeMillis()
        val pauseIdle = LocalPowerPrefsStore.pauseIdleWatchers()
        val combined = ArrayList<SignalValue>()

        for (spec in specs) {
            val idlePaused = pauseIdle &&
                bundle != null &&
                !extensionReferencedByEnabledRule(bundle, spec.extensionId)
            if (idlePaused) {
                unregisterObserver(context, spec.extensionId)
                cancelPoll(spec.extensionId)
                byExtension.remove(spec.extensionId)
                continue
            }

            syncObserver(context, spec)
            syncPoll(context, spec)

            val values = PowerLedger.measure(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                spec.extensionId,
            ) {
                queryCompanion(context, spec, now)
            }
            byExtension[spec.extensionId] = values
            combined.addAll(values)
        }

        val previous = lastFingerprint.get()
        val next = companionSignalFingerprint(combined)
        latest.set(combined)
        lastFingerprint.set(next)
        val had = hasSnapshot.getAndSet(true)
        if (shouldNotifyCompanionChange(had, previous, next)) {
            onCompanionSignalsChanged?.invoke()
        }

        ForegroundEnforcer.reconsider()
        refreshNetworkRulesAsync(context)
        AlarmRegistrar.sync(context)
    }

    private fun syncObserver(context: Context, spec: ExternalCompanionSpec) {
        val rawUri = spec.config.providerUri.trim()
        if (rawUri.isEmpty()) {
            unregisterObserver(context, spec.extensionId)
            return
        }
        val uri = runCatching { Uri.parse(rawUri) }.getOrNull() ?: return
        val existing = observers[spec.extensionId]
        if (existing != null && existing.first == uri) return
        if (existing != null) {
            unregisterObserver(context, spec.extensionId)
        }
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                refresh(context)
            }
        }
        val ok = companionObserverRegistered {
            context.contentResolver.registerContentObserver(uri, true, observer)
        }
        if (ok) {
            observers[spec.extensionId] = uri to observer
        } else {
            Log.i(TAG, "observer unavailable for ${spec.extensionId} ($rawUri)")
        }
    }

    private fun unregisterObserver(context: Context, extensionId: String) {
        val entry = observers.remove(extensionId) ?: return
        runCatching { context.contentResolver.unregisterContentObserver(entry.second) }
    }

    private fun syncPoll(context: Context, spec: ExternalCompanionSpec) {
        val seconds = spec.config.pollIntervalSeconds
        if (seconds <= 0) {
            cancelPoll(spec.extensionId)
            return
        }
        val clamped = seconds.coerceIn(15, 3600)
        val existing = pollTasks[spec.extensionId]
        if (existing != null && existing.first == clamped) return
        cancelPoll(spec.extensionId)
        val future = io.scheduleWithFixedDelay(
            { runCatching { refreshNow(context) } },
            clamped.toLong(),
            clamped.toLong(),
            TimeUnit.SECONDS,
        )
        pollTasks[spec.extensionId] = clamped to future
    }

    private fun cancelPoll(extensionId: String) {
        pollTasks.remove(extensionId)?.second?.cancel(false)
    }

    private fun queryCompanion(
        context: Context,
        spec: ExternalCompanionSpec,
        nowUnixMs: Long,
    ): List<SignalValue> {
        val rawUri = spec.config.providerUri.trim()
        val expectedPkg = spec.config.providerPackage.trim()
        if (rawUri.isEmpty() || expectedPkg.isEmpty()) return emptyList()
        val uri = runCatching { Uri.parse(rawUri) }.getOrNull() ?: return emptyList()
        val authority = uri.authority ?: return emptyList()

        val pm = context.packageManager
        val resolvedPkg = runCatching {
            pm.resolveContentProvider(authority, 0)?.packageName
        }.getOrNull()
        val pinnedCerts = spec.config.signingCertSha256List
        val actualCerts = if (pinnedCerts.isNotEmpty() && !resolvedPkg.isNullOrEmpty()) {
            readPackageCertSha256(pm, resolvedPkg)
        } else {
            emptyList()
        }
        if (!verifyProviderAuthority(resolvedPkg, expectedPkg, actualCerts, pinnedCerts)) {
            Log.w(
                TAG,
                "provider verification failed for ${spec.extensionId}: " +
                    "expected=$expectedPkg resolved=${resolvedPkg ?: "-"}",
            )
            return emptyList()
        }

        val cursor = try {
            context.contentResolver.query(uri, null, null, null, null)
        } catch (error: SecurityException) {
            Log.w(TAG, "query refused for ${spec.extensionId}", error)
            return emptyList()
        } catch (error: Exception) {
            Log.w(TAG, "query failed for ${spec.extensionId}", error)
            return emptyList()
        } ?: return emptyList()

        val rows = cursor.use(::readCursorRows)
        return parseCompanionRows(spec.manifest, rows, nowUnixMs)
    }

    private fun readCursorRows(cursor: Cursor): List<CompanionCursorRow> {
        val out = ArrayList<CompanionCursorRow>()
        val idIdx = cursor.getColumnIndex("signal_id")
        if (idIdx < 0) return out
        val keyIdx = cursor.getColumnIndex("key")
        val typeIdx = cursor.getColumnIndex("value_type")
        val boolIdx = cursor.getColumnIndex("bool_value")
        val intIdx = cursor.getColumnIndex("int_value")
        val doubleIdx = cursor.getColumnIndex("double_value")
        val stringIdx = cursor.getColumnIndex("string_value")
        val obsIdx = cursor.getColumnIndex("observed_at_unix_ms")
        val expIdx = cursor.getColumnIndex("expires_at_unix_ms")

        while (cursor.moveToNext()) {
            if (cursor.isNull(idIdx)) continue
            val signalId = cursor.getString(idIdx)?.trim().orEmpty()
            if (signalId.isEmpty()) continue
            out.add(
                CompanionCursorRow(
                    signalId = signalId,
                    key = if (keyIdx >= 0 && !cursor.isNull(keyIdx)) cursor.getString(keyIdx).orEmpty() else "",
                    valueType = if (typeIdx >= 0 && !cursor.isNull(typeIdx)) cursor.getString(typeIdx).orEmpty() else "",
                    boolValue = if (boolIdx >= 0 && !cursor.isNull(boolIdx)) cursor.getInt(boolIdx) != 0 else null,
                    intValue = if (intIdx >= 0 && !cursor.isNull(intIdx)) cursor.getLong(intIdx) else null,
                    doubleValue = if (doubleIdx >= 0 && !cursor.isNull(doubleIdx)) cursor.getDouble(doubleIdx) else null,
                    stringValue = if (stringIdx >= 0 && !cursor.isNull(stringIdx)) cursor.getString(stringIdx) else null,
                    observedAtUnixMs = if (obsIdx >= 0 && !cursor.isNull(obsIdx)) cursor.getLong(obsIdx) else 0L,
                    expiresAtUnixMs = if (expIdx >= 0 && !cursor.isNull(expIdx)) cursor.getLong(expIdx) else 0L,
                ),
            )
        }
        return out
    }

    private fun readPackageCertSha256(pm: PackageManager, packageName: String): List<String> =
        try {
            val signatures = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val info = pm.getPackageInfo(packageName, PackageManager.GET_SIGNING_CERTIFICATES)
                val signingInfo = info.signingInfo ?: return emptyList()
                if (signingInfo.hasMultipleSigners()) {
                    signingInfo.apkContentsSigners
                } else {
                    signingInfo.signingCertificateHistory
                }
            } else {
                @Suppress("DEPRECATION")
                pm.getPackageInfo(packageName, PackageManager.GET_SIGNATURES).signatures
            } ?: return emptyList()
            val md = MessageDigest.getInstance("SHA-256")
            signatures.map { sig ->
                md.reset()
                md.digest(sig.toByteArray()).joinToString("") { b -> "%02x".format(b) }
            }
        } catch (_: Exception) {
            emptyList()
        }

    private fun readBundle(context: Context): PolicyBundle? = try {
        val bytes = PolicyBundleFile.read(context)
        if (bytes.isEmpty()) null else PolicyBundleFile.parseCached(bytes) ?: PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        null
    }
}

internal fun companionObserverRegistered(register: () -> Unit): Boolean = try {
    register()
    true
} catch (_: SecurityException) {
    false
} catch (_: IllegalArgumentException) {
    false
}

internal fun parseCompanionSpecs(bundle: PolicyBundle): List<ExternalCompanionSpec> {
    val out = ArrayList<ExternalCompanionSpec>()
    for (ext in bundle.extensionsList) {
        if (!ext.enabled || !ext.hasManifest()) continue
        val manifest = ext.manifest
        if (manifest.id.isBlank()) continue
        if (manifest.configType != EXTERNAL_COMPANION_CONFIG_TYPE) continue
        val config = try {
            if (ext.config.isEmpty) {
                ExternalCompanionConfig.getDefaultInstance()
            } else {
                ExternalCompanionConfig.parseFrom(ext.config)
            }
        } catch (_: Exception) {
            continue
        }
        out.add(
            ExternalCompanionSpec(
                extensionId = manifest.id,
                manifest = manifest,
                config = config,
            ),
        )
    }
    return out
}

internal fun exemptCompanionPackages(bundle: PolicyBundle): Set<String> {
    val out = LinkedHashSet<String>()
    for (spec in parseCompanionSpecs(bundle)) {
        if (spec.config.exemptFromScreenWatch) {
            val pkg = spec.config.providerPackage.trim()
            if (pkg.isNotEmpty()) out.add(pkg)
        }
    }
    return out
}

internal fun normalizeFingerprint(raw: String): String =
    raw.trim().lowercase().replace(":", "").replace(" ", "")

internal fun matchesSigningCert(
    actualDigests: List<String>,
    pinnedDigests: List<String>,
): Boolean {
    val normalizedPins = pinnedDigests.map(::normalizeFingerprint).filter { it.isNotEmpty() }.toSet()
    if (normalizedPins.isEmpty()) return true
    val normalizedActual = actualDigests.map(::normalizeFingerprint).filter { it.isNotEmpty() }.toSet()
    return normalizedActual.any { it in normalizedPins }
}

internal fun verifyProviderAuthority(
    resolvedPackage: String?,
    expectedPackage: String,
    actualCertSha256: List<String>,
    pinnedCertSha256: List<String>,
): Boolean {
    val expected = expectedPackage.trim()
    val resolved = resolvedPackage?.trim().orEmpty()
    if (expected.isEmpty() || resolved.isEmpty() || resolved != expected) return false
    return matchesSigningCert(actualCertSha256, pinnedCertSha256)
}

internal fun parseCompanionRows(
    manifest: ExtensionManifest,
    rows: List<CompanionCursorRow>,
    nowUnixMs: Long,
): List<SignalValue> {
    if (rows.isEmpty() || manifest.signalsList.isEmpty()) return emptyList()
    val specsById = manifest.signalsList.associateBy { it.id }
    val out = ArrayList<SignalValue>(rows.size)

    for (row in rows) {
        val spec = specsById[row.signalId] ?: continue
        val value = convertRowValue(spec, row) ?: continue
        val observed = if (row.observedAtUnixMs > 0L) row.observedAtUnixMs else nowUnixMs
        val expires = resolveSignalExpiry(row.expiresAtUnixMs, observed, spec.maxAgeMs)
        val key = if (spec.keyed) row.key else ""
        out.add(
            SignalValue.newBuilder()
                .setExtensionId(manifest.id)
                .setSignalId(spec.id)
                .setKey(key)
                .setValue(value)
                .setObservedAtUnixMs(observed)
                .setExpiresAtUnixMs(expires)
                .build(),
        )
    }
    return out
}

internal fun resolveSignalExpiry(
    explicitExpiresAtUnixMs: Long,
    observedAtUnixMs: Long,
    maxAgeMs: Long,
): Long = when {
    explicitExpiresAtUnixMs > 0L -> explicitExpiresAtUnixMs
    maxAgeMs > 0L && observedAtUnixMs > 0L -> observedAtUnixMs + maxAgeMs
    else -> 0L
}

private fun convertRowValue(spec: SignalSpec, row: CompanionCursorRow): Value? {
    val declaredType = spec.type
    val hint = row.valueType.trim().lowercase()
    val effectiveType = when {
        declaredType != ValueType.VALUE_TYPE_UNSPECIFIED && declaredType != ValueType.UNRECOGNIZED -> {
            // If cursor explicitly provided a mismatched value_type column, drop the row.
            if (hint.isNotEmpty() && !hintMatches(declaredType, hint)) return null
            declaredType
        }
        else -> when (hint) {
            "bool", "boolean" -> ValueType.VALUE_TYPE_BOOL
            "int", "integer", "long" -> ValueType.VALUE_TYPE_INT
            "double", "float", "number" -> ValueType.VALUE_TYPE_DOUBLE
            "string", "text" -> ValueType.VALUE_TYPE_STRING
            else -> return null
        }
    }
    return when (effectiveType) {
        ValueType.VALUE_TYPE_BOOL -> row.boolValue?.let { Value.newBuilder().setBoolValue(it).build() }
        ValueType.VALUE_TYPE_INT -> row.intValue?.let { Value.newBuilder().setIntValue(it).build() }
        ValueType.VALUE_TYPE_DOUBLE -> row.doubleValue?.let { Value.newBuilder().setDoubleValue(it).build() }
        ValueType.VALUE_TYPE_STRING -> row.stringValue?.let { Value.newBuilder().setStringValue(it).build() }
        else -> null
    }
}

private fun hintMatches(type: ValueType, hint: String): Boolean = when (type) {
    ValueType.VALUE_TYPE_BOOL -> hint == "bool" || hint == "boolean"
    ValueType.VALUE_TYPE_INT -> hint == "int" || hint == "integer" || hint == "long"
    ValueType.VALUE_TYPE_DOUBLE -> hint == "double" || hint == "float" || hint == "number"
    ValueType.VALUE_TYPE_STRING -> hint == "string" || hint == "text"
    else -> false
}

internal fun companionSignalFingerprint(signals: List<SignalValue>): Map<String, String> {
    val out = LinkedHashMap<String, String>(signals.size)
    for (sig in signals) {
        val k = "${sig.extensionId}|${sig.signalId}|${sig.key}"
        val v = when (sig.value.kindCase) {
            Value.KindCase.BOOL_VALUE -> "b:${sig.value.boolValue}"
            Value.KindCase.INT_VALUE -> "i:${sig.value.intValue}"
            Value.KindCase.DOUBLE_VALUE -> "d:${sig.value.doubleValue}"
            Value.KindCase.STRING_VALUE -> "s:${sig.value.stringValue}"
            else -> ""
        }
        out[k] = v
    }
    return out
}

internal fun shouldNotifyCompanionChange(
    hadSnapshot: Boolean,
    previous: Map<String, String>,
    next: Map<String, String>,
): Boolean {
    if (!hadSnapshot) return false
    return previous != next
}
