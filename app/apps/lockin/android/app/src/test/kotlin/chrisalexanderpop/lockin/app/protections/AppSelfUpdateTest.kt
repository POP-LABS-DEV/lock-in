package chrisalexanderpop.lockin.app.protections

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class AppSelfUpdateTest {
    private val validSha = "a".repeat(64)
    private val sampleManifest = """
        {
          "schema": 1,
          "version": "2.0.1",
          "versionCode": 5,
          "assets": {
            "android_apk": {
              "name": "lockin-android-2.0.1.apk",
              "sha256": "$validSha",
              "size": 123456
            }
          }
        }
    """.trimIndent()

    @Test
    fun rejectsMalformedManifestJson() {
        assertNull(AppSelfUpdate.parseAndroidManifest("{not-json"))
        assertNull(AppSelfUpdate.parseAndroidManifest("""{"version":"2.0.1"}"""))
    }

    @Test
    fun parsesValidAndroidManifest() {
        val parsed = AppSelfUpdate.parseAndroidManifest(sampleManifest)
        assertNotNull(parsed)
        assertEquals("2.0.1", parsed!!.version)
        assertEquals(5L, parsed.versionCode)
        assertEquals(validSha, parsed.apkSha256)
        assertEquals(123456L, parsed.apkSize)
    }

    @Test
    fun rejectsWhenProtectAppOverwriteIsOn() {
        val parsed = AppSelfUpdate.parseAndroidManifest(sampleManifest)
        val result = AppSelfUpdate.validatePreconditions(
            protectAppOverwrite = true,
            currentVersionCode = 4L,
            manifest = parsed,
            actualSha256 = validSha,
            archivePackageName = "chrisalexanderpop.lockin.app",
            expectedPackageName = "chrisalexanderpop.lockin.app",
            archiveVersionCode = 5L,
            signingCertMatches = true,
        )
        assertNotNull(result)
        assertEquals("blocked_overwrite", result!!.status)
    }

    @Test
    fun rejectsDowngradeAndChecksumAndPackageAndCertMismatches() {
        val parsed = AppSelfUpdate.parseAndroidManifest(sampleManifest)
        // Downgrade / equal
        val eq = AppSelfUpdate.validatePreconditions(
            protectAppOverwrite = false,
            currentVersionCode = 5L,
            manifest = parsed,
            actualSha256 = validSha,
            archivePackageName = "chrisalexanderpop.lockin.app",
            expectedPackageName = "chrisalexanderpop.lockin.app",
            archiveVersionCode = 5L,
            signingCertMatches = true,
        )
        assertEquals("failed", eq?.status)

        // Checksum mismatch
        val badSha = AppSelfUpdate.validatePreconditions(
            protectAppOverwrite = false,
            currentVersionCode = 4L,
            manifest = parsed,
            actualSha256 = "b".repeat(64),
            archivePackageName = "chrisalexanderpop.lockin.app",
            expectedPackageName = "chrisalexanderpop.lockin.app",
            archiveVersionCode = 5L,
            signingCertMatches = true,
        )
        assertEquals("failed", badSha?.status)

        // Package mismatch
        val badPkg = AppSelfUpdate.validatePreconditions(
            protectAppOverwrite = false,
            currentVersionCode = 4L,
            manifest = parsed,
            actualSha256 = validSha,
            archivePackageName = "com.other.app",
            expectedPackageName = "chrisalexanderpop.lockin.app",
            archiveVersionCode = 5L,
            signingCertMatches = true,
        )
        assertEquals("failed", badPkg?.status)

        // Cert mismatch
        val badCert = AppSelfUpdate.validatePreconditions(
            protectAppOverwrite = false,
            currentVersionCode = 4L,
            manifest = parsed,
            actualSha256 = validSha,
            archivePackageName = "chrisalexanderpop.lockin.app",
            expectedPackageName = "chrisalexanderpop.lockin.app",
            archiveVersionCode = 5L,
            signingCertMatches = false,
        )
        assertEquals("failed", badCert?.status)
    }

    @Test
    fun acceptsValidStrictUpgradeWhenOverwriteProtectionIsOff() {
        val parsed = AppSelfUpdate.parseAndroidManifest(sampleManifest)
        val result = AppSelfUpdate.validatePreconditions(
            protectAppOverwrite = false,
            currentVersionCode = 4L,
            manifest = parsed,
            actualSha256 = validSha.uppercase(),
            archivePackageName = "chrisalexanderpop.lockin.app",
            expectedPackageName = "chrisalexanderpop.lockin.app",
            archiveVersionCode = 5L,
            signingCertMatches = true,
        )
        assertNull(result)
    }

    @Test
    fun mapsPackageInstallerTerminalOutcomesCleanly() {
        val ok = AppSelfUpdate.mapSessionOutcome(android.content.pm.PackageInstaller.STATUS_SUCCESS, null)
        assertEquals("installed", ok.status)

        val cancelled = AppSelfUpdate.mapSessionOutcome(
            android.content.pm.PackageInstaller.STATUS_FAILURE_ABORTED,
            "User cancelled",
        )
        assertEquals("cancelled", cancelled.status)

        val conflict = AppSelfUpdate.mapSessionOutcome(
            android.content.pm.PackageInstaller.STATUS_FAILURE_CONFLICT,
            null,
        )
        assertEquals("failed", conflict.status)
    }
}
