package dev.lockin.enforcer

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import java.io.File
import kotlin.math.max

private const val MAX_IMAGE_BYTES = 8 * 1024 * 1024
private const val LONG_EDGE = 1080

/** Writes [bytes] under device-protected `block-screen/` and returns the id. Empty means it was not stored. */
fun writeBlockScreenImage(context: Context, bytes: ByteArray): String {
    if (bytes.isEmpty() || bytes.size > MAX_IMAGE_BYTES) return ""
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return ""
    val id = "img" + java.lang.Long.toUnsignedString(System.nanoTime(), 36)
    if (!BlockLook.imageIdOk(id)) return ""
    val file = blockScreenFile(context, id, create = true) ?: return ""
    file.writeBytes(bytes)
    return id
}

/** Deletes one stored picture. A bad id or a missing file is a no-op. */
fun deleteBlockScreenImage(context: Context, id: String) {
    val file = blockScreenFile(context, id, create = false) ?: return
    if (file.isFile) file.delete()
}

internal fun decodeBlockImage(context: Context, id: String): Bitmap? {
    val file = blockScreenFile(context, id, create = false) ?: return null
    if (!file.isFile || file.length() > MAX_IMAGE_BYTES) return null
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.absolutePath, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    val sampled = BitmapFactory.Options().apply {
        inSampleSize = sampleSize(max(bounds.outWidth, bounds.outHeight))
    }
    return BitmapFactory.decodeFile(file.absolutePath, sampled)
}

internal fun sampleSize(longEdge: Int): Int {
    var sample = 1
    while (longEdge / sample > LONG_EDGE) sample *= 2
    return sample
}

private fun blockScreenFile(context: Context, id: String, create: Boolean): File? {
    if (!BlockLook.imageIdOk(id)) return null
    val dir = File(deviceFiles(context), "block-screen")
    if (create && !dir.isDirectory && !dir.mkdirs()) return null
    val file = File(dir, id)
    val parent = try {
        file.parentFile?.canonicalFile
    } catch (_: Exception) {
        null
    }
    val root = try {
        dir.canonicalFile
    } catch (_: Exception) {
        null
    }
    if (parent == null || root == null || parent != root) return null
    return file
}
