package dev.lockin.v2.harness

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DumpParseTest {
    @Test
    fun deviceOwnerMatchesAdminComponentOnlyInsideDeviceOwnerBlock() {
        val dump = """
            Device Policy Manager Service:
              User 0:
                Profile Owner:
                  admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
                Device Owner:
                  admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
                  name=Lock-In
        """.trimIndent()
        assertTrue(isDeviceOwnerDump(dump))
        assertEquals(TARGET_PACKAGE, ownerPackage(deviceOwnerBlocks(dump).single()))
    }

    @Test
    fun shortComponentAndForeignPackageDoNotCountAsOwner() {
        val short = """
            Device Owner:
              admin=dev.lockin.v2/.harness.HarnessDeviceAdminReceiver
        """.trimIndent()
        assertTrue(isDeviceOwnerDump(short))

        val other = """
            Device Owner:
              package=dev.lockin.v2.harness
              admin=ComponentInfo{com.example.other/com.example.other.Admin}
        """.trimIndent()
        assertFalse(isDeviceOwnerDump(other))

        val profileOnly = """
            Profile Owner:
              admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
        """.trimIndent()
        assertFalse(isDeviceOwnerDump(profileOnly))
    }

    @Test
    fun accessibilityRequiresEnabledAndBound() {
        val both = """
            User state:
                 Bound services:{Service[dev.lockin.v2/.harness.HarnessAccessibilityService]}
                 Enabled services:{dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService}
        """.trimIndent()
        assertTrue(isHarnessA11yBound(both))

        val enabledOnly = """
            Enabled services:{dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService}
            Bound services:{}
        """.trimIndent()
        assertFalse(isHarnessA11yBound(enabledOnly))

        val block = """
            Service[dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService]
              enabled=true
              Bound: true
        """.trimIndent()
        assertTrue(isHarnessA11yBound(block))

        val api35 = """
            User state:
                 Bound services:{Service[label=lockin-harness-a11y, feedbackType[FEEDBACK_GENERIC]]}
                 Enabled services:{{dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService}}
        """.trimIndent()
        assertTrue(isHarnessA11yBound(api35))
    }

    @Test
    fun userRestrictionsParseBothDumpsAndRejectGarbage() {
        val user = """
            Users:
              UserInfo{0:Owner:c13} running
                Restrictions:
                  no_config_date_time
                  no_debugging_features
        """.trimIndent()
        assertEquals(setOf("no_config_date_time", "no_debugging_features"), parseUserRestrictions(user))

        val policy = """
            DEVICE POLICY
              Device Owner:
                admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
                User restrictions:
                  no_add_user
        """.trimIndent()
        assertEquals(setOf("no_add_user"), parseUserRestrictions(policy))

        val policyKeys = """
            DEVICE POLICY
              Device Owner:
                admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
              UserRestrictionPolicyKey userRestriction_no_install_apps
                Per-admin Policy:
                  BooleanPolicyValue { mValue= true }
                Resolved Policy (MostRestrictive):
                  BooleanPolicyValue { mValue= true }
              UserRestrictionPolicyKey userRestriction_no_add_user
                Per-admin Policy:
                  null
                Resolved Policy (MostRestrictive):
                  null
        """.trimIndent()
        assertEquals(setOf("no_install_apps"), parseUserRestrictions(policyKeys))

        val empty = """
            Users:
              UserInfo{0:Owner:c13}
                Restrictions:
        """.trimIndent()
        assertEquals(emptySet<String>(), parseUserRestrictions(empty))
        assertNull(parseUserRestrictions("Can't find service: user"))
        assertNull(parseUserRestrictions(""))
    }

    @Test
    fun permittedAccessibilityAndUserControlComeFromThePolicyDump() {
        val dump = """
            permittedAccessibilityServices=[dev.lockin.v2]
            DefaultPolicyKey userControlDisabledPackages
              PackageNameSetPolicyValue { [com.google.android.devicelockcontroller, dev.lockin.v2] }
        """.trimIndent()
        assertEquals(setOf("dev.lockin.v2"), permittedAccessibilityPackages(dump))
        assertEquals(
            setOf("com.google.android.devicelockcontroller", "dev.lockin.v2"),
            userControlDisabledPackages(dump),
        )
        assertEquals(emptySet<String>(), permittedAccessibilityPackages("permittedAccessibilityServices=[]"))
        assertNull(permittedAccessibilityPackages("no list"))
        assertNull(userControlDisabledPackages("no heading"))
    }

    @Test
    fun marksAndOutcomeLine() {
        val log = "11-02 21:00:00.000 I/LockInMark(1): LOCKIN_MARK kind=verdict id=corr-1 t=42\nnoise"
        val marks = parseMarks(log)
        assertEquals(1, marks.size)
        assertEquals("verdict", marks[0].kind)
        assertEquals("corr-1", marks[0].id)
        assertEquals(42L, marks[0].t)
        assertEquals(
            "LOCKIN_OUTCOME id=provision-smoke outcome=blocked reason=device owner missing",
            Outcome.line("provision-smoke", "blocked", "device owner\nmissing"),
        )
    }

    @Test
    fun usbFunctionLineIgnoresMtpWhenTheMaskIsAdbOnly() {
        val dump = """
            USB Device Manager:
              mCurrentFunctions: adb
              mCurrentFunctionsApplied: true
        """.trimIndent()
        assertEquals("adb", dev.lockin.v2.harness.scenario.currentUsbFunctions(dump))
        assertFalse(dev.lockin.v2.harness.scenario.usbFunctionsIncludeMtp("adb"))
        assertFalse(dev.lockin.v2.harness.scenario.usbFunctionsIncludeMtp("1"))
        assertTrue(dev.lockin.v2.harness.scenario.usbFunctionsIncludeMtp("mtp,adb"))
        assertTrue(dev.lockin.v2.harness.scenario.usbFunctionsIncludeMtp("0x5"))
        assertEquals(
            listOf("Can't add account"),
            dev.lockin.v2.harness.scenario.quotedTexts("""<node text="Can't add account" text=""/>"""),
        )
    }
}
