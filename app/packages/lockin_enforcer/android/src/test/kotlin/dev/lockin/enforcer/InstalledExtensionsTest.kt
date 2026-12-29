package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.ExtensionOrigin
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.extension.v1.InstalledExtensionSet
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class InstalledExtensionsTest {
    @Test
    fun aMissingSideFileLeavesTheBundle() {
        val dir = tempDir()
        try {
            PolicyBundleFile.write(dir, startup().toByteArray())
            val after = PolicyBundle.parseFrom(reapplyInstalledExtensions(dir))
            assertEquals(3, after.revision)
            assertEquals(1, after.extensionsCount)
            assertEquals("lockin.builtin.context", after.getExtensions(0).manifest.id)
            assertFalse(File(dir, INSTALLED_EXTENSIONS_NAME).exists())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun reapplyPutsUserRowsBackAndSkipsBuiltins() {
        val dir = tempDir()
        try {
            PolicyBundleFile.write(dir, startup().toByteArray())
            File(dir, INSTALLED_EXTENSIONS_NAME).writeBytes(sideFile().toByteArray())

            val after = PolicyBundle.parseFrom(reapplyInstalledExtensions(dir))

            assertEquals(4, after.revision)
            assertEquals(2, after.extensionsCount)
            assertEquals(1, after.extensionsList.count { it.manifest.id == "lockin.builtin.context" })
            val basic = after.extensionsList.first { it.manifest.id == "lock-in.extension.list.basic" }
            assertEquals(true, basic.enabled)
            assertEquals(ExtensionOrigin.EXTENSION_ORIGIN_USER, basic.manifest.origin)
        } finally {
            dir.deleteRecursively()
        }
    }

    private fun startup(): PolicyBundle = PolicyBundle.newBuilder()
        .setRevision(3)
        .addExtensions(builtin("lockin.builtin.context", "Place"))
        .build()

    private fun sideFile(): InstalledExtensionSet = InstalledExtensionSet.newBuilder()
        .addExtensions(builtin("lockin.builtin.context", "Place"))
        .addExtensions(
            InstalledExtension.newBuilder()
                .setEnabled(true)
                .setManifest(
                    ExtensionManifest.newBuilder()
                        .setId("lock-in.extension.list.basic")
                        .setVersion("1")
                        .setDisplayName("Basic")
                        .setOrigin(ExtensionOrigin.EXTENSION_ORIGIN_USER),
                ),
        )
        .build()

    private fun builtin(id: String, name: String): InstalledExtension =
        InstalledExtension.newBuilder()
            .setEnabled(true)
            .setManifest(
                ExtensionManifest.newBuilder()
                    .setId(id)
                    .setVersion("1")
                    .setDisplayName(name)
                    .setOrigin(ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN),
            )
            .build()

    private fun tempDir(): File {
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-installed-${System.nanoTime()}")
        check(dir.mkdirs())
        return dir
    }
}
