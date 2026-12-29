package dev.lockin.enforcer

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.lockin_ffi.CoreException
import java.io.File

class PassStoreVaultTest {

    private fun tempDir(): File {
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-pass-vault-${System.nanoTime()}")
        check(dir.mkdirs())
        return dir
    }

    @Test
    fun testRoundtripSealingAndUnsealing() {
        val dir = tempDir()
        try {
            val vault = PassStoreVault(dir)
            val data = "test pass storage secret data 12345".toByteArray()

            val sealed = vault.seal(data)
            assertTrue(sealed.isNotEmpty())

            val unsealed = vault.unseal(sealed)
            assertArrayEquals(data, unsealed)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun testVaultKeyPersistsAcrossVaultInstances() {
        val dir = tempDir()
        try {
            val vault1 = PassStoreVault(dir)
            val key1 = vault1.getOrCreateVaultKey()

            val vault2 = PassStoreVault(dir)
            val key2 = vault2.getOrCreateVaultKey()

            assertArrayEquals(key1, key2)

            val data = "persisted secret".toByteArray()
            val sealed = vault1.seal(data)
            val unsealed = vault2.unseal(sealed)
            assertArrayEquals(data, unsealed)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun testSequenceMonotonicityAcrossCycles() {
        val dir = tempDir()
        try {
            val vault = PassStoreVault(dir)
            assertEquals(0L, vault.getMonotonicSeq())

            for (i in 1L..5L) {
                val data = "cycle $i".toByteArray()
                vault.seal(data)
                assertEquals(i, vault.getMonotonicSeq())
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun testBitFlipTamperingRejectsFailClosed() {
        val dir = tempDir()
        try {
            val vault = PassStoreVault(dir)
            val data = "authentic pass payload".toByteArray()
            val sealed = vault.seal(data)

            val tampered = sealed.clone()
            tampered[tampered.size - 1] = (tampered[tampered.size - 1].toInt() xor 0x01).toByte()

            try {
                vault.unseal(tampered)
                fail("Tampered ciphertext must fail closed")
            } catch (e: CoreException.Transition) {
                assertTrue(e.reason == "tampered_pass_store" || e.reason == "rollback_detected")
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun testRollbackReplayFailsClosed() {
        val dir = tempDir()
        try {
            val vault = PassStoreVault(dir)
            val data1 = "pass state v1".toByteArray()
            val sealed1 = vault.seal(data1)
            assertEquals(1L, vault.getMonotonicSeq())

            val data2 = "pass state v2".toByteArray()
            val sealed2 = vault.seal(data2)
            assertEquals(2L, vault.getMonotonicSeq())

            assertArrayEquals(data2, vault.unseal(sealed2))

            try {
                vault.unseal(sealed1)
                fail("Replaying older pass sequence must be rejected with rollback_detected")
            } catch (e: CoreException.Transition) {
                assertEquals("rollback_detected", e.reason)
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun testFileSealingAndUnsealing() {
        val dir = tempDir()
        try {
            val vault = PassStoreVault(dir)
            val file = File(dir, "policy_night_runtime.sealed")
            val data = "direct file storage content".toByteArray()

            vault.sealFile(file, data)
            assertTrue(file.exists())

            val unsealed = vault.unsealFile(file)
            assertArrayEquals(data, unsealed)
        } finally {
            dir.deleteRecursively()
        }
    }
}
