package dev.lockin.enforcer

import android.content.Context
import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File

/** Saved flows, kept beside [PolicyBundleFile.NAME] so a startup seed can put them back. */
internal const val FLOW_EDITS_NAME = "policy_flow_edits.pb"

/**
 * Merges one flow into the bundle the enforcer evaluates, and records that flow beside the file.
 * Startup writes the demo bundle, then [reapplyFlowEdits] puts these flows back.
 * The next evaluate reads [PolicyBundleFile].
 *
 * [remove] drops that flow id. An empty id, or bytes that are not a flow, writes nothing.
 */
fun applyFlowEdit(filesDir: File, flowBytes: ByteArray, remove: Boolean): ByteArray {
    val incoming = parseFlow(flowBytes)
    val currentBytes = PolicyBundleFile.read(filesDir)
    val merged = merge(currentBytes, incoming, remove)
    val editBytes = readEdits(filesDir)
    val edited = merge(editBytes, incoming, remove)
    if (!merged.contentEquals(currentBytes)) {
        PolicyBundleFile.write(filesDir, merged)
    }
    if (!edited.contentEquals(editBytes)) {
        writeEdits(filesDir, edited)
    }
    return merged
}

fun applyFlowEdit(context: Context, flowBytes: ByteArray, remove: Boolean): ByteArray =
    applyFlowEdit(deviceFiles(context), flowBytes, remove)

/**
 * Puts saved flows, profiles, night plans, settings, and web config back onto the bundle
 * startup just wrote.
 * The Rust profile, settings, web, and night writers record those in the same edits file.
 * Nothing saved leaves the file alone.
 *
 * A prod bundle (device commitment includes the off level, or `screen/eval-hold` kept the
 * previous file) drops flow ids `instagram` and `site-block` from the edits file and the
 * live bundle. The harness seed has neither, so those two flows stay there. The hold file
 * is not deleted.
 */
fun reapplyFlowEdits(filesDir: File): ByteArray {
    val parsed = parseEdits(readEdits(filesDir))
    val edits = withoutPhantomFlows(parsed)
    if (edits.flowsCount != parsed.flowsCount) {
        writeEdits(filesDir, edits.toByteArray())
    }
    val saved =
        edits.profilesCount > 0 ||
            edits.nightPlansCount > 0 ||
            edits.hasSettings() ||
            edits.hasWeb()
    var current = PolicyBundleFile.read(filesDir)
    if (edits.flowsCount > 0 || saved) {
        for (flow in edits.flowsList) {
            if (flow.id.isEmpty()) continue
            current = merge(current, flow, remove = false)
        }
        if (saved) current = restoreSaved(current, edits)
    }
    current = stripPhantomFlows(filesDir, current)
    val onDisk = PolicyBundleFile.read(filesDir)
    if (!current.contentEquals(onDisk)) {
        PolicyBundleFile.write(filesDir, current)
    }
    return current
}

private val phantomFlowIds = setOf("instagram", "site-block")

private fun withoutPhantomFlows(edits: PolicyBundle): PolicyBundle {
    if (edits.flowsList.none { it.id in phantomFlowIds }) return edits
    return edits.toBuilder()
        .clearFlows()
        .addAllFlows(edits.flowsList.filter { it.id !in phantomFlowIds })
        .build()
}

private fun stripPhantomFlows(filesDir: File, currentBytes: ByteArray): ByteArray {
    val bundle = try {
        PolicyBundle.parseFrom(currentBytes)
    } catch (_: InvalidProtocolBufferException) {
        return currentBytes
    }
    if (!prodReapply(filesDir, bundle)) return currentBytes
    if (bundle.flowsList.none { it.id in phantomFlowIds }) return currentBytes
    val builder = bundle.toBuilder().clearFlows()
    bundle.flowsList.filter { it.id !in phantomFlowIds }.forEach { builder.addFlows(it) }
    return builder.setRevision(bundle.revision + 1).build().toByteArray()
}

private fun prodReapply(filesDir: File, bundle: PolicyBundle): Boolean {
    if (File(filesDir, "screen/eval-hold").isFile) return true
    return bundle.commitment.levelsList.any { it.id == "off" }
}

fun reapplyFlowEdits(context: Context): ByteArray = reapplyFlowEdits(deviceFiles(context))

internal fun deviceFiles(context: Context): File =
    context.createDeviceProtectedStorageContext().filesDir

private fun editsFile(filesDir: File): File = File(filesDir, FLOW_EDITS_NAME)

private fun readEdits(filesDir: File): ByteArray {
    val file = editsFile(filesDir)
    if (!file.isFile || file.length() == 0L) {
        return PolicyBundle.getDefaultInstance().toByteArray()
    }
    val bytes = file.readBytes()
    return try {
        PolicyBundle.parseFrom(bytes)
        bytes
    } catch (_: InvalidProtocolBufferException) {
        PolicyBundle.getDefaultInstance().toByteArray()
    }
}

private fun writeEdits(filesDir: File, encoded: ByteArray) {
    filesDir.mkdirs()
    editsFile(filesDir).writeBytes(encoded)
}

private fun parseFlow(flowBytes: ByteArray): Flow {
    val flow = try {
        Flow.parseFrom(flowBytes)
    } catch (_: InvalidProtocolBufferException) {
        throw IllegalArgumentException("Flow bytes are not a policy flow.")
    }
    if (flow.id.isEmpty()) throw IllegalArgumentException("Flow id is empty.")
    return flow
}

private fun parseEdits(encoded: ByteArray): PolicyBundle =
    try {
        PolicyBundle.parseFrom(encoded)
    } catch (_: InvalidProtocolBufferException) {
        PolicyBundle.getDefaultInstance()
    }

private fun restoreSaved(currentBytes: ByteArray, edits: PolicyBundle): ByteArray {
    val current = try {
        PolicyBundle.parseFrom(currentBytes)
    } catch (_: InvalidProtocolBufferException) {
        throw IllegalArgumentException("Policy bundle bytes are not a bundle.")
    }
    val savedProfiles = edits.profilesList.map { it.id }.toSet()
    val savedPlans = edits.nightPlansList.map { it.id }.toSet()
    val builder = current.toBuilder()
        .clearProfiles()
        .addAllProfiles(current.profilesList.filter { it.id !in savedProfiles })
        .addAllProfiles(edits.profilesList)
        .clearNightPlans()
        .addAllNightPlans(current.nightPlansList.filter { it.id !in savedPlans })
        .addAllNightPlans(edits.nightPlansList)
    if (edits.hasSettings()) builder.settings = edits.settings
    if (edits.hasWeb()) builder.web = edits.web
    return builder.setRevision(current.revision + 1).build().toByteArray()
}

private fun merge(currentBytes: ByteArray, incoming: Flow, remove: Boolean): ByteArray {
    val current = try {
        PolicyBundle.parseFrom(currentBytes)
    } catch (_: InvalidProtocolBufferException) {
        throw IllegalArgumentException("Policy bundle bytes are not a bundle.")
    }
    val builder = current.toBuilder().clearFlows()
    var found = false
    for (flow in current.flowsList) {
        if (flow.id == incoming.id) {
            found = true
            if (!remove) builder.addFlows(incoming)
        } else {
            builder.addFlows(flow)
        }
    }
    if (remove && !found) return currentBytes
    if (!remove && !found) builder.addFlows(incoming)
    return builder.setRevision(current.revision + 1).build().toByteArray()
}
