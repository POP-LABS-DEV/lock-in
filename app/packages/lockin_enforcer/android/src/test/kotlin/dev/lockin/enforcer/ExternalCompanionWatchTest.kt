package dev.lockin.enforcer

import dev.lockin.proto.common.v1.ValueType
import dev.lockin.proto.extension.v1.ExtensionClass
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.ExtensionOrigin
import dev.lockin.proto.extension.v1.ExternalCompanionConfig
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.extension.v1.SignalSpec
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ExternalCompanionWatchTest {
    private fun manifest(
        id: String = "com.example.habits",
        signals: List<SignalSpec> = listOf(
            SignalSpec.newBuilder()
                .setId("daily_done")
                .setType(ValueType.VALUE_TYPE_BOOL)
                .build(),
            SignalSpec.newBuilder()
                .setId("habit_minutes")
                .setType(ValueType.VALUE_TYPE_INT)
                .setKeyed(true)
                .setMaxAgeMs(3_600_000L)
                .build(),
            SignalSpec.newBuilder()
                .setId("energy_score")
                .setType(ValueType.VALUE_TYPE_DOUBLE)
                .build(),
            SignalSpec.newBuilder()
                .setId("status_label")
                .setType(ValueType.VALUE_TYPE_STRING)
                .build(),
        ),
    ): ExtensionManifest = ExtensionManifest.newBuilder()
        .setId(id)
        .setVersion("1")
        .setOrigin(ExtensionOrigin.EXTENSION_ORIGIN_THIRD_PARTY)
        .setExtensionClass(ExtensionClass.EXTENSION_CLASS_EXTERNAL_COMPANION)
        .setConfigType(EXTERNAL_COMPANION_CONFIG_TYPE)
        .addAllSignals(signals)
        .build()

    private fun companion(
        id: String = "com.example.habits",
        pkg: String = "com.example.habits",
        uri: String = "content://com.example.habits.signals/state",
        certs: List<String> = emptyList(),
        enabled: Boolean = true,
        exempt: Boolean = false,
    ): InstalledExtension = InstalledExtension.newBuilder()
        .setManifest(manifest(id))
        .setEnabled(enabled)
        .setConfig(
            ExternalCompanionConfig.newBuilder()
                .setProviderPackage(pkg)
                .setProviderUri(uri)
                .addAllSigningCertSha256(certs)
                .setExemptFromScreenWatch(exempt)
                .build()
                .toByteString(),
        )
        .build()

    @Test
    fun parsesOnlyEnabledExternalCompanionConfigs() {
        val other = InstalledExtension.newBuilder()
            .setManifest(
                ExtensionManifest.newBuilder()
                    .setId("lockin.builtin.apps")
                    .setConfigType("lockin.builtin.v1.AppsConfig"),
            )
            .setEnabled(true)
            .build()
        val bundle = PolicyBundle.newBuilder()
            .addExtensions(companion("com.example.habits", enabled = true, exempt = true))
            .addExtensions(companion("com.example.disabled", enabled = false))
            .addExtensions(other)
            .build()

        val specs = parseCompanionSpecs(bundle)
        assertEquals(listOf("com.example.habits"), specs.map { it.extensionId })
        assertEquals(setOf("com.example.habits"), exemptCompanionPackages(bundle))
    }

    @Test
    fun verifiesProviderPackageAndOptionalSigningCertPin() {
        val pin = "AA:BB:CC:DD:11:22"
        val matching = "aabbccdd1122"
        val other = "deadbeef0000"

        assertTrue(verifyProviderAuthority("com.example.habits", "com.example.habits", emptyList(), emptyList()))
        assertFalse(verifyProviderAuthority("com.evil.spoof", "com.example.habits", emptyList(), emptyList()))
        assertFalse(verifyProviderAuthority(null, "com.example.habits", emptyList(), emptyList()))
        assertTrue(verifyProviderAuthority("com.example.habits", "com.example.habits", listOf(matching), listOf(pin)))
        assertFalse(verifyProviderAuthority("com.example.habits", "com.example.habits", listOf(other), listOf(pin)))
    }

    @Test
    fun validatesRowsAgainstManifestSignalSpecsAndTypeHints() {
        val m = manifest()
        val now = 1_000_000L
        val rows = listOf(
            CompanionCursorRow(signalId = "daily_done", key = "ignored", boolValue = true),
            CompanionCursorRow(signalId = "habit_minutes", key = "reading", intValue = 30L),
            CompanionCursorRow(signalId = "energy_score", doubleValue = 4.5, observedAtUnixMs = 900_000L, expiresAtUnixMs = 999_000L),
            CompanionCursorRow(signalId = "status_label", stringValue = "focused"),
            // Undeclared signal must be dropped.
            CompanionCursorRow(signalId = "secret_undeclared", boolValue = true),
            // Mismatched value_type hint must be dropped.
            CompanionCursorRow(signalId = "daily_done", valueType = "int", intValue = 1L),
        )

        val parsed = parseCompanionRows(m, rows, now)
        assertEquals(4, parsed.size)

        val done = parsed[0]
        assertEquals("com.example.habits", done.extensionId)
        assertEquals("daily_done", done.signalId)
        assertEquals("", done.key)
        assertTrue(done.value.boolValue)
        assertEquals(now, done.observedAtUnixMs)
        assertEquals(0L, done.expiresAtUnixMs)

        val minutes = parsed[1]
        assertEquals("reading", minutes.key)
        assertEquals(30L, minutes.value.intValue)
        assertEquals(now + 3_600_000L, minutes.expiresAtUnixMs)

        val energy = parsed[2]
        assertEquals(4.5, energy.value.doubleValue, 0.0001)
        assertEquals(900_000L, energy.observedAtUnixMs)
        assertEquals(999_000L, energy.expiresAtUnixMs)

        val label = parsed[3]
        assertEquals("focused", label.value.stringValue)
    }

    @Test
    fun notifiesOnlyAfterInitialSnapshotWhenValuesChange() {
        val m = manifest()
        val first = companionSignalFingerprint(
            parseCompanionRows(m, listOf(CompanionCursorRow("daily_done", boolValue = false)), 100L),
        )
        val same = companionSignalFingerprint(
            parseCompanionRows(m, listOf(CompanionCursorRow("daily_done", boolValue = false)), 200L),
        )
        val changed = companionSignalFingerprint(
            parseCompanionRows(m, listOf(CompanionCursorRow("daily_done", boolValue = true)), 300L),
        )

        assertFalse(shouldNotifyCompanionChange(hadSnapshot = false, previous = emptyMap(), next = first))
        assertFalse(shouldNotifyCompanionChange(hadSnapshot = true, previous = first, next = same))
        assertTrue(shouldNotifyCompanionChange(hadSnapshot = true, previous = first, next = changed))
    }

    @Test
    fun missingObserverSecurityExceptionIsContained() {
        assertFalse(companionObserverRegistered { throw SecurityException("denied") })
        assertTrue(companionObserverRegistered { })
    }

    @Test
    fun aggregatesMultipleCompanionsWithoutCollision() {
        val first = parseCompanionRows(
            manifest("com.example.habits"),
            listOf(CompanionCursorRow("daily_done", boolValue = true)),
            1000L,
        )
        val second = parseCompanionRows(
            manifest("com.example.tracker"),
            listOf(CompanionCursorRow("daily_done", boolValue = false)),
            1000L,
        )
        val fp = companionSignalFingerprint(first + second)
        assertEquals("b:true", fp["com.example.habits|daily_done|"])
        assertEquals("b:false", fp["com.example.tracker|daily_done|"])
    }
}
