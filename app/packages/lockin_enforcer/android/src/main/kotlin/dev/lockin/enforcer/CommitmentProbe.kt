package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.Commitment
import dev.lockin.proto.commitment.v1.CommitmentLevel
import java.io.File
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.completeLowerCommitment
import uniffi.lockin_ffi.raiseCommitment
import uniffi.lockin_ffi.requestLowerCommitment

/**
 * Applies one commitment transition from the harness probe and returns the log line.
 * The bytes go through the policy core. Prod does not call this.
 */
fun commitmentProbeLine(
    file: File,
    op: String,
    toLevelId: String,
    nowUnixMs: Long,
    midDelayMinutes: Int,
    highDelayMinutes: Int,
): String {
    if (op == OP_RESET) {
        if (midDelayMinutes < 0 || highDelayMinutes < 0) {
            return "op=reset error=missing active= pending=none eligible=0"
        }
        val encoded = fixture(midDelayMinutes, highDelayMinutes).toByteArray()
        file.writeBytes(encoded)
        return line(OP_RESET, Commitment.parseFrom(encoded), error = null)
    }
    if (op != OP_RAISE && op != OP_REQUEST_LOWER && op != OP_COMPLETE_LOWER) return ""

    val current = if (file.isFile && file.length() > 0L) file.readBytes() else null
    if (current == null) {
        return "op=$op error=missing active= pending=none eligible=0"
    }
    val next = try {
        when (op) {
            OP_RAISE -> raiseCommitment(current, toLevelId, nowUnixMs)
            OP_REQUEST_LOWER -> requestLowerCommitment(current, toLevelId, nowUnixMs)
            else -> completeLowerCommitment(current, nowUnixMs)
        }
    } catch (refused: CoreException) {
        return line(op, Commitment.parseFrom(current), error = errorCode(refused.message))
    }
    file.writeBytes(next)
    return line(op, Commitment.parseFrom(next), error = null)
}

private const val OP_RESET = "reset"
private const val OP_RAISE = "raise"
private const val OP_REQUEST_LOWER = "request_lower"
private const val OP_COMPLETE_LOWER = "complete_lower"

private fun fixture(midDelayMinutes: Int, highDelayMinutes: Int): Commitment =
    Commitment.newBuilder()
        .setActiveLevelId("mid")
        .addLevels(level("loose", 1, 1))
        .addLevels(level("mid", 2, midDelayMinutes))
        .addLevels(level("high", 3, highDelayMinutes))
        .build()

private fun level(id: String, rank: Int, delayMinutes: Int): CommitmentLevel =
    CommitmentLevel.newBuilder()
        .setId(id)
        .setRank(rank)
        .setLowerDelayMinutes(delayMinutes)
        .build()

private fun line(op: String, commitment: Commitment, error: String?): String {
    val pending = if (commitment.hasPending()) commitment.pending else null
    val pendingId = pending?.toLevelId?.takeIf { it.isNotEmpty() } ?: "none"
    val eligible = pending?.eligibleAtUnixMs ?: 0L
    val errorPart = if (error == null) "" else " error=$error"
    return "op=$op$errorPart active=${commitment.activeLevelId} pending=$pendingId eligible=$eligible"
}

private fun errorCode(message: String?): String {
    val text = message.orEmpty()
    val known = listOf(
        "not_eligible",
        "nothing_pending",
        "unknown_level",
        "not_higher",
        "not_lower",
    )
    return known.firstOrNull { text.contains(it) } ?: "refused"
}
