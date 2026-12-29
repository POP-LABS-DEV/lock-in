package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.network.v1.NetworkPolicy
import dev.lockin.proto.sync.v1.PolicyBundle

/** Startup bundle bytes with one app id added to `NetworkPolicy.exceptions`. */
fun bundleWithAppException(encoded: ByteArray, appId: String): ByteArray {
    val parsed = PolicyBundle.parseFrom(encoded)
    val network = if (parsed.hasNetwork()) parsed.network.toBuilder() else NetworkPolicy.newBuilder()
    network.addExceptions(
        SelectorRef.newBuilder()
            .setExtensionId("lockin.builtin.apps")
            .setKind("app")
            .setKey(appId)
            .build(),
    )
    return parsed.toBuilder().setNetwork(network.build()).build().toByteArray()
}
