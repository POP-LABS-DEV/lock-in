package dev.lockin.enforcer

import android.content.Context
import java.io.File
import uniffi.lockin_ffi.applyExtensionConfig as rustApplyExtensionConfig
import uniffi.lockin_ffi.installExtension as rustInstallExtension
import uniffi.lockin_ffi.reapplyInstalledExtensions as rustReapplyInstalledExtensions
import uniffi.lockin_ffi.removeExtension as rustRemoveExtension
import uniffi.lockin_ffi.syncExtensionExposure as rustSyncExtensionExposure

/** Side file `installed-extensions.pb`, beside the policy bundle. */
internal const val INSTALLED_EXTENSIONS_NAME = "installed-extensions.pb"

fun installStoredExtension(
    context: Context,
    manifest: ByteArray,
    config: ByteArray,
    nowUnixMs: Long,
): ByteArray {
    val merged = rustInstallExtension(
        deviceFiles(context).absolutePath,
        manifest,
        config,
        nowUnixMs,
    )
    rustSyncExtensionExposure(merged)
    return merged
}

fun removeStoredExtension(context: Context, extensionId: String, nowUnixMs: Long): ByteArray {
    val merged = rustRemoveExtension(
        deviceFiles(context).absolutePath,
        extensionId,
        nowUnixMs,
    )
    rustSyncExtensionExposure(merged)
    return merged
}

fun applyExtensionConfig(context: Context, extensionId: String, config: ByteArray): ByteArray =
    rustApplyExtensionConfig(deviceFiles(context).absolutePath, extensionId, config)

/** Missing side file leaves the bundle startup just wrote. */
fun reapplyInstalledExtensions(context: Context): ByteArray =
    reapplyInstalledExtensions(deviceFiles(context))

fun reapplyInstalledExtensions(filesDir: File): ByteArray =
    rustReapplyInstalledExtensions(filesDir.absolutePath)
