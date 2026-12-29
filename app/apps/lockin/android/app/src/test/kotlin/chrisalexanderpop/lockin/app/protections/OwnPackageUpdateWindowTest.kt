package chrisalexanderpop.lockin.app.protections

import dev.lockin.proto.commitment.v1.Commitment
import dev.lockin.proto.commitment.v1.CommitmentLevel
import dev.lockin.proto.commitment.v1.Protections
import dev.lockin.proto.sync.v1.PolicyBundle
import dev.lockin.proto.sync.v1.PolicyStore
import java.io.File
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class OwnPackageUpdateWindowTest {
    private val now = 1_700_000_000_000L
    private var elapsed = 0L
    private val alarms = mutableListOf<Long>()

    @get:Rule
    val dir = TemporaryFolder()

    private fun open(port: DevicePolicyPort, at: Long, durationMs: Long) =
        OwnPackageUpdateWindow.open(port, at, durationMs, { elapsed }) { alarms.add(it) }

    @After
    fun tearDown() {
        OwnPackageUpdateWindow.close()
    }

    @Test
    fun onlyShellRootOrSelfCanRequestAnUpdate() {
        val self = 10100
        val shellFlag = 0x00400000
        assertTrue(OwnPackageUpdateReceiver.uidAllowed(2000, self, 0))
        assertTrue(OwnPackageUpdateReceiver.uidAllowed(0, self, 0))
        assertTrue(OwnPackageUpdateReceiver.uidAllowed(self, self, 0))
        assertTrue(OwnPackageUpdateReceiver.uidAllowed(-1, self, shellFlag))
        assertFalse(OwnPackageUpdateReceiver.uidAllowed(-1, self, 0))
        assertFalse(OwnPackageUpdateReceiver.uidAllowed(10500, self, shellFlag))
    }

    @Test
    fun openClearsFreezeKeysAndStaysOpenForTheDuration() {
        val port = FakeFreezePort().apply {
            restrictions += UserRestrictionKeys.freezeInstalls
        }

        open(port, now, durationMs = 60_000L)

        assertEquals(listOf(60_000L), alarms)
        assertTrue(UserRestrictionKeys.freezeInstalls.none { it in port.restrictions })
        assertTrue(OwnPackageUpdateWindow.isOpen(now))
        assertTrue(OwnPackageUpdateWindow.isOpen(now + 59_999L))
        assertFalse(OwnPackageUpdateWindow.isOpen(now + 60_000L))
    }

    @Test
    fun applyWhileOpenLeavesFreezeOffEvenWhenDesiredOn() {
        val port = FakeFreezePort().apply {
            restrictions += UserRestrictionKeys.freezeInstalls
        }
        open(port, now, durationMs = 30_000L)

        applyHighValueProtections(
            port = port,
            levelId = "device",
            desired = HighValueProtections(freezeInstalls = true),
            grant = null,
            nowUnixMs = now + 1_000L,
            lockInPackage = "chrisalexanderpop.lockin.app",
            forceSlot = false,
        )

        assertTrue(
            "shield reapply mid-window must not restore no_install_*",
            UserRestrictionKeys.freezeInstalls.none { it in port.restrictions },
        )
    }

    @Test
    fun applyAfterClosePutsFreezeBack() {
        val port = FakeFreezePort().apply {
            restrictions += UserRestrictionKeys.freezeInstalls
        }
        open(port, now, durationMs = 10_000L)
        OwnPackageUpdateWindow.close()

        val result = applyHighValueProtections(
            port = port,
            levelId = "device",
            desired = HighValueProtections(freezeInstalls = true),
            grant = null,
            nowUnixMs = now + 1_000L,
            lockInPackage = "chrisalexanderpop.lockin.app",
            forceSlot = false,
        )

        assertTrue(UserRestrictionKeys.freezeInstalls.all { it in port.restrictions })
        assertTrue(result.applied.contains(ProtectionFlag.FREEZE_INSTALLS))
    }

    @Test
    fun extendingAnOpenWindowKeepsTheLaterEnd() {
        val port = FakeFreezePort()
        open(port, now, durationMs = 10_000L)
        elapsed = 5_000L
        open(port, now + 5_000L, durationMs = 10_000L)

        assertEquals(now + 15_000L, OwnPackageUpdateWindow.endsAtUnixMs())
        assertTrue(OwnPackageUpdateWindow.isOpen(now + 14_999L))
        assertFalse(OwnPackageUpdateWindow.isOpen(now + 15_000L))
    }

    @Test
    fun staleAlarmAndFailedInstallLeaveTheOtherWindowAloneEvenAfterClockRollback() {
        val port = FakeFreezePort()
        val installer = open(port, now, 60_000L)
        open(port, now, 30_000L)
        open(port, now, 5_000L)
        var restores = 0
        OwnPackageUpdateWindow.restoreIfDue(now, installer) { restores++ }
        elapsed = 5_000L
        OwnPackageUpdateWindow.restoreIfDue(now + elapsed) { restores++ }
        assertEquals(0, restores)
        elapsed = 30_000L
        OwnPackageUpdateWindow.restoreIfDue(now - 1_000L) { restores++ }
        assertEquals(1, restores)
        assertFalse(OwnPackageUpdateWindow.isOpen(now))
    }

    @Test
    fun alarmRestoresShieldsAfterProcessDeathWithoutReopeningAuthorization() {
        val port = FakeFreezePort().apply { restrictions += UserRestrictionKeys.freezeInstalls }
        open(port, now, Long.MAX_VALUE)
        assertEquals(listOf(300_000L), alarms)
        OwnPackageUpdateWindow.close()
        OwnPackageUpdateWindow.restoreIfDue(now + alarms.single()) {
            applyHighValueProtections(port, "device", HighValueProtections(freezeInstalls = true), null, now, "app")
        }
        assertTrue(port.restrictions.containsAll(UserRestrictionKeys.freezeInstalls))
    }

    @Test
    fun schedulingErrorChangesNothingAndPartialClearIsRolledBack() {
        val port = FakeFreezePort().apply { restrictions += UserRestrictionKeys.freezeInstalls }
        assertThrows(SecurityException::class.java) {
            OwnPackageUpdateWindow.open(port, now, 5_000L, { elapsed }) {
                assertTrue(port.restrictions.containsAll(UserRestrictionKeys.freezeInstalls))
                throw SecurityException()
            }
        }
        assertTrue(port.restrictions.containsAll(UserRestrictionKeys.freezeInstalls))
        val broken = object : DevicePolicyPort by port {
            override fun clearUserRestriction(restriction: String) {
                assertEquals(listOf(5_000L), alarms)
                port.clearUserRestriction(restriction)
                throw SecurityException()
            }
        }
        assertThrows(SecurityException::class.java) { open(broken, now, 5_000L) }
        assertTrue(port.restrictions.containsAll(UserRestrictionKeys.freezeInstalls))
        assertFalse(OwnPackageUpdateWindow.isOpen(now))
    }

    @Test
    fun appOverwriteGuardReadsActiveLevelFlagAndFlagsTamper() {
        val offBundle = PolicyBundle.newBuilder()
            .setCommitment(
                Commitment.newBuilder()
                    .setActiveLevelId("device-lock")
                    .addLevels(
                        CommitmentLevel.newBuilder()
                            .setId("device-lock")
                            .setProtections(Protections.newBuilder().setProtectAppOverwrite(false)),
                    ),
            )
            .build()
        val onBundle = PolicyBundle.newBuilder()
            .setCommitment(
                Commitment.newBuilder()
                    .setActiveLevelId("device-lock")
                    .addLevels(
                        CommitmentLevel.newBuilder()
                            .setId("device-lock")
                            .setProtections(Protections.newBuilder().setProtectAppOverwrite(true)),
                    ),
            )
            .build()

        assertFalse(AppOverwriteGuard.isProtected(offBundle))
        assertTrue(AppOverwriteGuard.isProtected(onBundle))
        File(dir.root, "policy_bundle.pb").writeBytes(offBundle.toByteArray())
        val store = File(dir.root, "policy_store.pb")
        store.writeBytes(PolicyStore.newBuilder().setBundleWire(onBundle.toByteString()).build().toByteArray())
        assertTrue(AppOverwriteGuard.storedProtection(dir.root))
        store.writeBytes(byteArrayOf(1))
        assertTrue(AppOverwriteGuard.storedProtection(dir.root))
        store.writeBytes(PolicyStore.newBuilder().setBundleWire(offBundle.toByteString()).build().toByteArray())
        assertFalse(AppOverwriteGuard.storedProtection(dir.root))
        assertFalse(
            AppOverwriteGuard.shouldRecordOverwriteTamper(
                protectActive = false,
                previousFingerprint = "v1:aaaa",
                currentFingerprint = "v2:bbbb",
                fromPackageReplaced = true,
            ),
        )
        assertFalse(
            AppOverwriteGuard.shouldRecordOverwriteTamper(
                protectActive = true,
                previousFingerprint = "v1:aaaa",
                currentFingerprint = "v1:aaaa",
                fromPackageReplaced = false,
            ),
        )
        assertTrue(
            AppOverwriteGuard.shouldRecordOverwriteTamper(
                protectActive = true,
                previousFingerprint = "v1:aaaa",
                currentFingerprint = "v2:bbbb",
                fromPackageReplaced = false,
            ),
        )
        assertTrue(
            AppOverwriteGuard.shouldRecordOverwriteTamper(
                protectActive = true,
                previousFingerprint = null,
                currentFingerprint = "v2:bbbb",
                fromPackageReplaced = true,
            ),
        )
    }

    private class FakeFreezePort : DevicePolicyPort {
        val restrictions = mutableSetOf<String>()

        override fun permittedAccessibilityPackages(): Set<String>? = null
        override fun setPermittedAccessibilityPackages(packages: Set<String>?) = Unit
        override fun userControlDisabledPackages(): Set<String> = emptySet()
        override fun setUserControlDisabledPackages(packages: Set<String>) = Unit
        override fun hasUserRestriction(restriction: String): Boolean = restriction in restrictions
        override fun addUserRestriction(restriction: String) {
            restrictions += restriction
        }
        override fun clearUserRestriction(restriction: String) {
            restrictions -= restriction
        }
        override fun alwaysOnVpnPackage(): String? = null
        override fun alwaysOnVpnLockdown(): Boolean = false
        override fun alwaysOnVpnLockdownAllowlist(): Set<String> = emptySet()
        override fun setAlwaysOnVpnPackage(
            packageName: String?,
            lockdown: Boolean,
            lockdownAllowlist: Set<String>,
        ) = Unit
        override fun isUninstallBlocked(packageName: String): Boolean = false
        override fun setUninstallBlocked(packageName: String, blocked: Boolean) = Unit
        override fun isApplicationHidden(packageName: String): Boolean = false
        override fun setApplicationHidden(packageName: String, hidden: Boolean): Boolean = false
        override fun permittedInputMethods(): Set<String>? = null
        override fun setPermittedInputMethods(packageNames: Set<String>?): Boolean = false
        override fun isBackupServiceEnabled(): Boolean = true
        override fun setBackupServiceEnabled(enabled: Boolean) = Unit
        override fun keyguardDisabledFeatures(): Int = 0
        override fun setKeyguardDisabledFeatures(features: Int) = Unit
        override fun permissionGrantState(packageName: String, permission: String): Int = 0
        override fun setPermissionGrantState(
            packageName: String,
            permission: String,
            grantState: Int,
        ): Boolean = false
    }
}
