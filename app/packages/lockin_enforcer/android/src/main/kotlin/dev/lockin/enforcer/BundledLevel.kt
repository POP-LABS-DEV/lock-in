package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.AndroidProtections
import dev.lockin.proto.commitment.v1.NetworkProtections
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.network.v1.NetworkMode
import dev.lockin.proto.network.v1.NetworkPolicy
import dev.lockin.proto.network.v1.QuicHandling
import dev.lockin.proto.network.v1.ResolverPolicy
import dev.lockin.proto.network.v1.UnresolvedAction
import dev.lockin.proto.sync.v1.PolicyBundle

/**
 * The active commitment level stored in a bundle.
 * Null when the bundle has no active level. The app then leaves Device Owner flags alone.
 */
data class BundledLevel(
    val id: String,
    val guardSettings: Boolean,
    val extraAccessibilityPackages: Set<String>,
    val blockUserControl: Boolean,
    val freezeInstalls: Boolean,
    val blockWorkProfile: Boolean,
    val blockCloneProfile: Boolean,
    val blockPrivateSpace: Boolean,
    val blockAddUser: Boolean,
    val requireVpn: Boolean,
    val lockPrivateDns: Boolean = false,
    val preventUninstall: Boolean = false,
    val lockAdb: Boolean = false,
    val blockSafeBoot: Boolean = false,
    val blockFactoryReset: Boolean = false,
    val lockDateTime: Boolean = false,
    val blockUsbFileTransfer: Boolean = false,
    val blockPermissionRemoval: Boolean = false,
    val disableBackupService: Boolean = false,
    val hiddenAppIds: Set<String> = emptySet(),
    val uninstallProtectedAppIds: Set<String> = emptySet(),
    val permittedInputMethods: Set<String> = emptySet(),
    val blockSplitScreen: Boolean = false,
    val disableTrustAgents: Boolean = false,
    val blockUserCredentials: Boolean = false,
)

fun bundledLevel(encoded: ByteArray): BundledLevel? {
    val bundle = PolicyBundle.parseFrom(encoded)
    if (!bundle.hasCommitment()) return null
    val commitment = bundle.commitment
    val levelId = commitment.activeLevelId
    if (levelId.isEmpty()) return null
    val level = commitment.levelsList.firstOrNull { it.id == levelId } ?: return null
    if (!level.hasProtections() || !level.protections.hasAndroid()) return null
    val network = level.protections.takeIf { it.hasNetwork() }?.network
    return bundledLevel(
        levelId,
        level.protections.android,
        network?.requireVpn == true,
        network?.lockPrivateDns == true,
    )
}

private fun bundledLevel(
    id: String,
    android: AndroidProtections,
    requireVpn: Boolean,
    lockPrivateDns: Boolean,
): BundledLevel =
    BundledLevel(
        id = id,
        guardSettings = android.guardSettings,
        extraAccessibilityPackages = android.permittedAccessibilityServicesList.toSet(),
        blockUserControl = android.blockUserControl,
        freezeInstalls = android.freezeInstalls,
        blockWorkProfile = android.blockWorkProfile,
        blockCloneProfile = android.blockCloneProfile,
        blockPrivateSpace = android.blockPrivateSpace,
        blockAddUser = android.blockAddUser,
        requireVpn = requireVpn,
        lockPrivateDns = lockPrivateDns,
        preventUninstall = android.preventUninstall,
        lockAdb = android.lockAdb,
        blockSafeBoot = android.blockSafeBoot,
        blockFactoryReset = android.blockFactoryReset,
        lockDateTime = android.lockDateTime,
        blockUsbFileTransfer = android.blockUsbFileTransfer,
        blockPermissionRemoval = android.blockPermissionRemoval,
        disableBackupService = android.disableBackupService,
        hiddenAppIds = android.hiddenAppIdsList.toSet(),
        uninstallProtectedAppIds = android.uninstallProtectedAppIdsList.toSet(),
        permittedInputMethods = android.permittedInputMethodsList.toSet(),
        blockSplitScreen = android.blockSplitScreen,
        disableTrustAgents = android.disableTrustAgents,
        blockUserCredentials = android.blockUserCredentials,
    )

/** Encoded `NetworkProtections` for the active level. Defaults when the level has none. */
fun activeNetworkProtections(encoded: ByteArray): ByteArray {
    val bundle = PolicyBundle.parseFrom(encoded)
    if (!bundle.hasCommitment()) return NetworkProtections.getDefaultInstance().toByteArray()
    val commitment = bundle.commitment
    val level = commitment.levelsList.firstOrNull { it.id == commitment.activeLevelId }
        ?: return NetworkProtections.getDefaultInstance().toByteArray()
    if (!level.hasProtections() || !level.protections.hasNetwork()) {
        return NetworkProtections.getDefaultInstance().toByteArray()
    }
    return level.protections.network.toByteArray()
}

/** Encoded `NetworkPolicy` for the slot: full VPN, inspect unresolved, parse QUIC Initial. */
fun fullVpnPolicy(): ByteArray =
    NetworkPolicy.newBuilder()
        .setMode(NetworkMode.NETWORK_MODE_FULL_VPN)
        .setUnresolved(UnresolvedAction.UNRESOLVED_ACTION_INSPECT)
        .setQuic(QuicHandling.QUIC_HANDLING_PARSE_INITIAL)
        .setResolver(
            ResolverPolicy.newBuilder()
                .setMaxTtlSeconds(30)
                .setSinkholeAddress("203.0.113.10")
                .addForwarders("https://dns.adguard-dns.com/dns-query"),
        )
        .addExceptions(tailsocksException())
        .build()
        .toByteArray()

/** Pixel userspace TailSocks. Not the official Tailscale app. */
const val TAILSOCKS_PACKAGE = "io.github.bropines.tailscaled"

private fun tailsocksException(): SelectorRef =
    SelectorRef.newBuilder()
        .setExtensionId("lockin.builtin.apps")
        .setKind("app")
        .setKey(TAILSOCKS_PACKAGE)
        .build()
