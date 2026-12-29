package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import java.io.File
import java.io.RandomAccessFile
import java.util.concurrent.Executors

/**
 * Observe-only driving telemetry: logcat + ring file `filesDir/driving-observe.log`.
 * Temporary while validating detection without the location FGS notification.
 */
internal object DrivingObserveLog {
    const val TAG = "LockinDrivingWatch"
    private const val FILE_NAME = "driving-observe.log"
    private const val MAX_BYTES = 2L * 1024L * 1024L

    private val io = Executors.newSingleThreadExecutor { r ->
        Thread(r, "driving-observe-log").apply { isDaemon = true }
    }

    @Volatile private var appContext: Context? = null

    fun bind(context: Context) {
        appContext = context.applicationContext
    }

    fun line(message: String) {
        Log.i(TAG, message)
        val ctx = appContext ?: return
        io.execute {
            runCatching { append(ctx, message) }
                .onFailure { Log.w(TAG, "observe file write failed", it) }
        }
    }

    private fun append(context: Context, message: String) {
        val stamped = "${System.currentTimeMillis()} $message\n"
        // Internal + external so release builds (no run-as) can still be pulled.
        for (dir in listOfNotNull(context.filesDir, context.getExternalFilesDir(null))) {
            val file = File(dir, FILE_NAME)
            file.appendText(stamped)
            if (file.length() > MAX_BYTES) trimHead(file)
        }
    }

    private fun trimHead(file: File) {
        RandomAccessFile(file, "rw").use { raf ->
            val keepFrom = (raf.length() - MAX_BYTES / 2).coerceAtLeast(0L)
            raf.seek(keepFrom)
            // Align to next newline so we do not split a line.
            if (keepFrom > 0L) {
                while (raf.filePointer < raf.length()) {
                    if (raf.readByte().toInt() == '\n'.code) break
                }
            }
            val keep = ByteArray((raf.length() - raf.filePointer).toInt().coerceAtLeast(0))
            raf.readFully(keep)
            raf.setLength(0)
            raf.seek(0)
            raf.write(keep)
        }
    }
}
