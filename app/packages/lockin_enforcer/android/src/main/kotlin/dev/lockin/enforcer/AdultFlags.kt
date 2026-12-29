package dev.lockin.enforcer

import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean
import org.json.JSONObject

/**
 * Opt-in adult screen-check block captures for DEBUG builds.
 *
 * Enabled when the host APK ships `lockin.screen_debug=true` (just app build DEBUG=1).
 * Files land under [Context.getExternalFilesDir] so `adb pull` works without run-as.
 */
internal object AdultFlags {
    const val DIR_NAME = "adult-flags"
    const val META_KEY = "lockin.screen_debug"
    const val JSONL_NAME = "flags.jsonl"
    const val MAX_SHOTS = 50
    private const val TAG = "LockinScreen"

    private val enabledChecked = AtomicBoolean(false)
    @Volatile
    private var enabled = false

    fun enabled(context: Context): Boolean {
        if (enabledChecked.get()) return enabled
        synchronized(this) {
            if (enabledChecked.get()) return enabled
            enabled = readMeta(context)
            enabledChecked.set(true)
            return enabled
        }
    }

    /** Test hook: force-enable without reading the host manifest. */
    fun forceEnabled(value: Boolean) {
        enabled = value
        enabledChecked.set(true)
    }

    fun resetEnabledCache() {
        enabledChecked.set(false)
        enabled = false
    }

    fun dir(context: Context): File? = context.getExternalFilesDir(DIR_NAME)

    fun count(context: Context): Long {
        val root = dir(context) ?: return 0L
        if (!root.isDirectory) return 0L
        return root.listFiles { f -> f.isFile && f.name.endsWith(".jpg") }?.size?.toLong() ?: 0L
    }

    fun clear(context: Context) {
        val root = dir(context) ?: return
        if (!root.isDirectory) return
        root.listFiles()?.forEach { file ->
            if (file.isFile) file.delete()
        }
    }

    /**
     * Writes a JPEG preview and one JSONL row for a blocked adult screen check.
     * No-op when debug is off or the frame cannot be saved.
     */
    fun saveBlock(
        context: Context,
        rgba: ByteArray,
        width: Int,
        height: Int,
        traceId: Long,
        packageName: String,
        flow: String,
        falcons: String?,
        five: String?,
        clip: String,
        crop: String,
        secure: Boolean,
        ocr: Boolean,
        phash: String?,
        capturedUnixMs: Long,
    ) {
        if (!enabled(context)) return
        val root = dir(context) ?: return
        if (!root.isDirectory && !root.mkdirs()) return
        val preview = FrameBuffer.preview(rgba, width, height) ?: return
        prune(root, MAX_SHOTS)
        val name = String.format(Locale.US, "flag-%d-%d.jpg", capturedUnixMs, traceId)
        val jpeg = File(root, name)
        if (!writeJpeg(jpeg, preview.bytes, preview.width, preview.height)) return
        val row = JSONObject()
            .put("ts", capturedUnixMs)
            .put("trace_id", traceId)
            .put("app", packageName)
            .put("flow", flow)
            .put("falcons", falcons ?: "")
            .put("five", five ?: "")
            .put("clip", clip)
            .put("crop", crop)
            .put("secure", secure)
            .put("ocr", ocr)
            .put("phash", phash ?: "")
            .put("file", name)
        try {
            File(root, JSONL_NAME).appendText(row.toString() + "\n")
        } catch (e: IOException) {
            Log.w(TAG, "adult flag jsonl failed: ${e.message}")
        }
        Log.i(TAG, "LOCKIN_ADULT_FLAG saved=$name app=$packageName flow=$flow")
    }

    /** Pure file ops for unit tests (no Android Context). */
    fun prune(dir: File, maxShots: Int) {
        val files = dir.listFiles { f ->
            f.isFile && f.name.startsWith("flag-") && f.name.endsWith(".jpg")
        } ?: return
        if (files.size < maxShots) return
        files.sortBy { it.lastModified() }
        val toDelete = files.size - maxShots + 1
        for (i in 0 until toDelete) {
            files[i].delete()
        }
    }

    fun clearDir(dir: File) {
        if (!dir.isDirectory) return
        dir.listFiles()?.forEach { file ->
            if (file.isFile) file.delete()
        }
    }

    fun countJpgs(dir: File): Int {
        if (!dir.isDirectory) return 0
        return dir.listFiles { f -> f.isFile && f.name.endsWith(".jpg") }?.size ?: 0
    }

    private fun readMeta(context: Context): Boolean {
        return try {
            val info = context.packageManager.getApplicationInfo(
                context.packageName,
                PackageManager.ApplicationInfoFlags.of(PackageManager.GET_META_DATA.toLong()),
            )
            info.metaData?.getBoolean(META_KEY, false) == true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        } catch (_: RuntimeException) {
            false
        }
    }

    private fun writeJpeg(file: File, rgba: ByteArray, width: Int, height: Int): Boolean {
        if (width <= 0 || height <= 0 || rgba.size < width * height * 4) return false
        val count = width * height
        val pixels = IntArray(count)
        var offset = 0
        for (pixel in 0 until count) {
            val red = rgba[offset].toInt() and 0xff
            val green = rgba[offset + 1].toInt() and 0xff
            val blue = rgba[offset + 2].toInt() and 0xff
            pixels[pixel] = (0xff shl 24) or (red shl 16) or (green shl 8) or blue
            offset += 4
        }
        val bitmap = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
        return try {
            FileOutputStream(file).use { out -> bitmap.compress(Bitmap.CompressFormat.JPEG, 70, out) }
        } catch (_: IOException) {
            false
        } finally {
            bitmap.recycle()
        }
    }
}
