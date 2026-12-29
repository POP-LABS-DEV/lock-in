package chrisalexanderpop.lockin.app.protections

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidProtectionsApplierTest {
    private val level = "level-high"
    private val now = 1_700_000_000_000L
    private val lockIn = "chrisalexanderpop.lockin.app"
    private val keptApp = "com.example.keep"

    @Test
    fun turningFlagsOnDoesNotNeedAGrant() {
        val port = FakePolicy()
        val result = apply(port, allOn(), grant = null)

        assertTrue(result.refused.isEmpty())
        assertEquals(
            listOf(
                ProtectionFlag.PERMITTED_ACCESSIBILITY,
                ProtectionFlag.BLOCK_USER_CONTROL,
                ProtectionFlag.FREEZE_INSTALLS,
                ProtectionFlag.BLOCK_WORK_PROFILE,
                ProtectionFlag.BLOCK_CLONE_PROFILE,
                ProtectionFlag.BLOCK_PRIVATE_SPACE,
                ProtectionFlag.BLOCK_ADD_USER,
                ProtectionFlag.REQUIRE_VPN,
                ProtectionFlag.PREVENT_UNINSTALL,
                ProtectionFlag.LOCK_ADB,
                ProtectionFlag.BLOCK_SAFE_BOOT,
                ProtectionFlag.BLOCK_FACTORY_RESET,
                ProtectionFlag.LOCK_DATE_TIME,
                ProtectionFlag.BLOCK_USB_FILE_TRANSFER,
                ProtectionFlag.UNINSTALL_PROTECTED_APPS,
                ProtectionFlag.DISABLE_TRUST_AGENTS,
                ProtectionFlag.BLOCK_USER_CREDENTIALS,
            ),
            result.applied,
        )
        assertTrue(result.unsupported.isEmpty())
        assertEquals(setOf(lockIn, "com.example.talkback"), port.accessibility)
        assertEquals(setOf(lockIn), port.userControl)
        assertEquals(UserRestrictionKeys.freezeInstalls, port.restrictions.filter { it in UserRestrictionKeys.freezeInstalls }.toSet())
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_MANAGED_PROFILE))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_CLONE_PROFILE))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_PRIVATE_PROFILE))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_USER))
        assertEquals(lockIn, port.alwaysOn)
        assertTrue(port.lockdown)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_ACCESSIBILITY))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.DEBUGGING_FEATURES))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.SAFE_BOOT))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.FACTORY_RESET))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_DATE_TIME))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.USB_FILE_TRANSFER))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_CREDENTIALS))
        assertTrue(port.isUninstallBlocked(lockIn))
        assertTrue(port.isUninstallBlocked(keptApp))
        assertEquals(KeyguardFeatureBits.DISABLE_TRUST_AGENTS, port.keyguardFeatures)
    }

    @Test
    fun aLeftoverAccessibilityConfigRestrictionIsCleared() {
        val port = FakePolicy().apply {
            restrictions += UserRestrictionKeys.CONFIG_ACCESSIBILITY
        }
        apply(port, allOn(), grant = null)
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_ACCESSIBILITY))
    }

    @Test
    fun turningFlagsOffWithoutAGrantChangesNothing() {
        val port = locked()
        val result = apply(port, HighValueProtections(), grant = null)

        assertTrue(result.applied.isEmpty())
        assertEquals(loosenedFlags(), result.refused.map { it.flag })
        assertTrue(result.refused.all { it.reason == RefuseReason.MISSING_GRANT })
        assertEquals(locked().accessibility, port.accessibility)
        assertEquals(setOf(lockIn), port.userControl)
        assertEquals(locked().restrictions, port.restrictions)
        assertEquals(lockIn, port.alwaysOn)
        assertTrue(port.lockdown)
    }

    @Test
    fun looseningAddUserWithANullGrantLeavesItSet() {
        val port = FakePolicy().apply {
            restrictions += UserRestrictionKeys.ADD_USER
        }
        val result = apply(port, HighValueProtections(), grant = null)

        assertTrue(result.applied.isEmpty())
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.BLOCK_ADD_USER, RefuseReason.MISSING_GRANT)),
            result.refused,
        )
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_USER))
    }

    @Test
    fun aLiveGrantForThisLevelClearsFlags() {
        val port = locked()
        val result = apply(port, HighValueProtections(), grant = liveGrant())

        assertTrue(result.refused.isEmpty())
        assertEquals(loosenedFlags(), result.applied)
        assertTrue(port.isUninstallBlocked(lockIn))
        assertTrue(port.isUninstallBlocked(keptApp))
        assertEquals(0, port.keyguardFeatures)
        assertEquals(null, port.accessibility)
        assertTrue(port.userControl.isEmpty())
        assertTrue(port.restrictions.isEmpty())
        assertEquals(null, port.alwaysOn)
        assertFalse(port.lockdown)
    }

    @Test
    fun aGrantForAnotherLevelDoesNotLoosen() {
        val port = locked()
        val result = apply(port, HighValueProtections(), grant = liveGrant(levelId = "other"))

        assertTrue(result.applied.isEmpty())
        assertTrue(result.refused.all { it.reason == RefuseReason.GRANT_LEVEL })
        assertEquals(setOf(lockIn), port.userControl)
    }

    @Test
    fun anExpiredOrFutureGrantDoesNotLoosen() {
        val expired = apply(locked(), HighValueProtections(), grant = liveGrant(endsAt = now))
        val future = apply(locked(), HighValueProtections(), grant = liveGrant(startsAt = now + 1))

        assertTrue(expired.refused.all { it.reason == RefuseReason.GRANT_WINDOW })
        assertTrue(future.refused.all { it.reason == RefuseReason.GRANT_WINDOW })
    }

    @Test
    fun addingAnAccessibilityPackageNeedsAGrantRemovingOneDoesNot() {
        val port = FakePolicy().apply {
            accessibility = setOf(lockIn, "org.old.service")
        }
        val result = apply(
            port,
            allOn(extraAccessibilityPackages = setOf("org.new.service")),
            grant = null,
        )

        assertEquals(setOf(lockIn), port.accessibility)
        assertEquals(listOf(ProtectionFlag.PERMITTED_ACCESSIBILITY), result.refused.map { it.flag })
        assertTrue(result.applied.contains(ProtectionFlag.PERMITTED_ACCESSIBILITY))
    }

    @Test
    fun aLiveGrantCanWidenTheAccessibilityListAndStillKeepsLockIn() {
        val port = FakePolicy().apply { accessibility = setOf(lockIn) }
        val result = apply(
            port,
            HighValueProtections(
                restrictAccessibility = true,
                extraAccessibilityPackages = setOf("org.new.service", lockIn),
            ),
            grant = liveGrant(),
        )

        assertTrue(result.refused.isEmpty())
        assertEquals(setOf(lockIn, "org.new.service"), port.accessibility)
        assertEquals(
            listOf(
                ProtectionFlag.PERMITTED_ACCESSIBILITY,
            ),
            result.applied,
        )
    }

    @Test
    fun tighteningOneFlagStillAppliesWhenAnotherLoosenIsRefused() {
        val port = FakePolicy().apply {
            restrictions += UserRestrictionKeys.ADD_MANAGED_PROFILE
        }
        val result = apply(
            port,
            HighValueProtections(blockUserControl = true, blockWorkProfile = false),
            grant = null,
        )

        assertEquals(listOf(ProtectionFlag.BLOCK_USER_CONTROL), result.applied)
        assertEquals(listOf(ProtectionFlag.BLOCK_WORK_PROFILE), result.refused.map { it.flag })
        assertEquals(setOf(lockIn), port.userControl)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_MANAGED_PROFILE))
    }

    @Test
    fun turningTheVpnSlotOnNeedsNoGrantAndOffNeedsOne() {
        val port = FakePolicy()
        val on = apply(port, HighValueProtections(requireVpn = true), grant = null)

        assertTrue(on.refused.isEmpty())
        assertEquals(listOf(ProtectionFlag.REQUIRE_VPN), on.applied)
        assertEquals(lockIn, port.alwaysOn)
        assertTrue(port.lockdown)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_ACCESSIBILITY))

        val refused = apply(port, HighValueProtections(), grant = null)
        assertTrue(refused.applied.isEmpty())
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.REQUIRE_VPN, RefuseReason.MISSING_GRANT)),
            refused.refused,
        )
        assertEquals(lockIn, port.alwaysOn)
        assertTrue(port.lockdown)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))

        val cleared = apply(port, HighValueProtections(), grant = liveGrant())
        assertTrue(cleared.refused.isEmpty())
        assertEquals(listOf(ProtectionFlag.REQUIRE_VPN), cleared.applied)
        assertEquals(null, port.alwaysOn)
        assertFalse(port.lockdown)
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
    }

    @Test
    fun forceSlotOffDoesNotTakeTheSlotAndReleasesOnlyOurs() {
        val empty = FakePolicy()
        val skipped = apply(
            empty,
            HighValueProtections(requireVpn = true),
            grant = null,
            forceSlot = false,
        )
        assertTrue(skipped.applied.isEmpty())
        assertEquals(null, empty.alwaysOn)
        assertFalse(empty.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))

        val ours = locked()
        apply(ours, HighValueProtections(requireVpn = true), grant = null, forceSlot = false)
        assertEquals(null, ours.alwaysOn)
        assertFalse(ours.lockdown)
        assertFalse(ours.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))

        val other = FakePolicy().apply {
            alwaysOn = "com.other.vpn"
            lockdown = true
            restrictions += UserRestrictionKeys.CONFIG_VPN
        }
        apply(other, HighValueProtections(requireVpn = true), grant = null, forceSlot = false)
        assertEquals("com.other.vpn", other.alwaysOn)
        assertTrue(other.lockdown)
        assertTrue(other.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
    }

    @Test
    fun privateDnsLockAddsTheRestrictionAndRefusesToClearWithoutAGrant() {
        val port = FakePolicy()
        val on = apply(port, HighValueProtections(lockPrivateDns = true), grant = null)

        assertTrue(on.refused.isEmpty())
        assertEquals(listOf(ProtectionFlag.LOCK_PRIVATE_DNS), on.applied)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_PRIVATE_DNS))
        assertEquals(null, port.alwaysOn)

        val refused = apply(port, HighValueProtections(), grant = null)
        assertTrue(refused.applied.isEmpty())
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.LOCK_PRIVATE_DNS, RefuseReason.MISSING_GRANT)),
            refused.refused,
        )
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_PRIVATE_DNS))

        val cleared = apply(port, HighValueProtections(), grant = liveGrant())
        assertTrue(cleared.refused.isEmpty())
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_PRIVATE_DNS))
    }

    @Test
    fun privateDnsLockDoesNothingWhenNotDeviceOwner() {
        val port = FakePolicy()
        val result = applyHighValueProtections(
            port = port,
            levelId = level,
            desired = HighValueProtections(lockPrivateDns = true),
            grant = liveGrant(),
            nowUnixMs = now,
            lockInPackage = lockIn,
            isDeviceOwner = false,
        )

        assertFalse(result.deviceOwner)
        assertTrue(port.calls.isEmpty())
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_PRIVATE_DNS))
        assertEquals(RefuseReason.NOT_DEVICE_OWNER, result.refused.first().reason)
    }

    @Test
    fun offClearWithANullGrantRemovesWhatThisApplierSet() {
        val port = locked().apply {
            userControl = setOf(lockIn, "com.example.other")
            restrictions += "no_safe_boot"
            restrictions += UserRestrictionKeys.CONFIG_ACCESSIBILITY
        }
        val result = clearAppliedProtections(port, lockIn)

        assertTrue(result.deviceOwner)
        assertTrue(result.refused.isEmpty())
        assertEquals(null, port.accessibility)
        assertEquals(setOf("com.example.other"), port.userControl)
        assertEquals(
            setOf(
                UserRestrictionKeys.SAFE_BOOT,
                UserRestrictionKeys.DEBUGGING_FEATURES,
                UserRestrictionKeys.FACTORY_RESET,
                UserRestrictionKeys.CONFIG_DATE_TIME,
                UserRestrictionKeys.USB_FILE_TRANSFER,
                UserRestrictionKeys.CONFIG_CREDENTIALS,
            ),
            port.restrictions,
        )
        assertEquals(null, port.alwaysOn)
        assertFalse(port.lockdown)
        assertFalse(port.calls.any { it == "clearUserRestriction:no_safe_boot" })

        val otherVpn = locked().apply {
            alwaysOn = "com.other.vpn"
            lockdown = true
        }
        clearAppliedProtections(otherVpn, lockIn)
        assertEquals("com.other.vpn", otherVpn.alwaysOn)
        assertTrue(otherVpn.lockdown)
        assertTrue(otherVpn.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
    }

    @Test
    fun levelOffWithNetworkingEnabledClearsVpnLockWithoutStoppingService() {
        val port = locked()
        val engine = RecordingEngine()
        val result = applyProtectionOff(
            port = port,
            lockInPackage = lockIn,
            isDeviceOwner = true,
            networking = "enabled",
            engine = engine,
        )

        assertTrue(result.deviceOwner)
        assertEquals(null, port.alwaysOn)
        assertFalse(port.lockdown)
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
        assertTrue(port.calls.contains("setAlwaysOnVpnPackage"))
        assertTrue(engine.orders.isEmpty())
        assertEquals(null, port.accessibility)

        val outsider = locked()
        val quiet = RecordingEngine()
        val refused = applyProtectionOff(
            port = outsider,
            lockInPackage = lockIn,
            isDeviceOwner = false,
            networking = "enabled",
            engine = quiet,
        )
        assertFalse(refused.deviceOwner)
        assertTrue(outsider.calls.isEmpty())
        assertEquals(lockIn, outsider.alwaysOn)
        assertTrue(quiet.orders.isEmpty())

        val down = locked()
        val idle = RecordingEngine()
        applyProtectionOff(
            port = down,
            lockInPackage = lockIn,
            isDeviceOwner = true,
            networking = "disabled",
            engine = idle,
        )
        assertEquals(null, down.alwaysOn)
        assertFalse(down.lockdown)
        assertFalse(down.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
        assertTrue(idle.orders.isEmpty())

        val forced = locked()
        val forcedEngine = RecordingEngine()
        applyProtectionOff(
            port = forced,
            lockInPackage = lockIn,
            isDeviceOwner = true,
            networking = "disabled",
            engine = forcedEngine,
            forceSlot = true,
        )
        assertEquals(lockIn, forced.alwaysOn)
        assertTrue(forced.lockdown)
        assertTrue(forced.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
        assertEquals(null, forced.accessibility)
        assertTrue(forcedEngine.orders.isEmpty())
        assertTrue(protectionOffKeepsSlot("disabled", forceSlot = true))
        assertFalse(protectionOffKeepsSlot("enabled", forceSlot = false))
    }

    @Test
    fun offClearWhenNotDeviceOwnerWritesNothing() {
        val port = locked()
        val result = clearAppliedProtections(port, lockIn, isDeviceOwner = false)

        assertFalse(result.deviceOwner)
        assertTrue(port.calls.isEmpty())
        assertEquals(setOf(lockIn), port.userControl)
        assertEquals(lockIn, port.alwaysOn)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_PRIVATE_DNS))
        assertEquals(RefuseReason.NOT_DEVICE_OWNER, result.refused.first().reason)
    }

    @Test
    fun aFreezeInstallsLeaseClearsOnlyThoseThreeKeys() {
        val port = locked()
        val result = apply(port, heldLevel(), grant = liveGrant(reason = "FREEZE_INSTALLS"))

        assertEquals(listOf(ProtectionFlag.FREEZE_INSTALLS), result.applied)
        assertTrue(result.refused.isEmpty())
        assertTrue(UserRestrictionKeys.freezeInstalls.none { it in port.restrictions })
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_MANAGED_PROFILE))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_CLONE_PROFILE))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_PRIVATE_PROFILE))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_USER))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_PRIVATE_DNS))
        assertEquals(setOf(lockIn), port.userControl)
        assertEquals(setOf(lockIn), port.accessibility)
        assertEquals(lockIn, port.alwaysOn)
        assertTrue(port.lockdown)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.DEBUGGING_FEATURES))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.SAFE_BOOT))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.FACTORY_RESET))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_DATE_TIME))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.USB_FILE_TRANSFER))
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_CREDENTIALS))
        assertEquals(KeyguardFeatureBits.DISABLE_TRUST_AGENTS, port.keyguardFeatures)
        assertTrue(port.isUninstallBlocked(lockIn))
        assertTrue(port.isUninstallBlocked(keptApp))
    }

    @Test
    fun anExpiredLeaseOrANullGrantPutsFreezeInstallsBack() {
        val expiredPort = locked()
        apply(expiredPort, heldLevel(), grant = liveGrant(reason = "FREEZE_INSTALLS"))
        val expired = apply(
            expiredPort,
            heldLevel(),
            grant = liveGrant(reason = "FREEZE_INSTALLS", endsAt = now),
        )
        assertTrue(expired.applied.contains(ProtectionFlag.FREEZE_INSTALLS))
        assertTrue(UserRestrictionKeys.freezeInstalls.all { it in expiredPort.restrictions })

        val nullPort = locked()
        apply(nullPort, heldLevel(), grant = liveGrant(reason = "FREEZE_INSTALLS"))
        apply(nullPort, heldLevel(), grant = null)
        assertTrue(UserRestrictionKeys.freezeInstalls.all { it in nullPort.restrictions })
    }

    @Test
    fun deviceProtectionReasonWrongLevelAndASecondFlagStayRefused() {
        val deviceProtection = locked()
        val protection = apply(
            deviceProtection,
            heldLevel().copy(freezeInstalls = false),
            grant = liveGrant(reason = "device protection"),
        )
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.FREEZE_INSTALLS, RefuseReason.MISSING_GRANT)),
            protection.refused,
        )
        assertTrue(UserRestrictionKeys.freezeInstalls.all { it in deviceProtection.restrictions })

        val wrongLevel = locked()
        val wrong = apply(
            wrongLevel,
            heldLevel().copy(freezeInstalls = false),
            grant = liveGrant(levelId = "other", reason = "FREEZE_INSTALLS"),
        )
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.FREEZE_INSTALLS, RefuseReason.GRANT_LEVEL)),
            wrong.refused,
        )
        assertTrue(UserRestrictionKeys.freezeInstalls.all { it in wrongLevel.restrictions })

        val second = locked()
        val result = apply(
            second,
            heldLevel().copy(blockAddUser = false),
            grant = liveGrant(reason = "FREEZE_INSTALLS"),
        )
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.BLOCK_ADD_USER, RefuseReason.MISSING_GRANT)),
            result.refused,
        )
        assertTrue(result.applied.contains(ProtectionFlag.FREEZE_INSTALLS))
        assertTrue(UserRestrictionKeys.freezeInstalls.none { it in second.restrictions })
        assertTrue(second.restrictions.contains(UserRestrictionKeys.ADD_USER))
    }

    @Test
    fun aLiveGrantCanTurnOffOnlyTheFlagTheCallerMarkedOff() {
        val port = locked()
        val result = apply(port, heldLevel().copy(freezeInstalls = false), grant = liveGrant())

        assertTrue(result.refused.isEmpty())
        assertEquals(listOf(ProtectionFlag.FREEZE_INSTALLS), result.applied)
        assertTrue(UserRestrictionKeys.freezeInstalls.none { it in port.restrictions })
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_USER))
        assertEquals(lockIn, port.alwaysOn)
    }

    @Test
    fun aLeaseDoesNotTurnAFlagBackOnWhenTheLevelHasItOff() {
        val port = FakePolicy().apply {
            restrictions += UserRestrictionKeys.ADD_USER
        }
        val result = apply(
            port,
            HighValueProtections(freezeInstalls = false, blockAddUser = true),
            grant = liveGrant(reason = "FREEZE_INSTALLS", endsAt = now),
        )

        assertTrue(UserRestrictionKeys.freezeInstalls.none { it in port.restrictions })
        assertTrue(port.restrictions.contains(UserRestrictionKeys.ADD_USER))
        assertFalse(result.applied.contains(ProtectionFlag.FREEZE_INSTALLS))
    }

    @Test
    fun notDeviceOwnerWritesNothing() {
        val port = FakePolicy()
        val result = applyHighValueProtections(
            port = port,
            levelId = level,
            desired = allOn(),
            grant = liveGrant(),
            nowUnixMs = now,
            lockInPackage = lockIn,
            isDeviceOwner = false,
        )

        assertFalse(result.deviceOwner)
        assertTrue(result.applied.isEmpty())
        assertTrue(port.calls.isEmpty())
        assertTrue(result.unsupported.isEmpty())
        assertEquals(RefuseReason.NOT_DEVICE_OWNER, result.refused.first().reason)
    }

    @Test
    fun aCleanPortWithNothingRequestedLeavesTheRestAlone() {
        val port = FakePolicy()
        val result = apply(port, HighValueProtections(), grant = null)

        assertTrue(result.applied.isEmpty())
        assertTrue(result.refused.isEmpty())
        assertTrue(result.unsupported.isEmpty())
        assertTrue(port.calls.none { it.startsWith("addUserRestriction:no_") })
        assertTrue(port.calls.none { it.startsWith("setUninstallBlocked:") && it.endsWith(":true") })
        assertTrue(port.calls.none { it.startsWith("setApplicationHidden:") && it.endsWith(":true") })
        assertTrue(port.calls.none { it.startsWith("setPermittedInputMethods:") })
        assertTrue(port.calls.none { it == "setBackupServiceEnabled:false" })
        assertTrue(port.calls.none { it == "setPermissionGrantState:${PermissionGrantStates.GRANTED}" })
        assertEquals(0, port.keyguardFeatures and KeyguardFeatureBits.DISABLE_TRUST_AGENTS)
    }

    @Test
    fun aHeldDateTimeRestrictionNeedsAGrantToClear() {
        val port = FakePolicy().apply {
            restrictions += UserRestrictionKeys.CONFIG_DATE_TIME
        }
        val refused = apply(port, HighValueProtections(), grant = null)
        assertEquals(
            listOf(RefusedFlag(ProtectionFlag.LOCK_DATE_TIME, RefuseReason.MISSING_GRANT)),
            refused.refused,
        )
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_DATE_TIME))

        val other = apply(port, HighValueProtections(), grant = liveGrant(levelId = "other"))
        assertEquals(RefuseReason.GRANT_LEVEL, other.refused.single().reason)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_DATE_TIME))

        val expired = apply(port, HighValueProtections(), grant = liveGrant(endsAt = now))
        assertEquals(RefuseReason.GRANT_WINDOW, expired.refused.single().reason)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_DATE_TIME))

        val cleared = apply(port, HighValueProtections(), grant = liveGrant())
        assertTrue(cleared.refused.isEmpty())
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_DATE_TIME))
    }

    @Test
    fun splitScreenIsUnsupportedAndWritesNothing() {
        val port = FakePolicy()
        val result = apply(port, HighValueProtections(blockSplitScreen = true), grant = null)

        assertTrue(port.calls.isEmpty())
        assertEquals(listOf(BLOCK_SPLIT_SCREEN), result.unsupported)
        assertTrue(result.applied.isEmpty())
        assertTrue(result.refused.isEmpty())

        val off = apply(port, HighValueProtections(blockSplitScreen = false), grant = null)
        assertTrue(off.unsupported.isEmpty())
        assertTrue(port.calls.isEmpty())
    }

    @Test
    fun splitScreenStaysUnsupportedWhenNotDeviceOwner() {
        val port = FakePolicy()
        val on = applyHighValueProtections(
            port = port,
            levelId = level,
            desired = HighValueProtections(blockSplitScreen = true),
            grant = null,
            nowUnixMs = now,
            lockInPackage = lockIn,
            isDeviceOwner = false,
        )
        assertTrue(port.calls.isEmpty())
        assertEquals(listOf(BLOCK_SPLIT_SCREEN), on.unsupported)

        val off = applyHighValueProtections(
            port = port,
            levelId = level,
            desired = HighValueProtections(),
            grant = null,
            nowUnixMs = now,
            lockInPackage = lockIn,
            isDeviceOwner = false,
        )
        assertTrue(off.unsupported.isEmpty())
        assertTrue(port.calls.isEmpty())
    }

    @Test
    fun backupDisablesOnlyWhenTheFlagIsOnAndBackupIsEnabled() {
        val enabled = FakePolicy()
        val on = apply(enabled, HighValueProtections(disableBackupService = true), grant = null)
        assertEquals(listOf(ProtectionFlag.DISABLE_BACKUP_SERVICE), on.applied)
        assertEquals(listOf("setBackupServiceEnabled:false"), enabled.calls.filter { it.startsWith("setBackup") })
        assertFalse(enabled.backupEnabled)

        val alreadyOff = FakePolicy().apply { backupEnabled = false }
        val untouched = apply(alreadyOff, HighValueProtections(disableBackupService = false), grant = null)
        assertTrue(untouched.applied.isEmpty())
        assertTrue(alreadyOff.calls.none { it.startsWith("setBackup") })
    }

    @Test
    fun hiddenIdsSkipLockInHomeDialerAndBlank() {
        val port = FakePolicy()
        val home = "com.android.launcher"
        val dialer = "com.android.dialer"
        val result = apply(
            port,
            HighValueProtections(
                hiddenAppIds = setOf("com.example.hide", lockIn, home, dialer, " ", ""),
            ),
            grant = null,
            neverHide = setOf(home, dialer),
        )

        assertEquals(listOf(ProtectionFlag.HIDDEN_APPS), result.applied)
        assertEquals(listOf("setApplicationHidden:com.example.hide:true"), port.calls.filter { it.startsWith("setApplicationHidden:") })
        assertTrue(port.calls.none { it.endsWith(":false") && it.startsWith("setApplicationHidden:") })
        assertFalse(port.isApplicationHidden(lockIn))
        assertFalse(port.isApplicationHidden(home))
        assertTrue(port.isApplicationHidden("com.example.hide"))
    }

    @Test
    fun oneKeyboardIsSetAndAFalseReturnIsNotApplied() {
        val port = FakePolicy()
        val on = apply(
            port,
            HighValueProtections(permittedInputMethods = setOf("com.example.keyboard")),
            grant = null,
        )
        assertEquals(listOf(ProtectionFlag.PERMITTED_INPUT_METHODS), on.applied)
        assertEquals(setOf("com.example.keyboard"), port.inputMethods)

        val clean = FakePolicy()
        val empty = apply(clean, HighValueProtections(permittedInputMethods = emptySet()), grant = null)
        assertTrue(empty.applied.isEmpty())
        assertTrue(clean.calls.none { it.startsWith("setPermittedInputMethods:") })

        val rejected = FakePolicy().apply { acceptInputMethods = false }
        val failed = apply(
            rejected,
            HighValueProtections(permittedInputMethods = setOf("com.example.keyboard")),
            grant = null,
        )
        assertTrue(failed.applied.isEmpty())
        assertEquals(null, rejected.inputMethods)
    }

    @Test
    fun addingAKeyboardNeedsAGrantAndRemovingOneDoesNot() {
        val port = FakePolicy().apply {
            inputMethods = setOf("org.old.keyboard", "org.keep.keyboard")
        }
        val refused = apply(
            port,
            HighValueProtections(permittedInputMethods = setOf("org.keep.keyboard", "org.new.keyboard")),
            grant = null,
        )
        assertEquals(setOf("org.keep.keyboard"), port.inputMethods)
        assertEquals(listOf(ProtectionFlag.PERMITTED_INPUT_METHODS), refused.refused.map { it.flag })
        assertTrue(refused.applied.contains(ProtectionFlag.PERMITTED_INPUT_METHODS))
    }

    @Test
    fun permissionLockGrantsTheSuppliedPermission() {
        val port = FakePolicy()
        val on = apply(
            port,
            HighValueProtections(blockPermissionRemoval = true),
            grant = null,
            ownRuntimePermissions = setOf("android.permission.CAMERA"),
        )
        assertEquals(listOf(ProtectionFlag.BLOCK_PERMISSION_REMOVAL), on.applied)
        assertEquals(
            PermissionGrantStates.GRANTED,
            port.permissionGrantState(lockIn, "android.permission.CAMERA"),
        )

        val empty = FakePolicy()
        val skipped = apply(empty, HighValueProtections(blockPermissionRemoval = true), grant = null)
        assertTrue(skipped.applied.isEmpty())
        assertTrue(empty.calls.none { it.startsWith("setPermissionGrantState:") })
    }

    private fun apply(
        port: FakePolicy,
        desired: HighValueProtections,
        grant: LevelEditGrant?,
        ownRuntimePermissions: Set<String> = emptySet(),
        neverHide: Set<String> = emptySet(),
        forceSlot: Boolean = true,
    ) = applyHighValueProtections(
        port = port,
        levelId = level,
        desired = desired,
        grant = grant,
        nowUnixMs = now,
        lockInPackage = lockIn,
        ownRuntimePermissions = ownRuntimePermissions,
        neverHide = neverHide,
        forceSlot = forceSlot,
    )

    private fun allOn(extraAccessibilityPackages: Set<String> = setOf("com.example.talkback")) =
        HighValueProtections(
            restrictAccessibility = true,
            extraAccessibilityPackages = extraAccessibilityPackages,
            blockUserControl = true,
            freezeInstalls = true,
            blockWorkProfile = true,
            blockCloneProfile = true,
            blockPrivateSpace = true,
            blockAddUser = true,
            requireVpn = true,
            preventUninstall = true,
            lockAdb = true,
            blockSafeBoot = true,
            blockFactoryReset = true,
            lockDateTime = true,
            blockUsbFileTransfer = true,
            uninstallProtectedAppIds = setOf(keptApp),
            disableTrustAgents = true,
            blockUserCredentials = true,
        )

    private fun heldLevel() = HighValueProtections(
        restrictAccessibility = true,
        blockUserControl = true,
        freezeInstalls = true,
        blockWorkProfile = true,
        blockCloneProfile = true,
        blockPrivateSpace = true,
        blockAddUser = true,
        requireVpn = true,
        lockPrivateDns = true,
        preventUninstall = true,
        lockAdb = true,
        blockSafeBoot = true,
        blockFactoryReset = true,
        lockDateTime = true,
        blockUsbFileTransfer = true,
        uninstallProtectedAppIds = setOf(keptApp),
        disableTrustAgents = true,
        blockUserCredentials = true,
    )

    private fun loosenedFlags() = listOf(
        ProtectionFlag.PERMITTED_ACCESSIBILITY,
        ProtectionFlag.BLOCK_USER_CONTROL,
        ProtectionFlag.FREEZE_INSTALLS,
        ProtectionFlag.BLOCK_WORK_PROFILE,
        ProtectionFlag.BLOCK_CLONE_PROFILE,
        ProtectionFlag.BLOCK_PRIVATE_SPACE,
        ProtectionFlag.BLOCK_ADD_USER,
        ProtectionFlag.REQUIRE_VPN,
        ProtectionFlag.LOCK_PRIVATE_DNS,
        ProtectionFlag.LOCK_ADB,
        ProtectionFlag.BLOCK_SAFE_BOOT,
        ProtectionFlag.BLOCK_FACTORY_RESET,
        ProtectionFlag.LOCK_DATE_TIME,
        ProtectionFlag.BLOCK_USB_FILE_TRANSFER,
        ProtectionFlag.DISABLE_TRUST_AGENTS,
        ProtectionFlag.BLOCK_USER_CREDENTIALS,
    )

    private fun liveGrant(
        levelId: String = level,
        startsAt: Long = now - 1_000,
        endsAt: Long = now + 60_000,
        reason: String = "",
    ) = LevelEditGrant(levelId, startsAt, endsAt, reason)

    private fun locked(): FakePolicy = FakePolicy().apply {
        accessibility = setOf(lockIn)
        userControl = setOf(lockIn)
        restrictions += UserRestrictionKeys.freezeInstalls
        restrictions += UserRestrictionKeys.ADD_MANAGED_PROFILE
        restrictions += UserRestrictionKeys.ADD_CLONE_PROFILE
        restrictions += UserRestrictionKeys.ADD_PRIVATE_PROFILE
        restrictions += UserRestrictionKeys.ADD_USER
        restrictions += UserRestrictionKeys.CONFIG_VPN
        restrictions += UserRestrictionKeys.CONFIG_PRIVATE_DNS
        restrictions += UserRestrictionKeys.DEBUGGING_FEATURES
        restrictions += UserRestrictionKeys.SAFE_BOOT
        restrictions += UserRestrictionKeys.FACTORY_RESET
        restrictions += UserRestrictionKeys.CONFIG_DATE_TIME
        restrictions += UserRestrictionKeys.USB_FILE_TRANSFER
        restrictions += UserRestrictionKeys.CONFIG_CREDENTIALS
        uninstallBlocked += lockIn
        uninstallBlocked += keptApp
        keyguardFeatures = KeyguardFeatureBits.DISABLE_TRUST_AGENTS
        alwaysOn = lockIn
        lockdown = true
        allowlist = lockInVpnLockdownAllowlist()
    }
}

private class RecordingEngine : NetworkEngine {
    val orders = mutableListOf<String>()

    override fun stop() {
        orders += "stop"
    }

    override fun start() {
        orders += "start"
    }
}

private class FakePolicy : DevicePolicyPort {
    var accessibility: Set<String>? = null
    var userControl: Set<String> = emptySet()
    val restrictions = mutableSetOf<String>()
    var alwaysOn: String? = null
    var lockdown: Boolean = false
    val calls = mutableListOf<String>()

    override fun permittedAccessibilityPackages(): Set<String>? = accessibility

    override fun setPermittedAccessibilityPackages(packages: Set<String>?) {
        calls += "setPermittedAccessibilityServices"
        accessibility = packages
    }

    override fun userControlDisabledPackages(): Set<String> = userControl

    override fun setUserControlDisabledPackages(packages: Set<String>) {
        calls += "setUserControlDisabledPackages"
        userControl = packages
    }

    override fun hasUserRestriction(restriction: String): Boolean = restriction in restrictions

    override fun addUserRestriction(restriction: String) {
        calls += "addUserRestriction:$restriction"
        restrictions += restriction
    }

    override fun clearUserRestriction(restriction: String) {
        calls += "clearUserRestriction:$restriction"
        restrictions -= restriction
    }

    override fun alwaysOnVpnPackage(): String? = alwaysOn

    override fun alwaysOnVpnLockdown(): Boolean = lockdown

    override fun alwaysOnVpnLockdownAllowlist(): Set<String> = allowlist

    var allowlist: Set<String> = emptySet()

    override fun setAlwaysOnVpnPackage(
        packageName: String?,
        lockdown: Boolean,
        lockdownAllowlist: Set<String>,
    ) {
        calls += "setAlwaysOnVpnPackage"
        alwaysOn = packageName
        this.lockdown = lockdown
        allowlist = if (packageName == null) emptySet() else lockdownAllowlist
    }

    val uninstallBlocked = mutableSetOf<String>()
    val hidden = mutableSetOf<String>()
    var inputMethods: Set<String>? = null
    var acceptInputMethods = true
    var backupEnabled = true
    var keyguardFeatures = 0
    var acceptGrant = true
    private val grantStates = mutableMapOf<String, Int>()

    override fun isUninstallBlocked(packageName: String): Boolean = packageName in uninstallBlocked

    override fun setUninstallBlocked(packageName: String, blocked: Boolean) {
        calls += "setUninstallBlocked:$packageName:$blocked"
        if (blocked) uninstallBlocked += packageName else uninstallBlocked -= packageName
    }

    override fun isApplicationHidden(packageName: String): Boolean = packageName in hidden

    override fun setApplicationHidden(packageName: String, hidden: Boolean): Boolean {
        calls += "setApplicationHidden:$packageName:$hidden"
        if (hidden) this.hidden += packageName else this.hidden -= packageName
        return true
    }

    override fun permittedInputMethods(): Set<String>? = inputMethods

    override fun setPermittedInputMethods(packageNames: Set<String>?): Boolean {
        calls += "setPermittedInputMethods:${packageNames?.joinToString(",") ?: "null"}"
        if (!acceptInputMethods) return false
        inputMethods = packageNames
        return true
    }

    override fun isBackupServiceEnabled(): Boolean = backupEnabled

    override fun setBackupServiceEnabled(enabled: Boolean) {
        calls += "setBackupServiceEnabled:$enabled"
        backupEnabled = enabled
    }

    override fun keyguardDisabledFeatures(): Int = keyguardFeatures

    override fun setKeyguardDisabledFeatures(features: Int) {
        calls += "setKeyguardDisabledFeatures:$features"
        keyguardFeatures = features
    }

    override fun permissionGrantState(packageName: String, permission: String): Int =
        grantStates["$packageName:$permission"] ?: 0

    override fun setPermissionGrantState(
        packageName: String,
        permission: String,
        grantState: Int,
    ): Boolean {
        calls += "setPermissionGrantState:$grantState"
        if (!acceptGrant) return false
        grantStates["$packageName:$permission"] = grantState
        return true
    }
}
