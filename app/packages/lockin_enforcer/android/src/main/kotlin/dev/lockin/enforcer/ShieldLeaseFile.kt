package dev.lockin.enforcer

import android.content.Context
import dev.lockin.proto.commitment.v1.Grant
import java.io.File

/**
 * One level-edit [Grant] beside the bundle. Not `hold_grant.pb`.
 * Full off deletes it so the next turn-on is not born loosened.
 */
object ShieldLeaseFile {
    const val NAME = "shield_lease.pb"

    private val flags = setOf(
        "PERMITTED_ACCESSIBILITY",
        "BLOCK_USER_CONTROL",
        "FREEZE_INSTALLS",
        "BLOCK_WORK_PROFILE",
        "BLOCK_CLONE_PROFILE",
        "BLOCK_PRIVATE_SPACE",
        "BLOCK_ADD_USER",
        "REQUIRE_VPN",
        "LOCK_PRIVATE_DNS",
    )

    /** Writes [bytes] when the reason names one shield flag. Other grants are ignored. */
    fun storeNamedFlag(context: Context, bytes: ByteArray): Boolean {
        if (bytes.isEmpty()) return false
        val grant = try {
            Grant.parseFrom(bytes)
        } catch (_: Exception) {
            return false
        }
        if (!grant.hasScope() || !grant.scope.hasLevelEdit()) return false
        val kind = kindFromLevelEditReason(grant.reason)
        if (kind !in flags) return false
        val dir = deviceFiles(context)
        dir.mkdirs()
        File(dir, NAME).writeBytes(bytes)
        return true
    }

    fun read(context: Context): ByteArray? {
        val file = File(deviceFiles(context), NAME)
        if (!file.isFile || file.length() == 0L) return null
        return file.readBytes()
    }

    fun delete(context: Context) {
        File(deviceFiles(context), NAME).delete()
    }

    private fun kindFromLevelEditReason(reason: String): String {
        val prefix = "Allow a change to "
        if (!reason.startsWith(prefix) || !reason.endsWith(".")) return ""
        if (reason.length <= prefix.length + 1) return ""
        return reason.substring(prefix.length, reason.length - 1)
    }
}
