package dev.lockin.enforcer

import android.content.pm.PackageInstaller
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ShizukuInstallTest {
    @Test
    fun theReleaseListPointsAtTheOfficialApk() {
        val json = """
            {"assets":[
              {"browser_download_url":"https://evil.example/shizuku-v1-release.apk"},
              {"browser_download_url":"https://github.com/RikkaApps/Shizuku/releases/download/v13.6.0/shizuku-v13.6.0.r1086.2650830c-release.apk.idsig"},
              {"browser_download_url":"https://github.com/RikkaApps/Shizuku/releases/download/v13.6.0/shizuku-v13.6.0.r1086.2650830c-release.apk"}
            ]}
        """.trimIndent()
        assertEquals(
            "https://github.com/RikkaApps/Shizuku/releases/download/v13.6.0/shizuku-v13.6.0.r1086.2650830c-release.apk",
            shizukuReleaseApkUrl(json),
        )
    }

    @Test
    fun aReleaseUrlWithADotDotOrAnotherHostIsRejected() {
        assertNull(
            shizukuReleaseApkUrl(
                """{"assets":[{"browser_download_url":"https://github.com/RikkaApps/Shizuku/releases/download/v1/../../shizuku-v1-release.apk"}]}""",
            ),
        )
        assertNull(
            shizukuReleaseApkUrl(
                """{"assets":[{"browser_download_url":"https://github.com.evil.test/RikkaApps/Shizuku/releases/download/v1/shizuku-v1-release.apk"}]}""",
            ),
        )
        assertNull(shizukuReleaseApkUrl("{}"))
        assertNull(
            shizukuReleaseApkUrl(
                """https://github.com/RikkaApps/Shizuku/releases/download/v13.6.0/shizuku-v13.6.0.r1086.2650830c-release.apk""",
            ),
        )
        assertEquals(
            "268b5590e868fb08bae7e0ac413564cd1ff88f5ccff74af9dbd0dc918e30db30",
            SHIZUKU_SIGNING_CERT_SHA256,
        )
        assertFalse(shizukuDownloadHost("play.google.com"))
        assertTrue(shizukuDownloadHost("objects.githubusercontent.com"))
    }

    @Test
    fun setupCopyFollowsTheInstall() {
        val idle = ShizukuSetup()
        assertEquals(
            "Optional. Lock-In downloads Shizuku and installs it so Namida and Download Protection can reach app folders.",
            shizukuSetupDetail(ready = false, installed = false, deviceOwner = true, setup = idle),
        )
        assertEquals(
            "Downloading Shizuku.",
            shizukuSetupDetail(
                ready = false,
                installed = false,
                deviceOwner = true,
                setup = ShizukuSetup(ShizukuSetupPhase.Downloading),
            ),
        )
        assertEquals(
            "Installing Shizuku.",
            shizukuSetupDetail(
                ready = false,
                installed = false,
                deviceOwner = true,
                setup = ShizukuSetup(ShizukuSetupPhase.Installing),
            ),
        )
        assertEquals(
            "Shizuku is installed. Open it and start the service. Device Owner grants access automatically.",
            shizukuSetupDetail(ready = false, installed = true, deviceOwner = true, setup = idle),
        )
        assertEquals(
            "Shizuku is running and Lock-In can use it for Namida and Download Protection.",
            shizukuSetupDetail(
                ready = true,
                installed = true,
                deviceOwner = true,
                setup = ShizukuSetup(ShizukuSetupPhase.Downloading),
            ),
        )
    }

    @Test
    fun installFailuresStayShort() {
        assertEquals(
            "Shizuku install was cancelled.",
            shizukuInstallFailure(PackageInstaller.STATUS_FAILURE_ABORTED),
        )
        assertEquals(
            "Not enough space to install Shizuku.",
            shizukuInstallFailure(PackageInstaller.STATUS_FAILURE_STORAGE),
        )
        assertEquals(
            "Shizuku did not install. Tap Install to try again.",
            shizukuInstallFailure(PackageInstaller.STATUS_FAILURE),
        )
    }

    @Test
    fun theManifestMustNameShizuku() {
        val apk = File.createTempFile("shizuku-", ".apk")
        writeManifest(apk, "other.app")
        assertTrue(looksLikeZip(apk))
        assertFalse(apkNamesShizuku(apk))
        writeManifest(apk, ShizukuAccess.MANAGER_PACKAGE)
        assertTrue(apkNamesShizuku(apk))
        writeManifest(apk, "moe.shizuku.manager")
        assertFalse(apkNamesShizuku(apk))
        apk.delete()
    }

    private fun writeManifest(apk: File, packageName: String) {
        ZipOutputStream(apk.outputStream()).use { zip ->
            zip.putNextEntry(ZipEntry("AndroidManifest.xml"))
            zip.write(packageName.toByteArray(Charsets.UTF_16LE))
            zip.closeEntry()
        }
    }
}
