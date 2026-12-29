package dev.lockin.enforcer

import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.nio.file.attribute.BasicFileAttributes
import java.nio.file.attribute.FileTime

/** Never unlink a live file or fall back to copying over it. All staging is on the same volume. */
internal fun replaceAtomic(from: File, to: File) {
    Files.move(from.toPath(), to.toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
}

/** Used only by the single model worker. Verified siblings survive a later failed download. */
internal class WeightStore(
    private val root: File,
    private val verify: (File, ByteArray) -> Boolean = ::hashMatches,
) {
    private data class Stamp(val key: Any?, val length: Long, val modified: FileTime)
    private data class Check(val stamp: Stamp, val digest: ByteArray, val valid: Boolean)
    private val checks = mutableMapOf<File, Check>()
    private val stage = File(root, ".incoming")
    var changed = false
        private set

    fun begin() {
        changed = false
        // A process death can leave an unfinished private download, never a live partial.
        stage.listFiles()?.filter { it.name.endsWith(".part") && it.isFile }?.forEach { it.delete() }
    }

    fun install(
        specs: List<WeightSpec>,
        pull: (String, File) -> Boolean,
        onStage: (String) -> Unit = {},
        probe: (File) -> String? = { null },
    ): String? {
        val pending = mutableMapOf<File, File>()
        val prepared = specs.map { spec ->
            val live = File(root, spec.relative)
            if (matches(live, spec)) return@map live
            val staged = File(stage, spec.relative)
            if (!matches(staged, spec)) {
                if (!spec.url.startsWith("https://")) return "The ${spec.label} link is not a secure download."
                onStage(spec.label)
                staged.parentFile?.mkdirs()
                val temp = File.createTempFile("weight-", ".part", stage)
                try {
                    if (!pull(spec.url, temp)) {
                        return "The ${spec.label} download stopped before the file arrived."
                    }
                    if (!verify(temp, spec.sha256)) return "The ${spec.label} does not match the catalog."
                    replaceAtomic(temp, staged)
                    checks[staged] = Check(stamp(staged), spec.sha256, valid = true)
                } finally {
                    temp.delete()
                }
            }
            pending[staged] = live
            staged
        }
        if (pending.isEmpty()) return null
        probe(prepared.first())?.let { return it }
        // Catch unusable destinations before replacing any member of the group.
        for (live in pending.values) {
            val parent = live.parentFile ?: return "The model folder is missing."
            if ((!parent.isDirectory && !parent.mkdirs()) || live.isDirectory) {
                return "The model could not be saved."
            }
        }
        for ((file, live) in pending) {
            replaceAtomic(file, live)
            changed = true
            checks[live] = checks.remove(file)!!.copy(stamp = stamp(live))
        }
        return null
    }

    private fun matches(file: File, spec: WeightSpec): Boolean {
        if (!file.isFile) return false
        val before = stamp(file)
        val hit = checks[file]
        if (hit?.stamp == before && hit.digest.contentEquals(spec.sha256)) return hit.valid
        val valid = verify(file, spec.sha256)
        if (stamp(file) != before) return false
        checks[file] = Check(before, spec.sha256, valid)
        return valid
    }

    private fun stamp(file: File): Stamp {
        val info = Files.readAttributes(file.toPath(), BasicFileAttributes::class.java)
        return Stamp(info.fileKey(), info.size(), info.lastModifiedTime())
    }
}
