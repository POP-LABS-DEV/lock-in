package dev.lockin.enforcer

import android.app.admin.DevicePolicyManager
import android.content.Context
import android.media.MediaPlayer
import android.util.Log
import dev.lockin.enforcer.install.BrowserHost
import dev.lockin.enforcer.install.HoldInstall
import dev.lockin.enforcer.namida.NAMIDA_EXTENSION_ID
import dev.lockin.enforcer.namida.NamidaWatch
import dev.lockin.proto.activity.v1.TamperLog
import dev.lockin.proto.detect.v1.ScreenWatchStatus
import dev.lockin.proto.night.v1.NightPlan
import dev.lockin.proto.night.v1.PassLease
import dev.lockin.proto.browser.v1.BrowserRegistrations
import dev.lockin.proto.browser.v1.CapabilityReport
import dev.lockin.proto.sync.v1.PolicyBundle
import io.flutter.embedding.engine.plugins.FlutterPlugin
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.addAlarmSound as rustAddAlarmSound
import uniffi.lockin_ffi.listAlarmSounds as rustListAlarmSounds
import uniffi.lockin_ffi.removeAlarmSound as rustRemoveAlarmSound
import uniffi.lockin_ffi.disarmAlarm as rustDisarmAlarm
import uniffi.lockin_ffi.applyDueRearms as rustApplyDueRearms
import uniffi.lockin_ffi.applyEmergency as rustApplyEmergency
import uniffi.lockin_ffi.applyAppClassification as rustApplyAppClassification
import uniffi.lockin_ffi.applyHoldInstalls as rustApplyHoldInstalls
import uniffi.lockin_ffi.applyBlockBrowserVpnExtensions as rustApplyBlockBrowserVpnExtensions
import uniffi.lockin_ffi.applyProtectAppOverwrite as rustApplyProtectAppOverwrite
import uniffi.lockin_ffi.cancelRearm as rustCancelRearm
import uniffi.lockin_ffi.releaseHeldApp as rustReleaseHeldApp
import uniffi.lockin_ffi.releaseHeldNfc as rustReleaseHeldNfc
import uniffi.lockin_ffi.releaseHeldQr as rustReleaseHeldQr
import uniffi.lockin_ffi.unclassifiedHolds as rustUnclassifiedHolds
import uniffi.lockin_ffi.beginBuddyBrowsingOff as rustBeginBuddyBrowsingOff
import uniffi.lockin_ffi.beginBuddyUnlink as rustBeginBuddyUnlink
import uniffi.lockin_ffi.deleteAppList as rustDeleteAppList
import uniffi.lockin_ffi.readAppProfiles as rustReadAppProfiles
import uniffi.lockin_ffi.saveAppList as rustSaveAppList
import uniffi.lockin_ffi.saveStrikePolicy as rustSaveStrikePolicy
import uniffi.lockin_ffi.adoptBlockReleases as rustAdoptBlockReleases
import uniffi.lockin_ffi.blockReleaseGrants as rustBlockReleaseGrants
import uniffi.lockin_ffi.blockReleaseRevokedIds as rustBlockReleaseRevokedIds
import uniffi.lockin_ffi.revokeBlockReleases as rustRevokeBlockReleases
import uniffi.lockin_ffi.commitAllowedHosts as rustCommitAllowedHosts
import uniffi.lockin_ffi.commitBlockReleases as rustCommitBlockReleases
import uniffi.lockin_ffi.commitOpenApp as rustCommitOpenApp
import uniffi.lockin_ffi.commitAlarmPlans as rustCommitAlarmPlans
import uniffi.lockin_ffi.commitNightPlan as rustCommitNightPlan
import uniffi.lockin_ffi.applyProfile as rustApplyProfile
import uniffi.lockin_ffi.applySettings as rustApplySettings
import uniffi.lockin_ffi.applyWebConfig as rustApplyWebConfig
import uniffi.lockin_ffi.cancelPendingEdit as rustCancelPendingEdit
import uniffi.lockin_ffi.cancelStoredDecommission as rustCancelStoredDecommission
import uniffi.lockin_ffi.commitFlowEdit as rustCommitFlowEdit
import uniffi.lockin_ffi.isSuspectedNsfwHost as rustIsSuspectedNsfwHost
import uniffi.lockin_ffi.commitRestoreBundle as rustCommitRestoreBundle
import uniffi.lockin_ffi.completeEdit as rustCompleteEdit
import uniffi.lockin_ffi.completeEditNfc as rustCompleteEditNfc
import uniffi.lockin_ffi.completeEditQr as rustCompleteEditQr
import uniffi.lockin_ffi.checkBuddyProof as rustCheckBuddyProof
import uniffi.lockin_ffi.checkProtectionPassphrase as rustCheckProtectionPassphrase
import uniffi.lockin_ffi.checkProtectionPhrase as rustCheckProtectionPhrase
import uniffi.lockin_ffi.checkTrustedSecret as rustCheckTrustedSecret
import uniffi.lockin_ffi.checkTyped as rustCheckTyped
import uniffi.lockin_ffi.completeStoredLower as rustCompleteStoredLower
import uniffi.lockin_ffi.coreVersion as rustCoreVersion
import uniffi.lockin_ffi.decommissionTypedChallenge as rustDecommissionTypedChallenge
import uniffi.lockin_ffi.dropNightGrants as rustDropNightGrants
import uniffi.lockin_ffi.evaluate as rustEvaluate
import uniffi.lockin_ffi.previewNow as rustPreviewNow
import uniffi.lockin_ffi.raiseStoredCommitment as rustRaiseStoredCommitment
import uniffi.lockin_ffi.readAlarmPlans as rustReadAlarmPlans
import uniffi.lockin_ffi.readBundle as rustReadBundle
import uniffi.lockin_ffi.passCheckEligibility as rustPassCheckEligibility
import uniffi.lockin_ffi.passRequestLease as rustPassRequestLease
import uniffi.lockin_ffi.passActiveLeases as rustPassActiveLeases
import uniffi.lockin_ffi.readNightRuntime as rustReadNightRuntime
import uniffi.lockin_ffi.readCommitment as rustReadCommitment
import uniffi.lockin_ffi.noteRelay as rustNoteRelay
import uniffi.lockin_ffi.relayLostAt as rustRelayLostAt
import uniffi.lockin_ffi.requestProtectionOff as rustRequestProtectionOff
import uniffi.lockin_ffi.requestStoredDecommissionLayered as rustRequestStoredDecommissionLayered
import uniffi.lockin_ffi.requestStoredLower as rustRequestStoredLower
import uniffi.lockin_ffi.saveDecommissionProtectionPlan as rustSaveDecommissionProtectionPlan
import uniffi.lockin_ffi.scheduleRearm as rustScheduleRearm
import uniffi.lockin_ffi.verifyStoredBarrier as rustVerifyStoredBarrier
import uniffi.lockin_ffi.screenStatusBytes as rustScreenStatusBytes
import uniffi.lockin_ffi.tamperLog as rustTamperLog
import uniffi.lockin_ffi.commitNfcKey as rustCommitNfcKey
import uniffi.lockin_ffi.commitQrKey as rustCommitQrKey
import uniffi.lockin_ffi.freshNfcPayload as rustFreshNfcPayload
import uniffi.lockin_ffi.mintQrText as rustMintQrText
import uniffi.lockin_ffi.presentNfcKey as rustPresentNfcKey
import uniffi.lockin_ffi.presentQrKey as rustPresentQrKey
import uniffi.lockin_ffi.insertStoredLevel as rustInsertStoredLevel
import uniffi.lockin_ffi.renameStoredLevel as rustRenameStoredLevel
import uniffi.lockin_ffi.reorderStoredLevels as rustReorderStoredLevels
import uniffi.lockin_ffi.deleteStoredLevel as rustDeleteStoredLevel
import uniffi.lockin_ffi.turnOnProtection as rustTurnOnProtection
import uniffi.lockin_ffi.turnOnProtectionRoute as rustTurnOnProtectionRoute
import uniffi.lockin_ffi.turnOnProtectionWays as rustTurnOnProtectionWays
import uniffi.lockin_ffi.scheduleProtection as rustScheduleProtection
import uniffi.lockin_ffi.rescheduleProtection as rustRescheduleProtection
import uniffi.lockin_ffi.cancelScheduledProtection as rustCancelScheduledProtection
import uniffi.lockin_ffi.typedChallenge as rustTypedChallenge

class LockinEnforcerPlugin :
    FlutterPlugin,
    EnforcerApi {
    private var appContext: Context? = null
    private var events: EnforcerEvents? = null
    private var eventsScope: CoroutineScope? = null
    private var previewTone: AlarmTone? = null
    private val syncExecutor = java.util.concurrent.Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "lockin-enforcer-sync").apply { isDaemon = true }
    }

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        appContext = binding.applicationContext
        StrikeRuntimeBridge.init(binding.applicationContext)
        dev.lockin.enforcer.power.PowerService.init(binding.applicationContext)
        BrowserHost.start(binding.applicationContext)
        events = EnforcerEvents(binding.binaryMessenger)
        eventsScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
        EnforcerApi.setUp(binding.binaryMessenger, this)
        claimHooks(this)
        syncAlarms()
        StrikeRuntimeBridge.reconcileNowAsync()
        HealthConnectWatch.refresh(binding.applicationContext)
        WearableWatch.refresh(binding.applicationContext)
        CalendarWatch.refresh(binding.applicationContext)
        NamidaWatch.refresh(binding.applicationContext)
        DownloadProtectionWatch.refresh(binding.applicationContext)
        DrivingWatch.refresh(binding.applicationContext)
        OsAppCategories.syncAsync(binding.applicationContext)
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        eventsScope?.cancel()
        eventsScope = null
        events = null
        previewTone?.stop()
        previewTone = null
        appContext = null
        EnforcerApi.setUp(binding.binaryMessenger, null)
        releaseHooks(this)
    }

    private fun installHooks() {
        HoldInstall.onHeld = { appId, label ->
            pushEvent { it.onHeldInstall(appId, label) }
        }
        SensorHooks.onSensor = { bytes -> pushEvent { it.onSensor(bytes) } }
        SensorHooks.onTamper = { bytes -> pushEvent { it.onTamper(bytes) } }
        SiteListSync.onSynced = { bytes -> pushBundle(bytes) }
        AdultDownload.onInstalled = { bytes -> pushBundle(bytes) }
        DrivingWatch.setLiveLookup { lat, lon, bearing ->
            val deg = (bearing ?: -1f).toDouble()
            pushEvent { it.onDrivingLimitNeeded(lat, lon, deg) }
        }
        ExternalCompanionWatch.onCompanionSignalsChanged = {
            pushEvent { it.onCompanionSignalsChanged() }
        }
    }

    companion object {
        private val hookOwners = mutableListOf<LockinEnforcerPlugin>()

        private fun claimHooks(plugin: LockinEnforcerPlugin) {
            hookOwners.remove(plugin)
            hookOwners.add(plugin)
            plugin.installHooks()
        }

        private fun releaseHooks(plugin: LockinEnforcerPlugin) {
            hookOwners.remove(plugin)
            val owner = hookOwners.lastOrNull()
            if (owner != null) {
                owner.installHooks()
                return
            }
            SiteListSync.onSynced = null
            AdultDownload.onInstalled = null
            HoldInstall.onHeld = null
            SensorHooks.onSensor = null
            SensorHooks.onTamper = null
            DrivingWatch.setLiveLookup(null)
            ExternalCompanionWatch.onCompanionSignalsChanged = null
        }
    }

    override fun coreVersion(): String = rustCoreVersion()

    override fun evaluate(
        bundle: ByteArray,
        context: ByteArray,
        event: ByteArray,
    ): ByteArray =
        try {
            rustEvaluate(bundle, context, event)
        } catch (e: CoreException) {
            throw coreFailure(e)
        }

    override fun applyFlow(flow: ByteArray, remove: Boolean): ByteArray {
        val outcome = rustCall {
            rustCommitFlowEdit(filesDir(), flow, remove, System.currentTimeMillis())
        }
        pushBundle(outcome.bundle)
        val held = editText(outcome)
        if (held.isNotEmpty()) {
            throw FlutterError("EDIT_CHALLENGE", held, null)
        }
        return outcome.bundle
    }

    override fun previewNow(bundle: ByteArray, request: ByteArray): ByteArray =
        try {
            rustPreviewNow(bundle, request)
        } catch (e: CoreException) {
            throw coreFailure(e)
        }

    override fun completeEdit(
        editId: String,
        passphrase: String,
        sentence: String,
        grant: ByteArray,
        buddyLinked: Boolean,
        nowUnixMs: Long,
        trustedSecret: String,
        typed: String,
        utcOffsetMinutes: Long,
        routeId: String,
    ): String {
        val outcome = rustCall {
            rustCompleteEdit(
                filesDir(),
                editId,
                passphrase,
                sentence,
                grant,
                buddyLinked,
                nowUnixMs,
                trustedSecret,
                utcOffsetMinutes.toInt(),
                routeId,
                typed,
            )
        }
        pushBundle(outcome.bundle)
        syncAlarms()
        return editText(outcome)
    }

    override fun cancelEdit(editId: String): String {
        val outcome = rustCall { rustCancelPendingEdit(filesDir(), editId) }
        pushBundle(outcome.bundle)
        return editText(outcome)
    }

    override fun beginBuddyUnlink(nowUnixMs: Long): String {
        val outcome = rustCall { rustBeginBuddyUnlink(filesDir(), nowUnixMs) }
        pushBundle(outcome.bundle)
        return editText(outcome)
    }

    override fun beginBuddyBrowsingOff(nowUnixMs: Long): String {
        val outcome = rustCall { rustBeginBuddyBrowsingOff(filesDir(), nowUnixMs) }
        pushBundle(outcome.bundle)
        return editText(outcome)
    }

    override fun readAppProfiles(): ByteArray =
        rustCall { rustReadAppProfiles(filesDir()) }

    override fun saveAppList(listBytes: ByteArray, nowUnixMs: Long): ByteArray =
        commitBundleEdit { rustSaveAppList(filesDir(), listBytes, nowUnixMs) }

    override fun deleteAppList(listId: String, nowUnixMs: Long): ByteArray =
        commitBundleEdit { rustDeleteAppList(filesDir(), listId, nowUnixMs) }

    override fun saveStrikePolicy(policyBytes: ByteArray, nowUnixMs: Long): ByteArray {
        val merged = commitBundleEdit { rustSaveStrikePolicy(filesDir(), policyBytes, nowUnixMs) }
        StrikeRuntimeBridge.reconcileNowAsync()
        return merged
    }

    private fun commitBundleEdit(body: () -> ByteArray): ByteArray {
        try {
            val merged = rustCall(body)
            pushBundle(merged)
            return merged
        } catch (error: FlutterError) {
            if (error.code == "EDIT_CHALLENGE") {
                pushBundle(rustCall { rustReadBundle(filesDir()) })
            }
            throw error
        }
    }

    override fun commitOpenApp(
        packageId: String,
        label: String,
        include: Boolean,
        defaultApp: Boolean,
        nowUnixMs: Long,
    ): String {
        val outcome = rustCall {
            rustCommitOpenApp(filesDir(), packageId, label, include, defaultApp, nowUnixMs)
        }
        pushBundle(outcome.bundle)
        return editText(outcome)
    }

    override fun commitAllowedHosts(
        addHosts: ByteArray,
        removeHosts: ByteArray,
        nowUnixMs: Long,
    ): String {
        val outcome = rustCall {
            rustCommitAllowedHosts(filesDir(), addHosts, removeHosts, nowUnixMs)
        }
        pushBundle(outcome.bundle)
        return editText(outcome)
    }

    override fun activeBlocks(): ByteArray {
        val context = appContext ?: return ByteArray(0)
        return rustCall { activeBlockBytes(context) }
    }

    override fun commitBlockReleases(
        batch: ByteArray,
        nowUnixMs: Long,
        utcOffsetMinutes: Long,
    ): String {
        val outcome = rustCall {
            rustCommitBlockReleases(filesDir(), batch, nowUnixMs, utcOffsetMinutes)
        }
        return editText(outcome)
    }

    override fun blockReleaseGrants(nowUnixMs: Long): List<ByteArray> =
        rustCall { rustBlockReleaseGrants(filesDir(), nowUnixMs) }

    override fun adoptBlockReleases(runtimeState: ByteArray, nowUnixMs: Long) {
        rustCall { rustAdoptBlockReleases(filesDir(), runtimeState, nowUnixMs) }
    }

    override fun revokeBlockReleases(grantIds: List<String>, nowUnixMs: Long) {
        rustCall { rustRevokeBlockReleases(filesDir(), grantIds, nowUnixMs) }
    }

    override fun blockReleaseRevokedIds(nowUnixMs: Long): List<String> =
        rustCall { rustBlockReleaseRevokedIds(filesDir(), nowUnixMs) }

    override fun completeEditNfc(editId: String, payload: ByteArray, nowUnixMs: Long): String {
        val outcome = rustCall { rustCompleteEditNfc(filesDir(), editId, payload, nowUnixMs) }
        pushBundle(outcome.bundle)
        syncAlarms()
        return editText(outcome)
    }

    override fun completeEditQr(editId: String, payload: String, nowUnixMs: Long): String {
        val outcome = rustCall { rustCompleteEditQr(filesDir(), editId, payload, nowUnixMs) }
        pushBundle(outcome.bundle)
        syncAlarms()
        return editText(outcome)
    }

    override fun readBundle(): ByteArray = rustCall { rustReadBundle(filesDir()) }

    override fun readPendingEdits(): ByteArray {
        val file = File(filesDir(), "pending_edits.pb")
        if (!file.isFile) return ByteArray(0)
        return file.readBytes()
    }

    override fun writeBundle(bundle: ByteArray) {
        val outcome = rustCall {
            rustCommitRestoreBundle(filesDir(), bundle, System.currentTimeMillis())
        }
        pushBundle(outcome.bundle)
        val held = editText(outcome)
        if (held.isNotEmpty()) {
            throw FlutterError("EDIT_CHALLENGE", held, null)
        }
        syncAlarms()
        syncWindDown()
    }

    override fun applyNight(plan: ByteArray): ByteArray {
        val outcome = rustCall {
            rustCommitNightPlan(filesDir(), plan, System.currentTimeMillis())
        }
        val saved = NightPlan.parseFrom(plan)
        val enabled = if (saved.hasDeviceSetup()) saved.deviceSetup.enabled else saved.enabled
        if (!enabled && saved.id.isNotEmpty() && outcome.challengeId.isEmpty()) {
            rustCall { rustDropNightGrants(filesDir(), saved.id) }
        }
        pushBundle(outcome.bundle)
        val text = editText(outcome)
        if (text.isNotEmpty()) throw FlutterError("EDIT_CHALLENGE", text, null)
        syncWindDown()
        return outcome.bundle
    }

    override fun applyProfile(profile: ByteArray, remove: Boolean): ByteArray {
        try {
            val merged = rustCall { rustApplyProfile(filesDir(), profile, remove) }
            pushBundle(merged)
            syncAlarms()
            return merged
        } catch (error: FlutterError) {
            if (error.code == "EDIT_CHALLENGE") {
                pushBundle(rustCall { rustReadBundle(filesDir()) })
                syncAlarms()
            }
            throw error
        }
    }

    override fun applySettings(settings: ByteArray): ByteArray {
        val merged = rustCall { rustApplySettings(filesDir(), settings) }
        pushBundle(merged)
        return merged
    }

    override fun applyWebConfig(config: ByteArray): ByteArray {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val merged = rustCall {
            rustApplyWebConfig(filesDir(), config, System.currentTimeMillis())
        }
        SiteListSync.apply(context, merged)
        pushBundle(merged)
        return merged
    }

    override fun applyHoldInstalls(hold: Boolean, grant: ByteArray, nowUnixMs: Long): ByteArray {
        val merged = rustCall { rustApplyHoldInstalls(filesDir(), hold, grant, nowUnixMs) }
        pushBundle(merged)
        return merged
    }

    override fun applyProtectAppOverwrite(protect: Boolean, nowUnixMs: Long): ByteArray {
        val merged = rustCall { rustApplyProtectAppOverwrite(filesDir(), protect, nowUnixMs) }
        pushBundle(merged)
        return merged
    }

    override fun applyBlockBrowserVpnExtensions(block: Boolean, nowUnixMs: Long): ByteArray {
        val merged = rustCall { rustApplyBlockBrowserVpnExtensions(filesDir(), block, nowUnixMs) }
        pushBundle(merged)
        return merged
    }

    override fun applyAppClassification(
        appId: String,
        categories: List<String>,
        block: Boolean,
        nowUnixMs: Long,
        serviceIds: List<String>,
    ): ByteArray {
        val merged = rustCall {
            rustApplyAppClassification(filesDir(), appId, categories, block, nowUnixMs, serviceIds)
        }
        pushBundle(merged)
        return merged
    }

    override fun unclassifiedHolds(): List<String> =
        rustCall { rustUnclassifiedHolds(filesDir()) }

    override fun releaseHeldApp(
        appId: String,
        category: String,
        passphrase: String,
        sentence: String,
        grant: ByteArray,
        buddyLinked: Boolean,
        nowUnixMs: Long,
        trustedSecret: String,
        utcOffsetMinutes: Long,
        routeId: String,
        typed: String,
    ): ByteArray {
        val merged = rustCall {
            rustReleaseHeldApp(
                filesDir(),
                appId,
                category,
                passphrase,
                sentence,
                grant,
                buddyLinked,
                nowUnixMs,
                trustedSecret,
                utcOffsetMinutes.toInt(),
                routeId,
                typed,
            )
        }
        pushBundle(merged)
        return merged
    }

    override fun releaseHeldNfc(
        appId: String,
        category: String,
        payload: ByteArray,
        nowUnixMs: Long,
    ): ByteArray {
        val merged = rustCall {
            rustReleaseHeldNfc(filesDir(), appId, category, payload, nowUnixMs)
        }
        pushBundle(merged)
        return merged
    }

    override fun releaseHeldQr(
        appId: String,
        category: String,
        payload: String,
        nowUnixMs: Long,
    ): ByteArray {
        val merged = rustCall {
            rustReleaseHeldQr(filesDir(), appId, category, payload, nowUnixMs)
        }
        pushBundle(merged)
        return merged
    }

    override fun applyAlarms(plans: ByteArray): ByteArray {
        val outcome = rustCall {
            rustCommitAlarmPlans(filesDir(), plans, System.currentTimeMillis())
        }
        pushBundle(outcome.bundle)
        syncAlarms()
        val text = editText(outcome)
        if (text.isNotEmpty()) throw FlutterError("EDIT_CHALLENGE", text, null)
        return outcome.bundle
    }

    override fun readAlarms(): ByteArray = rustCall { rustReadAlarmPlans(filesDir()) }

    override fun disableAlarm(planId: String, proof: AlarmUnlockProof): Long {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val wait = rustCall {
            rustDisarmAlarm(filesDir(), planId.trim(), proof.toRust())
        }
        if (wait > 0) return wait.toLong()
        // The ring stops and the clock goes. Protection and the other alarms stay.
        AlarmRingService.stop(context, planId.trim())
        AlarmRegistrar.disarm(context, planId.trim())
        syncAlarms()
        return 0L
    }

    override fun addAlarmSound(bytes: ByteArray, ext: String, name: String): String {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        playsBeforeItIsKept(context, bytes, ext, name)
        return rustCall { rustAddAlarmSound(filesDir(), bytes, ext, name) }
    }

    override fun removeAlarmSound(uuid: String) {
        rustCall { rustRemoveAlarmSound(filesDir(), uuid) }
    }

    override fun listAlarmSounds(): List<AlarmSoundOption> {
        val stored = rustCall { rustListAlarmSounds(filesDir()) }
        return stored.map { sound ->
            AlarmSoundOption(uuid = sound.uuid, name = sound.name, ext = sound.ext)
        }
    }

    override fun previewAlarm(soundId: String, volumePercent: Long) {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val tone = AlarmTone(context)
        if (!tone.start(soundId, volumePercent.toInt())) {
            tone.stop()
            throw FlutterError("sound_refused", "That alarm sound did not play.", null)
        }
        previewTone?.stop()
        previewTone = tone
    }

    override fun stopAlarmPreview() {
        previewTone?.stop()
        previewTone = null
    }

    /// A file that will not decode is refused before it is copied in, so a
    /// broken ring is a pick the user sees now and not a silent alarm later.
    private fun playsBeforeItIsKept(
        context: Context,
        bytes: ByteArray,
        ext: String,
        name: String,
    ) {
        val suffix = ext.trim().trimStart('.').lowercase()
        val scratch = File.createTempFile("lockin-sound", ".$suffix", context.cacheDir)
        try {
            scratch.writeBytes(bytes)
            val player = MediaPlayer()
            try {
                player.setDataSource(scratch.absolutePath)
                player.prepare()
            } finally {
                player.release()
            }
        } catch (_: Exception) {
            throw FlutterError(
                "sound_refused",
                "${name.trim().ifEmpty { "That file" }} did not play. Pick another sound.",
                null,
            )
        } finally {
            scratch.delete()
        }
    }

    override fun readNightRuntime(): ByteArray =
        rustCall { rustReadNightRuntime(filesDir()) }

    override fun nightStatus(): ByteArray {
        val now = System.currentTimeMillis()
        val offset = java.util.TimeZone.getDefault().getOffset(now) / 60_000
        return rustCall { uniffi.lockin_ffi.nightStatus(filesDir(), now, offset) }
    }

    override fun disarmNight(proof: AlarmUnlockProof): Long {
        val wait = rustCall { uniffi.lockin_ffi.disarmNight(filesDir(), proof.toRust()) }
        if (wait == 0) ForegroundEnforcer.reconsider()
        return wait.toLong()
    }

    override fun passCheckEligibility(planId: String): ByteArray =
        rustCall { rustPassCheckEligibility(filesDir(), planId) }

    override fun passRequestLease(
        planId: String,
        buddyProof: ByteArray,
        offlineTyped: String,
        requestedMinutes: Long,
        reason: String,
    ): ByteArray {
        val encoded = rustCall {
            rustPassRequestLease(
                filesDir(),
                planId,
                buddyProof,
                offlineTyped,
                requestedMinutes.toInt(),
                reason,
            )
        }
        ForegroundEnforcer.noteNightPass(PassLease.parseFrom(encoded).endsAtUnixMs)
        return encoded
    }

    override fun passActiveLeases(): List<ByteArray> =
        rustCall { rustPassActiveLeases(filesDir()) }

    override fun commitment(): ByteArray = rustCall { rustReadCommitment(filesDir()) }

    override fun raiseCommitment(toLevelId: String, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustRaiseStoredCommitment(filesDir(), toLevelId, nowUnixMs) }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun requestLower(toLevelId: String, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustRequestStoredLower(filesDir(), toLevelId, nowUnixMs) }
        pushCommitment()
        return next
    }

    override fun completeLower(nowUnixMs: Long): ByteArray {
        val next = rustCall { rustCompleteStoredLower(filesDir(), nowUnixMs) }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun turnOnProtection(
        passphrase: String,
        sentence: String,
        buddy: Boolean,
        delayMinutes: Long,
        nowUnixMs: Long,
        trustedSecret: String,
        typedLength: Long,
        utcOffsetMinutes: Long,
        passphraseWindowStart: Long,
        passphraseWindowEnd: Long,
        passphraseWindowDays: Long,
        buddyWindowStart: Long,
        buddyWindowEnd: Long,
        buddyWindowDays: Long,
    ): ByteArray {
        val next = rustCall {
            rustTurnOnProtection(
                filesDir(),
                passphrase,
                sentence,
                buddy,
                delayMinutes.toInt(),
                nowUnixMs,
                trustedSecret,
                utcOffsetMinutes.toInt(),
                passphraseWindowStart.toInt(),
                passphraseWindowEnd.toInt(),
                passphraseWindowDays.toInt(),
                buddyWindowStart.toInt(),
                buddyWindowEnd.toInt(),
                buddyWindowDays.toInt(),
                typedLength.toInt(),
            )
        }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun turnOnProtectionRoute(
        passphrase: String,
        sentence: String,
        buddy: Boolean,
        waitMinutes: Long,
        nowUnixMs: Long,
        trustedSecret: String,
        alone: Boolean,
        typedLength: Long,
    ): ByteArray {
        val next = rustCall {
            rustTurnOnProtectionRoute(
                filesDir(),
                passphrase,
                sentence,
                buddy,
                waitMinutes.toInt(),
                nowUnixMs,
                trustedSecret,
                alone,
                typedLength.toInt(),
            )
        }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun turnOnProtectionWays(plan: ByteArray, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustTurnOnProtectionWays(filesDir(), plan, nowUnixMs) }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun scheduleProtection(plan: ByteArray, activateAtUnixMs: Long, nowUnixMs: Long): ByteArray {
        val next = rustCall {
            rustScheduleProtection(filesDir(), plan, activateAtUnixMs, nowUnixMs)
        }
        noteSchedule()
        return next
    }

    override fun rescheduleProtection(activateAtUnixMs: Long, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustRescheduleProtection(filesDir(), activateAtUnixMs, nowUnixMs) }
        noteSchedule()
        return next
    }

    override fun cancelScheduledProtection(nowUnixMs: Long): ByteArray {
        val next = rustCall { rustCancelScheduledProtection(filesDir(), nowUnixMs) }
        noteSchedule()
        return next
    }

    override fun checkPassphrase(
        passphrase: String,
        nowUnixMs: Long,
        utcOffsetMinutes: Long,
        routeId: String,
    ): Boolean =
        rustCall {
            rustCheckProtectionPassphrase(
                filesDir(),
                passphrase,
                nowUnixMs,
                utcOffsetMinutes.toInt(),
                routeId,
            )
        }

    override fun checkSentence(
        sentence: String,
        nowUnixMs: Long,
        utcOffsetMinutes: Long,
        routeId: String,
    ): Boolean =
        rustCall {
            rustCheckProtectionPhrase(
                filesDir(),
                sentence,
                nowUnixMs,
                utcOffsetMinutes.toInt(),
                routeId,
            )
        }

    override fun checkTrustedSecret(
        secret: String,
        nowUnixMs: Long,
        utcOffsetMinutes: Long,
        routeId: String,
    ): Boolean =
        rustCall {
            rustCheckTrustedSecret(
                filesDir(),
                secret,
                nowUnixMs,
                utcOffsetMinutes.toInt(),
                routeId,
            )
        }

    override fun typedChallenge(): String = rustCall { rustTypedChallenge(filesDir()) }

    override fun decommissionTypedChallenge(): String =
        rustCall { rustDecommissionTypedChallenge(filesDir()) }

    override fun checkTyped(typed: String, nowUnixMs: Long): Boolean =
        rustCall { rustCheckTyped(filesDir(), typed, nowUnixMs) }

    override fun checkBuddy(
        proof: ByteArray,
        nowUnixMs: Long,
        utcOffsetMinutes: Long,
    ): Boolean =
        rustCall {
            rustCheckBuddyProof(filesDir(), proof, nowUnixMs, utcOffsetMinutes.toInt())
        }

    override fun requestProtectionOff(
        passphrase: String,
        sentence: String,
        grant: ByteArray,
        buddyLinked: Boolean,
        nowUnixMs: Long,
        trustedSecret: String,
        typed: String,
        utcOffsetMinutes: Long,
        routeId: String,
    ): ByteArray {
        val next = rustCall {
            rustRequestProtectionOff(
                filesDir(),
                passphrase,
                sentence,
                grant,
                buddyLinked,
                nowUnixMs,
                trustedSecret,
                utcOffsetMinutes.toInt(),
                routeId,
                typed,
                "",
            )
        }
        pushCommitment()
        return next
    }

    override fun noteRelay(reachable: Boolean, nowUnixMs: Long) {
        rustCall { rustNoteRelay(filesDir(), reachable, nowUnixMs) }
    }

    override fun relayLostAt(): Long = rustCall { rustRelayLostAt(filesDir()) }

    override fun freshNfcPayload(): ByteArray = rustCall { rustFreshNfcPayload() }

    override fun commitNfcKey(payload: ByteArray, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustCommitNfcKey(filesDir(), payload, nowUnixMs) }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun presentNfcKey(payload: ByteArray, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustPresentNfcKey(filesDir(), payload, nowUnixMs, "") }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun mintQrText(): String = rustCall { rustMintQrText() }

    override fun commitQrKey(payload: String, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustCommitQrKey(filesDir(), payload, nowUnixMs) }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun presentQrKey(payload: String, nowUnixMs: Long): ByteArray {
        val next = rustCall { rustPresentQrKey(filesDir(), payload, nowUnixMs, "") }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun screenStatus(): ByteArray {
        val context = appContext ?: return disabledScreenStatus()
        val watching = try {
            screenProtection(PolicyBundle.parseFrom(PolicyBundleFile.read(context)))
        } catch (_: Throwable) {
            false
        }
        if (!watching) return disabledScreenStatus()
        return rustScreenStatusBytes()
    }

    private fun disabledScreenStatus(): ByteArray =
        ScreenWatchStatus.newBuilder()
            .setWatchDown(false)
            .setReason("disabled")
            .build()
            .toByteArray()

    override fun tampers(sinceMs: Long): ByteArray {
        val encoded = rustCall { rustTamperLog(filesDir(), sinceMs) }
        TamperLog.parseFrom(encoded)
        return encoded
    }

    override fun recordGrant(grant: ByteArray) {
        val context = appContext ?: return
        UsageRuntime.host(context).recordGrant(grant)
    }

    override fun storeShieldLease(grant: ByteArray) {
        val context = appContext ?: return
        if (!ShieldLeaseFile.storeNamedFlag(context, grant)) return
        ShieldHooks.apply?.apply(context)
    }

    override fun noteBlockAnswer(id: String, why: String) {
        val context = appContext ?: return
        UsageRuntime.host(context).noteBlockAnswer(id, why)
    }

    override fun readActivity(): ByteArray {
        val context = appContext ?: return ByteArray(0)
        return UsageRuntime.host(context).read()
    }

    override fun writeReflection(text: String) {
        val context = appContext ?: return
        UsageRuntime.host(context).writeReflection(text)
    }

    override fun requestHealthConnectAccess() {
        val context = appContext ?: return
        HealthConnectWatch.requestAccess(context)
    }

    override fun downloadProtectionQueue(): ByteArray {
        return DownloadProtectionWatch.snapshotBytes()
    }

    override fun refreshDownloadProtection() {
        val context = appContext ?: return
        DownloadProtectionWatch.refresh(context)
    }

    override fun requestDownloadProtectionAccess() {
        val context = appContext ?: return
        DownloadProtectionWatch.requestAccess(context)
    }

    override fun clearDownloadProtectionItem(id: String) {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        DownloadProtectionWatch.clearItem(context, id)
    }

    override fun quarantineDownloadProtectionItem(id: String) {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        DownloadProtectionWatch.quarantineItem(context, id)
    }

    override fun listCalendars(): List<CalendarRow> {
        val context = appContext ?: return emptyList()
        return CalendarWatch.listCalendars(context).map { row ->
            CalendarRow(id = row.id, name = row.name, writable = row.writable)
        }
    }

    override fun calendarDaySummary(nowUnixMs: Long): CalendarDaySummary {
        val context = appContext ?: return CalendarDaySummary()
        val day = CalendarWatch.daySummary(context, nowUnixMs)
        return CalendarDaySummary(
            entries = day.entries.map { entry ->
                CalendarEntry(
                    eventId = entry.eventId,
                    title = entry.title,
                    note = entry.note,
                    startMs = entry.startMs,
                    endMs = entry.endMs,
                    autoLogged = entry.autoLogged,
                )
            },
            gaps = day.gaps.map { gap ->
                CalendarGapSpan(startMs = gap.startMs, endMs = gap.endMs)
            },
            suggestions = day.suggestions.map { suggestion ->
                CalendarPlanSuggestion(
                    title = suggestion.title,
                    startMs = suggestion.startMs,
                    endMs = suggestion.endMs,
                )
            },
        )
    }

    override fun writeCalendarEntry(
        startMs: Long,
        endMs: Long,
        title: String,
        note: String,
        eventId: String,
    ) {
        val context = appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        try {
            CalendarWatch.writeManual(context, startMs, endMs, title, note, eventId)
        } catch (error: IllegalStateException) {
            throw FlutterError("calendar", error.message, null)
        }
    }

    override fun requestCalendarAccess() {
        val context = appContext ?: return
        CalendarWatch.requestAccess(context)
    }

    override fun refreshCalendar() {
        val context = appContext ?: return
        CalendarWatch.refresh(context)
    }

    override fun installExtension(manifest: ByteArray, config: ByteArray): ByteArray {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val id = try {
            dev.lockin.proto.extension.v1.ExtensionManifest.parseFrom(manifest).id
        } catch (_: Exception) {
            ""
        }
        if (id == ADULT_SCREEN_ID) {
            val variant = try {
                dev.lockin.proto.extension.v1.AdultScreenInstall.parseFrom(config).variant
            } catch (_: Exception) {
                ""
            }
            if (variant.isEmpty()) throw FlutterError("refused", "Choose a precision.", null)
            AdultDownload.start(context, variant, manifest, config)
            throw FlutterError(
                "downloading",
                "The model is downloading. Progress is in the notification.",
                null,
            )
        }
        val merged = rustCall {
            installStoredExtension(context, manifest, config, System.currentTimeMillis())
        }
        pushBundle(merged)
        if (id.startsWith("lock-in.extension.list.")) SiteListSync.fetch(context, id)
        ExternalCompanionWatch.refresh(context)
        if (id == HEALTH_EXTENSION_ID) {
            HealthConnectWatch.refresh(context)
            HealthConnectWatch.requestAccess(context)
        }
        if (id == WEARABLE_EXTENSION_ID) WearableWatch.refresh(context)
        if (id == CALENDAR_EXTENSION_ID) {
            CalendarWatch.refresh(context)
            CalendarWatch.requestAccess(context)
        }
        if (id == DOWNLOAD_PROTECTION_EXTENSION_ID) {
            DownloadProtectionWatch.refresh(context)
            DownloadProtectionWatch.requestAccess(context)
        }
        if (id == DRIVING_EXTENSION_ID) {
            DrivingWatch.refresh(context)
        }
        if (id == NAMIDA_EXTENSION_ID) {
            NamidaWatch.refresh(context)
            applyNetworkRules(context, merged)
        }
        return merged
    }

    override fun removeExtension(extensionId: String): ByteArray {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val merged = rustCall {
            removeStoredExtension(context, extensionId, System.currentTimeMillis())
        }
        if (extensionId == ADULT_SCREEN_ID) AdultWeights.deleteInstalled(context)
        ExternalCompanionWatch.refresh(context)
        if (extensionId == HEALTH_EXTENSION_ID) HealthConnectWatch.refresh(context)
        if (extensionId == WEARABLE_EXTENSION_ID) WearableWatch.stop(context)
        if (extensionId == CALENDAR_EXTENSION_ID) CalendarWatch.refresh(context)
        if (extensionId == DOWNLOAD_PROTECTION_EXTENSION_ID) {
            DownloadProtectionWatch.refresh(context)
        }
        if (extensionId == DRIVING_EXTENSION_ID) {
            DrivingWatch.stop()
        }
        if (extensionId == NAMIDA_EXTENSION_ID) {
            NamidaWatch.refresh(context)
            applyNetworkRules(context, merged)
        }
        pushBundle(merged)
        return merged
    }

    override fun hasBundledExtension(): Boolean {
        val context = appContext ?: return false
        return dev.lockin.enforcer.install.hasBundledExtension(context)
    }

    override fun exportBundledExtension(): String {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val result = dev.lockin.enforcer.install.exportBundledExtension(context)
        if (!result.exported) throw FlutterError("export_failed", result.message, null)
        return result.message
    }

    override fun openBundledExtension(appId: String): Boolean {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        return dev.lockin.enforcer.install.openBundledExtension(context, appId)
    }

    override fun getBrowserRegistrations(): ByteArray {
        val context = appContext ?: return ByteArray(0)
        return dev.lockin.enforcer.install.BrowserRegistrationFile.read(context).toByteArray()
    }

    override fun getExtensionCapabilities(appId: String): ByteArray {
        val context = appContext ?: return ByteArray(0)
        val registrations = dev.lockin.enforcer.install.BrowserRegistrationFile.read(context)
        val reg = registrations.browsersList.firstOrNull { it.appId == appId }
        if (reg == null) return CapabilityReport.getDefaultInstance().toByteArray()
        // Build capability report from registration
        return CapabilityReport.newBuilder()
            .setExtensionVersion(reg.extensionVersion)
            .setPrivateBrowsingSupported(reg.privateBrowsingSupported)
            .setPrivateBrowsingGranted(reg.privateBrowsingGranted)
            .setDnrSupported(true)
            .setDnrWithHostAccess(true)
            .setOffscreenDocuments(false)
            .build()
            .toByteArray()
    }

    override fun requestCapabilityReport(appId: String) {
        val context = appContext ?: return
        // Trigger the extension to re-report capabilities by sending a policy push
        // The extension will respond with a new capability report on its next heartbeat
        dev.lockin.enforcer.install.BrowserHost.requestCapabilityReport(context, appId)
    }

    override fun requestSiteListSync() {
        val context = appContext ?: return
        SiteListSync.request(context)
    }

    override fun requestDecommission(proof: AlarmUnlockProof): Long {
        return requestDecommissionLayered(proof, null)
    }

    override fun verifyStoredBarrier(proof: AlarmUnlockProof): Long {
        val wait = rustCall { rustVerifyStoredBarrier(filesDir(), proof.toRust()) }
        return wait.toLong()
    }

    override fun requestDecommissionLayered(
        proof: AlarmUnlockProof,
        extraProof: AlarmUnlockProof?,
    ): Long {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        val manager = context.getSystemService(DevicePolicyManager::class.java)
        if (manager?.isDeviceOwnerApp(context.packageName) != true) {
            return 0L
        }
        val wait = rustCall {
            rustRequestStoredDecommissionLayered(
                filesDir(),
                proof.toRust(),
                (extraProof ?: AlarmUnlockProof()).toRust(),
            )
        }
        if (wait > 0) return wait.toLong()
        pushCommitment()
        DecommissionHooks.arm?.arm(context)
        return 0L
    }

    override fun saveDecommissionProtectionPlan(
        plan: ByteArray,
        clear: Boolean,
        nowUnixMs: Long,
    ): ByteArray {
        val bundle = rustCall {
            rustSaveDecommissionProtectionPlan(
                filesDir(),
                plan,
                clear,
                nowUnixMs,
            )
        }
        pushBundle(bundle)
        return bundle
    }

    override fun scheduleRearm(
        entity: String,
        entityId: String,
        field: String,
        rearmAtUnixMs: Long,
        label: String,
    ): ByteArray {
        val next = rustCall {
            rustScheduleRearm(filesDir(), entity, entityId, field, rearmAtUnixMs, label)
        }
        pushBundle(next)
        appContext?.let { ProtectionArm.sync(it) }
        return next
    }

    override fun cancelRearm(id: String): ByteArray {
        val next = rustCall { rustCancelRearm(filesDir(), id) }
        pushBundle(next)
        appContext?.let { ProtectionArm.sync(it) }
        return next
    }

    override fun applyDueRearms(nowUnixMs: Long): ByteArray {
        val outcome = rustCall { rustApplyDueRearms(filesDir(), nowUnixMs) }
        if (outcome.fired) {
            pushBundle(outcome.bundle)
            appContext?.let { ShieldHooks.apply?.apply(it) }
            syncAlarms()
            syncWindDown()
        }
        appContext?.let { ProtectionArm.sync(it) }
        return outcome.bundle
    }

    override fun cancelDecommission(): ByteArray {
        val next = rustCall { rustCancelStoredDecommission(filesDir()) }
        pushCommitment()
        val context = appContext
        if (context != null) DecommissionHooks.arm?.arm(context)
        return next
    }

    override fun applyEmergency(signedReset: ByteArray): Boolean {
        val applied = rustCall { rustApplyEmergency(filesDir(), signedReset) }
        if (applied) pushCommitment()
        return applied
    }

    override fun insertLevel(id: String, title: String, summary: String): ByteArray {
        val next = rustCall { rustInsertStoredLevel(filesDir(), id, title, summary) }
        pushCommitment()
        return next
    }

    override fun renameLevel(id: String, title: String, summary: String): ByteArray {
        val next = rustCall { rustRenameStoredLevel(filesDir(), id, title, summary) }
        pushCommitment()
        return next
    }

    override fun reorderLevels(levelIds: List<String>): ByteArray {
        val next = rustCall { rustReorderStoredLevels(filesDir(), levelIds) }
        pushCommitment()
        return next
    }

    override fun deleteLevel(id: String): ByteArray {
        val next = rustCall { rustDeleteStoredLevel(filesDir(), id) }
        pushCommitment()
        return next
    }

    override fun requestProtectionOffToward(
        passphrase: String,
        sentence: String,
        grant: ByteArray,
        buddyLinked: Boolean,
        nowUnixMs: Long,
        trustedSecret: String,
        typed: String,
        utcOffsetMinutes: Long,
        routeId: String,
        targetLevelId: String,
    ): ByteArray {
        val next = rustCall {
            rustRequestProtectionOff(
                filesDir(),
                passphrase,
                sentence,
                grant,
                buddyLinked,
                nowUnixMs,
                trustedSecret,
                utcOffsetMinutes.toInt(),
                routeId,
                typed,
                targetLevelId,
            )
        }
        pushCommitment()
        return next
    }

    override fun presentNfcKeyToward(
        payload: ByteArray,
        nowUnixMs: Long,
        targetLevelId: String,
    ): ByteArray {
        val next = rustCall {
            rustPresentNfcKey(filesDir(), payload, nowUnixMs, targetLevelId)
        }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    override fun presentQrKeyToward(
        payload: String,
        nowUnixMs: Long,
        targetLevelId: String,
    ): ByteArray {
        val next = rustCall {
            rustPresentQrKey(filesDir(), payload, nowUnixMs, targetLevelId)
        }
        pushCommitment()
        val context = appContext
        if (context != null) ShieldHooks.apply?.apply(context)
        return next
    }

    private fun syncAlarms() {
        val context = appContext?.applicationContext ?: return
        syncExecutor.execute {
            try {
                AlarmRegistrar.sync(context)
            } catch (error: Exception) {
                Log.w("LockinEnforcer", "alarm sync failed", error)
            }
        }
    }

    private fun syncWindDown() {
        val context = appContext?.applicationContext ?: return
        syncExecutor.execute {
            try {
                WindDownWarning.sync(context)
            } catch (error: Exception) {
                Log.w("LockinEnforcer", "wind down sync failed", error)
            }
        }
    }


    override fun readOutbox(sinceId: String, limit: Long): List<ByteArray> =
        rustCall {
            uniffi.lockin_ffi.readOutbox(filesDir(), sinceId, limit.toUInt())
        }

    override fun acknowledgeOutbox(eventIds: List<String>): Long =
        rustCall {
            uniffi.lockin_ffi.acknowledgeOutbox(filesDir(), eventIds).toLong()
        }

    override fun markBuddyOutboxDispatched(id: String, partnershipId: String): Boolean =
        rustCall {
            uniffi.lockin_ffi.markBuddyOutboxDispatched(filesDir(), id, partnershipId)
        }

    override fun readBuddyOutbox(partnershipId: String, limit: Long): List<ByteArray> =
        rustCall {
            uniffi.lockin_ffi.readBuddyOutbox(filesDir(), partnershipId, limit.toUInt())
        }

    override fun readRuntime(): ByteArray =
        rustCall {
            uniffi.lockin_ffi.readRuntime(filesDir())
        }

    override fun enqueueBuddyBlock(verdict: ByteArray, block: ByteArray): String =
        rustCall {
            uniffi.lockin_ffi.enqueueBuddyBlock(filesDir(), verdict, block)
        }

    override fun unsupportedBrowsers(): List<UnsupportedBrowserRow> {
        val context = appContext ?: return emptyList()
        UnknownBrowsers.start(context)
        return rustCall { uniffi.lockin_ffi.unsupportedBrowserNotes() }.map { note ->
            UnsupportedBrowserRow(appId = note.appId, reason = note.reason)
        }
    }

    override fun forgetUnsupportedBrowser(appId: String, nowUnixMs: Long) {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        UnknownBrowsers.start(context)
        rustCall {
            uniffi.lockin_ffi.forgetUnsupportedBrowser(appId, byteArrayOf(), nowUnixMs)
        }
        UnknownBrowsers.refresh(context)
    }

    override fun adultFlagDebugCount(): Long {
        val context = appContext ?: return 0L
        return AdultFlags.count(context)
    }

    override fun clearAdultFlagDebug() {
        val context = appContext ?: return
        AdultFlags.clear(context)
    }

    override fun rememberDrivingLiveLimit(latitude: Double, longitude: Double, limitKmh: Long) {
        DrivingWatch.rememberLiveLimit(latitude, longitude, limitKmh.toInt())
    }

    override fun refreshDriving() {
        val context = appContext ?: return
        DrivingWatch.refresh(context)
    }

    override fun powerSnapshot(windowHours: Long): ByteArray {
        val context = appContext ?: return ByteArray(0)
        return dev.lockin.enforcer.power.PowerService
            .snapshot(context, windowHours.toInt())
            .toByteArray()
    }

    override fun applyLocalPowerPrefs(prefs: ByteArray): ByteArray {
        val context = appContext ?: return ByteArray(0)
        return dev.lockin.enforcer.power.PowerService
            .applyPrefs(context, prefs)
            .toByteArray()
    }

    override fun resetPowerLedger() {
        val context = appContext ?: return
        dev.lockin.enforcer.power.PowerService.reset(context)
    }

    private fun filesDir(): String {
        val context =
            appContext ?: throw FlutterError("detached", "Enforcer is not attached.", null)
        return deviceFiles(context).absolutePath
    }

    private fun pushBundle(bytes: ByteArray) {
        appContext?.let {
            dev.lockin.enforcer.install.BrowserHost.publishPolicy(it)
            ExternalCompanionWatch.refresh(it)
            ContextWatch.refresh(it)
            CalendarWatch.noteBundle(bytes)
            CalendarWatch.refresh(it)
            NamidaWatch.refresh(it)
            DownloadProtectionWatch.refresh(it)
            DrivingWatch.refresh(it)
            LockinNotificationListener.sweepActive()
        }
        pushEvent { it.onBundle(bytes) }
    }

    private fun pushEvent(send: suspend (EnforcerEvents) -> Unit) {
        val sink = events ?: return
        val scope = eventsScope ?: return
        scope.launch {
            try {
                send(sink)
            } catch (_: Throwable) {
            }
        }
    }

    override fun currentSignals(): List<ByteArray> {
        val context = appContext
        if (context != null && ExternalCompanionWatch.current().isEmpty()) {
            ExternalCompanionWatch.currentOrQuery(context)
        }
        return SignalHub.current().map { it.toByteArray() }
    }

    override fun currentUsageCounters(): List<ByteArray> {
        val context = appContext ?: return emptyList()
        return try {
            val host = UsageRuntime.host(context)
            val bundle = PolicyBundleFile.read(context)
            val now = System.currentTimeMillis()
            val offset = java.util.TimeZone.getDefault().getOffset(now) / 60_000
            host.fill(bundle, now, offset, "").usage.map { it.toByteArray() }
        } catch (_: Throwable) {
            emptyList()
        }
    }

    override fun deviceModelName(): String {
        val model = android.os.Build.MODEL?.trim().orEmpty()
        if (model.isNotEmpty()) return model
        return android.os.Build.DEVICE?.trim().orEmpty()
    }

    override fun isSuspectedNsfwHost(host: String): Boolean {
        val context = appContext ?: return false
        return try {
            rustIsSuspectedNsfwHost(context.filesDir.absolutePath, host)
        } catch (_: Throwable) {
            false
        }
    }

    private fun pushCommitment() {
        val context = appContext ?: return
        pushBundle(PolicyBundleFile.read(context))
    }

    private fun noteSchedule() {
        pushCommitment()
        val context = appContext ?: return
        ProtectionArm.sync(context)
    }

    private fun <T> rustCall(body: () -> T): T =
        try {
            body()
        } catch (e: CoreException) {
            throw coreFailure(e)
        }
}

// lockin-edit-outcome/1
// A finished edit is empty text.
// A challenge starts with the version line v1, then the challenge id, kind,
// wait minutes, entity, and the sentence. The sentence may contain newlines.
// Wait minutes are an unsigned decimal integer. A bad line is refused.
private const val EDIT_OUTCOME_VERSION = "v1"

private fun editText(outcome: uniffi.lockin_ffi.EditOutcome): String {
    if (outcome.challengeId.isEmpty()) return ""
    return "$EDIT_OUTCOME_VERSION\n${outcome.challengeId}\n${outcome.kind}\n${outcome.waitMinutes}\n${outcome.entity}\n${outcome.sentence}"
}

internal fun coreFailure(error: CoreException): FlutterError {
    val reason = when (error) {
        is CoreException.Transition -> error.reason
        is CoreException.Network -> error.reason
        is CoreException.Extension -> error.reason
        is CoreException.Store -> error.reason
        is CoreException.Decode -> "${error.kind}: ${error.reason}"
    }.ifEmpty { "refused" }
    if (reason.startsWith("EDIT_CHALLENGE\n")) {
        return FlutterError("EDIT_CHALLENGE", reason.removePrefix("EDIT_CHALLENGE\n"), null)
    }
    val code = if (reason.contains("MISSING_GRANT")) "MISSING_GRANT" else "refused"
    return FlutterError(code, reason, null)
}

/// The unlock the Dart side collected. The barrier itself is checked in the
/// core, exactly as lowering protection is, so this only carries the answers.
private fun AlarmUnlockProof.toRust(): uniffi.lockin_ffi.AlarmUnlock =
    uniffi.lockin_ffi.AlarmUnlock(
        passphrase = passphrase.orEmpty(),
        sentence = sentence.orEmpty(),
        grant = grant ?: ByteArray(0),
        buddyLinked = buddyLinked ?: false,
        nowUnixMs = nowUnixMs ?: 0L,
        trustedSecret = trustedSecret.orEmpty(),
        utcOffsetMinutes = (utcOffsetMinutes ?: 0L).toInt(),
        routeId = routeId.orEmpty(),
        typed = typed.orEmpty(),
    )
