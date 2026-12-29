package dev.lockin.enforcer

import android.app.role.RoleManager
import dev.lockin.proto.builtin.v1.AppsConfig
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EssentialAppsTest {
    @Test
    fun dialerAndSmsHoldersAndTheSystemPhoneAreEssential() {
        val asked = mutableListOf<String>()
        val merged = mergeEssentialApps(
            seed = listOf("com.android.dialer", "com.android.launcher3"),
            roleHolders = { role ->
                asked += role
                when (role) {
                    RoleManager.ROLE_DIALER -> listOf("com.google.android.dialer")
                    RoleManager.ROLE_SMS -> listOf("com.google.android.apps.messaging")
                    RoleManager.ROLE_EMERGENCY -> listOf("com.google.android.apps.safetyhub")
                    RoleManager.ROLE_HOME -> listOf("com.android.launcher3")
                    RoleManager.ROLE_WALLET -> listOf(GOOGLE_WALLET)
                    else -> listOf("com.android.chrome")
                }
            },
            phoneInstalled = true,
        )
        assertEquals(
            listOf(
                RoleManager.ROLE_DIALER,
                RoleManager.ROLE_SMS,
                RoleManager.ROLE_EMERGENCY,
                RoleManager.ROLE_HOME,
                RoleManager.ROLE_WALLET,
            ),
            asked,
        )
        assertFalse(asked.contains(RoleManager.ROLE_BROWSER))
        assertEquals(
            listOf(
                "com.android.dialer",
                "com.android.launcher3",
                "com.google.android.dialer",
                "com.google.android.apps.messaging",
                "com.google.android.apps.safetyhub",
                GOOGLE_WALLET,
                "com.android.phone",
            ),
            merged,
        )
        assertFalse(merged.contains("com.android.chrome"))
        assertFalse(merged.contains("*"))
    }

    @Test
    fun homeAndWalletStayPinnedWhenARuleWouldNameThem() {
        val asked = mutableListOf<String>()
        val pinned = mergePinnedApps(
            seed = listOf("com.android.launcher3", "chrisalexanderpop.lockin.app"),
            roleHolders = { role ->
                asked += role
                when (role) {
                    RoleManager.ROLE_HOME -> listOf("com.lawnchair.lawnchair")
                    RoleManager.ROLE_WALLET -> listOf("com.custom.wallet")
                    else -> emptyList()
                }
            },
            walletInstalled = true,
            lockInPackage = "chrisalexanderpop.lockin.app",
            installed = { it == "com.android.launcher3" },
        )
        assertEquals(
            listOf(RoleManager.ROLE_HOME, RoleManager.ROLE_WALLET, RoleManager.ROLE_EMERGENCY),
            asked,
        )
        assertEquals(
            listOf(
                "chrisalexanderpop.lockin.app",
                "dev.lockin.app",
                "com.lawnchair.lawnchair",
                "com.custom.wallet",
                GOOGLE_WALLET,
                "com.android.launcher3",
            ),
            pinned,
        )
        assertFalse(pinned.contains("com.android.chrome"))
    }

    @Test
    fun anInstalledBankStaysOpenUntilDismissedAndAUserAddStays() {
        val bank = "com.rbc.mobile.android"
        val added = "com.instagram.android"
        val curated = curatedOpenPackagesFromJson(
            """{"curatedOpenAppIds":["$bank","com.td"]}""",
        )
        assertEquals(listOf(bank, "com.td"), curated)
        val open = mergePinnedApps(
            seed = emptyList(),
            roleHolders = { emptyList() },
            walletInstalled = false,
            lockInPackage = "chrisalexanderpop.lockin.app",
            userOpen = listOf(added),
            installed = { it == bank || it == "com.android.systemui" },
            curated = curated,
        )
        assertTrue(open.contains(bank))
        assertTrue(open.contains(added))
        assertTrue(open.contains("chrisalexanderpop.lockin.app"))
        assertTrue(open.contains("dev.lockin.app"))
        assertTrue(open.contains("com.android.systemui"))
        assertFalse(open.contains("com.android.chrome"))
        assertFalse(open.contains("com.td"))

        val dismissed = mergePinnedApps(
            seed = listOf(bank, "chrisalexanderpop.lockin.app"),
            roleHolders = { emptyList() },
            walletInstalled = false,
            lockInPackage = "chrisalexanderpop.lockin.app",
            dismissed = listOf(bank, "chrisalexanderpop.lockin.app"),
            installed = { it == bank },
            curated = curated,
        )
        assertFalse(dismissed.contains(bank))
        assertTrue(dismissed.contains("chrisalexanderpop.lockin.app"))
        assertTrue(dismissed.contains("dev.lockin.app"))
    }

    @Test
    fun anEmptyRoleLookupDoesNotOpenEveryPackage() {
        val merged = mergeEssentialApps(
            seed = listOf("com.android.dialer"),
            roleHolders = { emptyList() },
            phoneInstalled = false,
        )
        assertEquals(listOf("com.android.dialer"), merged)
        assertFalse(merged.contains("*"))
        assertFalse(merged.contains(SYSTEM_PHONE))
    }

    @Test
    fun aFailedRoleLookupKeepsTheSeedAndAnInstalledPhone() {
        val merged = mergeEssentialApps(
            seed = listOf("com.android.emergency", "com.android.launcher3"),
            roleHolders = { throw IllegalStateException("hidden") },
            phoneInstalled = true,
        )
        assertEquals(
            listOf("com.android.emergency", "com.android.launcher3", SYSTEM_PHONE),
            merged,
        )
    }

    @Test
    fun theBundleKeepsOtherAppConfigAndOmitsAMissingPhone() {
        val seed = AppsConfig.newBuilder()
            .addEssentialAppIds("com.android.launcher3")
            .setDropBlockedNotifications(true)
            .build()
        val encoded = PolicyBundle.newBuilder()
            .setApps(seed)
            .build()
            .toByteArray()
        val merged = bundleWithEssentialApps(encoded) { ids ->
            mergeEssentialApps(
                ids,
                roleHolders = { role ->
                    when (role) {
                        RoleManager.ROLE_DIALER -> listOf("com.google.android.dialer")
                        RoleManager.ROLE_SMS -> listOf("com.google.android.apps.messaging")
                        else -> emptyList()
                    }
                },
                phoneInstalled = false,
            )
        }
        val config = PolicyBundle.parseFrom(merged).apps
        assertEquals(
            listOf(
                "com.android.launcher3",
                "com.google.android.dialer",
                "com.google.android.apps.messaging",
            ),
            config.essentialAppIdsList,
        )
        assertFalse(config.essentialAppIdsList.contains(SYSTEM_PHONE))
        assertFalse(config.essentialAppIdsList.contains("com.android.chrome"))
        assertTrue(config.dropBlockedNotifications)
    }
}
