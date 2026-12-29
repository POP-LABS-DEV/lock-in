package dev.lockin.enforcer

import java.io.File

/** Keeps the on-device vision catalog aligned with the APK asset. */
internal object ScreenCatalog {
    /** Rust and Android both cache by catalog mtime, including when only a weight changed. */
    fun refresh(asset: ByteArray, dest: File, weightsChanged: Boolean = false): Boolean {
        if (asset.isEmpty()) return false
        dest.parentFile?.mkdirs()
        if (!weightsChanged && dest.isFile && dest.readBytes().contentEquals(asset)) return false
        val old = dest.lastModified()
        val temp = File.createTempFile("models-", ".tmp", dest.parentFile)
        try {
            temp.writeBytes(asset)
            if (temp.lastModified() == old) {
                check(temp.setLastModified(old + 1_000) && temp.lastModified() != old)
            }
            replaceAtomic(temp, dest)
            return true
        } finally {
            temp.delete()
        }
    }
}
