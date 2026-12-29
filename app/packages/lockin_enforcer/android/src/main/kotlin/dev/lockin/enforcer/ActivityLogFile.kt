package dev.lockin.enforcer

import dev.lockin.proto.activity.v1.ActivityLog
import java.io.File
import java.util.concurrent.locks.ReentrantLock

/** On-device activity beside [PolicyBundleFile]. Not signed and not sent. */
internal object ActivityLogFile {
    const val NAME = "activity_log.pb"

    private val lock = ReentrantLock()

    fun file(filesDir: File): File = File(filesDir, NAME)

    fun read(filesDir: File): ActivityLog {
        lock.lock()
        try {
            return readUnlocked(filesDir)
        } finally {
            lock.unlock()
        }
    }

    fun write(filesDir: File, log: ActivityLog) {
        lock.lock()
        try {
            writeUnlocked(filesDir, log)
        } finally {
            lock.unlock()
        }
    }

    fun <T> exclusive(body: () -> T): T {
        lock.lock()
        try {
            return body()
        } finally {
            lock.unlock()
        }
    }

    fun readUnlocked(filesDir: File): ActivityLog {
        val stored = file(filesDir)
        if (!stored.isFile || stored.length() == 0L) return ActivityLog.getDefaultInstance()
        return try {
            ActivityLog.parseFrom(stored.readBytes())
        } catch (_: Exception) {
            ActivityLog.getDefaultInstance()
        }
    }

    fun writeUnlocked(filesDir: File, log: ActivityLog) {
        filesDir.mkdirs()
        file(filesDir).writeBytes(log.toByteArray())
    }
}
