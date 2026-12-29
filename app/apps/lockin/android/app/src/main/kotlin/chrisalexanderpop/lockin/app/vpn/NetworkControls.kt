package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.VpnService
import android.os.SystemClock
import android.os.UserManager
import android.provider.Settings
import android.util.Log
import com.google.protobuf.InvalidProtocolBufferException
import java.io.File
import dev.lockin.enforcer.TAILSOCKS_PACKAGE
import dev.lockin.enforcer.activeNetworkProtections
import dev.lockin.enforcer.queueVpnForceSlotOff
import dev.lockin.enforcer.queueVpnStop
import dev.lockin.enforcer.reapplyFlowEdits
import dev.lockin.enforcer.writeNetworkMode
import dev.lockin.proto.commitment.v1.NetworkProtections
import dev.lockin.proto.network.v1.DomainAllow
import dev.lockin.proto.network.v1.NetworkClientState
import dev.lockin.proto.network.v1.NetworkHealth
import dev.lockin.proto.network.v1.NetworkMode
import dev.lockin.proto.network.v1.OnDemandRules
import dev.lockin.proto.network.v1.TunnelProtocol
import dev.lockin.proto.network.v1.TunnelSummary
import dev.lockin.proto.network.v1.UidByteCounts
import dev.lockin.proto.sync.v1.PolicyBundle
import chrisalexanderpop.lockin.app.FlutterError
import chrisalexanderpop.lockin.app.protections.VpnSlotGuard
import uniffi.lockin_ffi.CoordStep
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.NetCommand
import uniffi.lockin_ffi.NetFact
import uniffi.lockin_ffi.netActiveId
import uniffi.lockin_ffi.netBlockedRequestCount
import uniffi.lockin_ffi.netBlockedRequests
import uniffi.lockin_ffi.netClearBlockedRequests
import uniffi.lockin_ffi.netDelete
import uniffi.lockin_ffi.netHealth
import uniffi.lockin_ffi.netImportOpenvpn
import uniffi.lockin_ffi.netImportTor
import uniffi.lockin_ffi.netTorStatus
import uniffi.lockin_ffi.netImportWgQuick
import uniffi.lockin_ffi.netParseWgFiles
import uniffi.lockin_ffi.netSetDisplayName
import uniffi.lockin_ffi.netUpdateWgQuick
import uniffi.lockin_ffi.netListIds
import uniffi.lockin_ffi.networkRuntime
import uniffi.lockin_ffi.netReloadActive
import uniffi.lockin_ffi.netReloadWgQuick
import uniffi.lockin_ffi.netNotePrivateDns
import uniffi.lockin_ffi.netSetDomainAllow
import uniffi.lockin_ffi.netSetExcluded
import uniffi.lockin_ffi.netSetHops
import uniffi.lockin_ffi.netSetIncluded
import uniffi.lockin_ffi.netSetLanBypass
import uniffi.lockin_ffi.netSetOnDemand
import uniffi.lockin_ffi.netSyncSelectedProfile
import uniffi.lockin_ffi.netUidCounts
import uniffi.lockin_ffi.replayDesire
import uniffi.lockin_ffi.signWgQuick
import uniffi.lockin_ffi.consumeVpnForceSlotPass
import uniffi.lockin_ffi.consumeVpnStopPass
import uniffi.lockin_ffi.submitCommand
import uniffi.lockin_ffi.submitFact
import uniffi.lockin_ffi.WgFile as UWgFile
import uniffi.lockin_ffi.ParsedWgFile
import chrisalexanderpop.lockin.app.WgFile
import chrisalexanderpop.lockin.app.vpn.UnresolvedEndpoint
import chrisalexanderpop.lockin.app.vpn.resolveEndpoints
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Import, activate, and the client knobs. Imported tunnels are kept in
 * [TunnelStore]. Starting [LockinVpnService] needs VPN consent first, which
 * the activity asks for.
 */
internal object NetworkControls {
    private const val TAG = "LockinVpn"
    private var publisher: ((ByteArray) -> Unit)? = null
    private var openRequestId: String = ""
    @Volatile private var pendingForegroundRestore = false
    @Volatile private var restoredAfterUnlock = false
    @Volatile private var deferredCallback: ConnectivityManager.NetworkCallback? = null
    private var guardUpstreams = false
    private var requireVpn = false
    private var protectionActive = false
    private var sawBundle = false
    private var tailsocksExcepted = false
    private var dnsKey: String? = null
    private val mirror = ClientMirror()

    fun attach(push: (ByteArray) -> Unit) {
        publisher = push
    }

    fun <T> run(context: Context, push: (ByteArray) -> Unit, body: () -> T): T {
        attach(push)
        val value = body()
        push(snapshot(context))
        return value
    }

    fun snapshot(context: Context): ByteArray {
        prepare(context)
        return encode(context)
    }

    fun rememberBundle(bundle: ByteArray) {
        if (bundle.isEmpty()) return
        val protections = try {
            NetworkProtections.parseFrom(activeNetworkProtections(bundle))
        } catch (_: Exception) {
            return
        }
        val parsed = try {
            PolicyBundle.parseFrom(bundle)
        } catch (_: Exception) {
            null
        }
        guardUpstreams = protections.guardUpstreams
        requireVpn = protections.requireVpn
        protectionActive = parsed?.hasCommitment() == true &&
            parsed.commitment.activeLevelId.let { it.isNotEmpty() && it != "off" }
        sawBundle = true
        Log.i(
            TAG,
            "protection network policy guardUpstreams=$guardUpstreams requireVpn=$requireVpn protectionActive=$protectionActive",
        )
        noteMode(bundle)
    }

    /** True whenever Device Protection is active and must guard VPN teardown or loosening. */
    internal fun networkGuarded(): Boolean = requireVpn || guardUpstreams || protectionActive

    /**
     * [resolved] is [text] with every endpoint name already turned into an
     * address. That is the text that is signed and stored. The name comes from
     * [text] so a hostname still labels the tunnel.
     */
    fun import(context: Context, text: String, resolved: String, grant: ByteArray) {
        prepare(context)
        val trimmed = resolved.trim()
        if (trimmed.isEmpty()) refused("empty_config")
        val now = System.currentTimeMillis()
        val signature = sign(context, trimmed, now)
        val id = tunnelId(trimmed)
        val name = tunnelName(text.trim())
        callGrant(id) { netImportWgQuick(id, name, trimmed, signature, now, grant) }
        mirror.put(id, name, endpointOf(trimmed), TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD)
        TunnelStore.put(context, SavedTunnel(id, name, trimmed, signature, now))
    }

    /**
     * Imports multiple WireGuard configs from picked files (.conf or .zip).
     * Each config is signed with the device key and imported as a tunnel.
     * Returns the tunnel IDs in import order.
     * Must be called from a suspend context.
     */
    suspend fun importFiles(context: Context, files: List<WgFile>, grant: ByteArray): List<String> {
        prepare(context)
        if (files.isEmpty()) refused("empty_files")
        val now = System.currentTimeMillis()
        val parsed = callGrantResult("") { netParseWgFiles(files.map { f -> UWgFile(name = f.name, bytes = f.bytes) }) }
        val seed = DeviceSigningKey.seed(context)
        val ids = mutableListOf<String>()
        val batch = ArrayList<SavedTunnel>(parsed.size)
        for (draft in parsed) {
            val resolved = withContext(Dispatchers.IO) { resolveEndpoints(draft.text) }.trim()
            if (resolved.isEmpty()) refused("bad_config")
            val signature = signWithSeed(seed, resolved, now)
            val id = tunnelId(resolved)
            val name = draft.name
            callGrant(id) { netImportWgQuick(id, name, resolved, signature, now, grant) }
            mirror.put(id, name, endpointOf(resolved), TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD)
            batch.add(SavedTunnel(id, name, resolved, signature, now))
            ids.add(id)
        }
        TunnelStore.putAll(context, batch)
        return ids
    }

    /**
     * Imports an OpenVPN config from raw .ovpn text.
     * OpenVPN configs don't require device-key signature verification.
     */
    fun importOpenVpn(context: Context, rawOvpn: String, grant: ByteArray): String {
        prepare(context)
        val trimmed = rawOvpn.trim()
        if (trimmed.isEmpty()) refused("empty_config")
        val now = System.currentTimeMillis()
        val stored = OpenVpnAuthBlock.withoutSecrets(trimmed)
        val id = tunnelId(stored)
        val name = tunnelName("OpenVPN")
        OpenVpnAuthBlock.split(trimmed)?.let { (user, pass) ->
            OpenVpnAuthBlock.save(
                context,
                File(context.noBackupFilesDir, OpenVpnAuthBlock.FILE_NAME),
                id,
                user,
                pass,
            )
        }
        callGrant(id) { netImportOpenvpn(id, name, trimmed, now) }
        mirror.put(id, name, "OpenVPN", TunnelProtocol.TUNNEL_PROTOCOL_OPENVPN)
        TunnelStore.put(context, SavedTunnel(id, name, stored, ByteArray(0), now))
        return id
    }

    /**
     * Stores one Tor upstream. The id is stable (`tor`) so a second add is the same row.
     * Activate still waits until [torStatus] is `ready`.
     */
    fun importTor(
        context: Context,
        displayName: String,
        grant: ByteArray,
        bridgeLine: String = "",
        ptBinDir: String = "",
    ): String {
        prepare(context)
        if (grant.isNotEmpty()) {
            Log.i(TAG, "tor import grant bytes=${grant.size}")
        }
        val line = bridgeLine.trim()
        val resolved = TorCoordinator.resolvePtBinDir(
            context.applicationInfo.nativeLibraryDir,
            ptBinDir,
        )
        if (TorCoordinator.refusesPluggableTransport(line, resolved)) {
            raise(TorCoordinator.ptRefusal(line))
        }
        writeTorSidecar(context, line, resolved)
        val name = displayName.trim().ifEmpty { "Tor" }
        val now = System.currentTimeMillis()
        val id = "tor"
        try {
            netImportTor(id, name, now)
        } catch (error: CoreException.Network) {
            if (error.reason != "duplicate_tunnel") raise(error.reason)
        } catch (error: CoreException) {
            raise(error.message ?: "session")
        }
        TunnelStore.put(context, SavedTunnel(id, name, storedTorText(line), ByteArray(0), now))
        mirror.put(id, name, "Tor", TunnelProtocol.TUNNEL_PROTOCOL_TOR)
        return id
    }

    /** Raw Tor lifecycle token. `stopped` when the session is not open yet. */
    fun torStatus(): String = try {
        netTorStatus()
    } catch (error: CoreException.Network) {
        if (error.reason == "not_open") "stopped" else error.reason
    } catch (_: CoreException) {
        "failed"
    }

    /**
     * Asks the coordinator to bring capture up. Pending is not Applied.
     * The service starts only when the coordinator names an establish generation.
     */
    fun start(context: Context): CoordStep {
        prepare(context)
        pendingForegroundRestore = false
        val granted = VpnService.prepare(context) == null
        return activateSaved(context, ::enabledDesire) {
            if (granted && openRequestId.isNotEmpty() && !VpnStatus.running) {
                val resumed = consent(context)
                if (resumed.establishGeneration != 0UL) return@activateSaved resumed
                if (resumed.status == "cancelled") openRequestId = ""
            }
            val step = command("enable", consent = granted)
            if (!perform(context, step) && step.establishGeneration != 0UL) {
                abandonDeniedEstablish(context, step.establishGeneration)
            }
            step
        }
    }

    /** Called by [VpnRestoreReceiver] on MY_PACKAGE_REPLACED / BOOT_COMPLETED. */
    fun restoreIfNeeded(context: Context) {
        prepare(context)
        if (LockinVpnService.isActiveOrStarting()) return
        val desire = DesireStore.read(context.noBackupFilesDir)
        if (!captureRequested(desire)) return
        if (VpnService.prepare(context) != null) return
        if (yieldsToOtherVpn(otherVpnActive(context), desire.forceSlot)) return
        start(context)
    }

    /** Called from [MainActivity.onResume] when a background restore had to wait for foreground. */
    fun resumeDeferredIfNeeded(context: Context) {
        if (!pendingForegroundRestore) return
        pendingForegroundRestore = false
        if (LockinVpnService.isActiveOrStarting()) return
        prepare(context)
        val desire = DesireStore.read(context.noBackupFilesDir)
        if (!captureRequested(desire)) return
        if (VpnService.prepare(context) != null) return
        if (yieldsToOtherVpn(otherVpnActive(context), desire.forceSlot)) return
        runCatching { start(context) }
            .onFailure { Log.w(TAG, "foreground resume failed: ${it.javaClass.simpleName}") }
    }

    /**
     * Called by [LockinVpnService.onStartCommand] when Android starts the VPN directly
     * (Always-On VPN or START_STICKY process recovery) without an EXTRA_GENERATION.
     */
    fun startFromSystem(context: Context, alwaysOn: Boolean): Long {
        prepare(context)
        if (VpnService.prepare(context) != null) return 0L
        val desire = DesireStore.read(context.noBackupFilesDir)
        if (!captureRequested(desire) && !alwaysOn && !requireVpn) return 0L
        if (alwaysOn && !captureRequested(desire)) {
            DesireStore.update(context.noBackupFilesDir, ::enabledDesire)
        }
        val step = command("enable", consent = true)
        if (step.establishGeneration != 0UL) {
            return step.establishGeneration.toLong()
        }
        return step.resourceGeneration.toLong()
    }

    private fun abandonDeniedEstablish(context: Context, generation: ULong) {
        pendingForegroundRestore = true
        VpnStatus.note = "Open Lock-In to resume the VPN."
        watchDeferredRestore(context.applicationContext)
        runCatching {
            submitFact(
                NetFact(kind = "capture_gone", generation = generation),
                mono(),
                System.currentTimeMillis(),
            )
        }
    }

    private fun watchDeferredRestore(app: Context) {
        if (deferredCallback != null) return
        val connectivity = app.getSystemService(ConnectivityManager::class.java) ?: return
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                if (!pendingForegroundRestore) {
                    runCatching { connectivity.unregisterNetworkCallback(this) }
                    deferredCallback = null
                    return
                }
                resumeDeferredIfNeeded(app)
                if (!pendingForegroundRestore) {
                    runCatching { connectivity.unregisterNetworkCallback(this) }
                    deferredCallback = null
                }
            }
        }
        val request = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build()
        runCatching {
            connectivity.registerNetworkCallback(request, callback)
            deferredCallback = callback
        }
    }

    /**
     * Cancels a start that is still waiting. A running engine is not torn down by that cancel.
     * Disable runs only after an OS observation and the policy gate. A denial throws.
     */
    fun stop(context: Context): CoordStep {
        prepare(context)
        noteOs(context)
        val stopped = activateSaved(context, { current -> current.copy(networking = "disabled") }) {
            if (openRequestId.isNotEmpty()) {
                val cancelled = command("cancel", target = openRequestId)
                if (cancelled.status == "cancelled") {
                    perform(context, cancelled)
                    openRequestId = ""
                }
            }
            holdVpnStop(context)
            val step = command("disable", consent = VpnService.prepare(context) == null)
            if (step.status == "blocked_by_os" || step.status == "blocked_by_policy") {
                Log.i(TAG, "vpn stop refused status=${step.status} requireVpn=$requireVpn")
                return@activateSaved step
            }
            perform(context, step)
            openRequestId = ""
            step
        }
        if (stopped.status == "blocked_by_os" || stopped.status == "blocked_by_policy") {
            refused(stopped.status)
        }
        return stopped
    }

    /**
     * Selects a tunnel already stored on this device. Switching servers is not
     * a protection change, so a grant is not required. Import, update, and
     * delete still honor [guardUpstreams].
     */
    fun activate(context: Context, id: String, grant: ByteArray): CoordStep {
        prepare(context)
        if (storedTunnelSwitchNeedsGrant()) {
            refused("grant_required")
        }
        return activateSaved(context, { current -> current.copy(hold = "automatic") }) {
            val step = command("connect", tunnelId = id, consent = VpnService.prepare(context) == null)
            Log.i(
                TAG,
                "upstream selection id=$id vpnRunning=${VpnStatus.running} requireVpn=$requireVpn status=${step.status} establish=${step.establishGeneration}",
            )
            perform(context, step)
            if (kept(step)) {
                TunnelStore.setActive(context, id)
                if (LockinVpnService.isActiveOrStarting()) {
                    LockinVpnService.reconfigureIfNeeded(context, forceWake = true)
                }
            }
            step
        }
    }

    /** True when another VPN app currently holds Android's active VPN transport. */
    fun otherVpnActive(context: Context): Boolean {
        if (VpnStatus.running) return false
        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return false
        return manager.allNetworks.any { network ->
            manager.getNetworkCapabilities(network)?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true
        }
    }

    /** Clears persisted enabled desire when another VPN revokes Lock-In while VPN is not required. */
    fun disableFromRevoke(context: Context) {
        if (requireVpn) return
        DesireStore.update(context.noBackupFilesDir) { current ->
            current.copy(networking = "disabled")
        }
    }

    /**
     * Drops the active upstream and stays on Direct. Filtering stays on.
     * This is a selection, the same as switching servers, so a grant is not
     * required.
     */
    fun deactivate(context: Context, grant: ByteArray): CoordStep {
        prepare(context)
        if (storedTunnelSwitchNeedsGrant()) {
            refused("grant_required")
        }
        val id = activeId()
        return activateSaved(context, { current -> current.copy(hold = "manual_disconnect") }) {
            val step = command(
                "disconnect",
                tunnelId = id,
                consent = VpnService.prepare(context) == null,
            )
            perform(context, step)
            if (kept(step)) {
                TunnelStore.setActive(context, "")
                if (LockinVpnService.isActiveOrStarting()) {
                    LockinVpnService.reconfigureIfNeeded(context, forceWake = true)
                }
            }
            step
        }
    }

    fun remove(context: Context, id: String, grant: ByteArray): CoordStep {
        prepare(context)
        val active = activeId()
        if (active == id) {
            val commit = DesireStore.commitThen(
                context.noBackupFilesDir,
                { current -> current.copy(hold = "manual_disconnect") },
                {
                    callGrant(id) { netDelete(id, System.currentTimeMillis(), grant) }
                    mirror.remove(id)
                    TunnelStore.remove(context, id)
                    val step = command(
                        "disconnect",
                        tunnelId = id,
                        consent = VpnService.prepare(context) == null,
                    )
                    perform(context, step)
                    step
                },
                { true },
            )
            if (commit.rollbackFailed) Log.i(TAG, "desire rollback failed")
            return commit.value ?: refused("desire_write")
        }
        callGrant(id) { netDelete(id, System.currentTimeMillis(), grant) }
        mirror.remove(id)
        TunnelStore.remove(context, id)
        return CoordStep(
            status = "",
            requestId = "",
            resourceGeneration = 0UL,
            stateRevision = 0UL,
            establishGeneration = 0UL,
            teardownGeneration = 0UL,
            permissionGeneration = 0UL,
        )
    }

    fun rename(context: Context, id: String, name: String) {
        prepare(context)
        call { netSetDisplayName(id, name) }
        TunnelStore.rename(context, id, name)
        val prev = mirror.tunnels[id]
        mirror.put(
            id,
            name,
            prev?.endpoint ?: "",
            prev?.protocol ?: TunnelProtocol.TUNNEL_PROTOCOL_UNSPECIFIED,
        )
    }

    suspend fun update(context: Context, id: String, name: String, text: String, grant: ByteArray): CoordStep {
        prepare(context)
        val now = System.currentTimeMillis()
        val resolved = withContext(Dispatchers.IO) { resolveEndpoints(text) }.trim()
        if (resolved.isEmpty()) refused("bad_config")
        val signature = sign(context, resolved, now)
        return activateSaved(context, { current -> current.copy(hold = "automatic") }) {
            callGrant(id) { netUpdateWgQuick(id, name, resolved, signature, now, grant) }
            mirror.put(id, name, endpointOf(resolved), TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD)
            TunnelStore.put(context, SavedTunnel(id, name, resolved, signature, now))
            val step = command(
                "connect",
                tunnelId = id,
                consent = VpnService.prepare(context) == null,
            )
            perform(context, step)
            if (kept(step)) {
                TunnelStore.setActive(context, id)
                if (LockinVpnService.isActiveOrStarting()) {
                    LockinVpnService.reconfigureIfNeeded(context, forceWake = true)
                }
            }
            step
        }
    }

    fun stopService(context: Context) {
        stop(context)
    }

    fun text(context: Context, id: String): String? =
        TunnelStore.text(context, id)

    /**
     * A successful read is an observation. A thrown read submits nothing, and an
     * unset coordinator field does not authorize the stop that follows.
     */
    private fun noteOs(context: Context) {
        val now = System.currentTimeMillis()
        val mono = mono()
        val alwaysOn = LockinVpnService.observedAlwaysOn()?.let { if (it) 2UL else 1UL }
            ?: observedAlwaysOn(context)
        val lockdown = LockinVpnService.observedLockdown()?.let { if (it) 2UL else 1UL }
            ?: observedLockdown(context)
        Log.i(TAG, "OS VPN observations alwaysOn=$alwaysOn lockdown=$lockdown")
        alwaysOn?.let { value ->
            submitFact(NetFact(kind = "always_on", generation = value), mono, now)
        }
        lockdown?.let { value ->
            submitFact(NetFact(kind = "lockdown", generation = value), mono, now)
        }
    }

    private fun observedAlwaysOn(context: Context): ULong? = try {
        val app = Settings.Secure.getString(context.contentResolver, "always_on_vpn_app")
        if (app == context.packageName) 2UL else 1UL
    } catch (error: Throwable) {
        Log.w(TAG, "Settings.Secure always_on_vpn_app observation failed", error)
        null
    }

    private fun observedLockdown(context: Context): ULong? = try {
        val value = Settings.Secure.getInt(context.contentResolver, "always_on_vpn_lockdown")
        if (value == 0) 1UL else 2UL
    } catch (_: Settings.SettingNotFoundException) {
        1UL
    } catch (error: Throwable) {
        Log.w(TAG, "Settings.Secure always_on_vpn_lockdown observation failed", error)
        null
    }

    /** Opens the session when needed. The service calls this before it reads the active tunnel. */
    fun ensureSession(context: Context) {
        prepare(context)
    }

    /** Ensures CE-backed tunnels and desire are loaded once the user has unlocked. */
    fun ensureRestoredIfUnlocked(context: Context) {
        prepare(context)
    }

    fun isUserUnlocked(context: Context): Boolean {
        val um = context.getSystemService(UserManager::class.java)
        return um?.isUserUnlocked != false
    }

    internal fun shouldRunDeferredRestore(
        sessionOpen: Boolean,
        userUnlocked: Boolean,
        restoredAfterUnlock: Boolean,
    ): Boolean = sessionOpen && userUnlocked && !restoredAfterUnlock

    fun vpnRequired(): Boolean = requireVpn

    fun forceSlot(context: Context): Boolean =
        DesireStore.read(context.noBackupFilesDir).forceSlot

    /** Writes the switch, then takes or releases the Device Owner slot now. */
    fun setForceSlot(context: Context, on: Boolean) {
        prepare(context)
        holdForceSlotOff(context, on)
        DesireStore.update(context.noBackupFilesDir) { current -> current.copy(forceSlot = on) }
        VpnSlotGuard.sync(context)
        noteOs(context)
    }

    fun activeHops(): List<String> = mirror.hops

    fun activeId(): String = try {
        netActiveId()
    } catch (_: CoreException) {
        ""
    }

    /** Split Bypass apps. Protection keeps them inside, where netcore enforces rules. */
    fun bypassPackages(): List<String> = if (networkGuarded()) emptyList() else mirror.excluded

    fun publish(context: Context) {
        publisher?.invoke(encode(context))
    }

    fun publishRuntime(context: Context) {
        publisher?.invoke(networkRuntime())
    }

    /** Runs once per new netcore session. A tunnel that is refused stays in the store. */
    fun restore(context: Context) {
        if (!isUserUnlocked(context)) {
            Log.i(TAG, "restore deferred until user unlock")
            return
        }
        val saved = TunnelStore.load(context)
        for (tunnel in saved.tunnels) {
            if (tunnel.text == "tor:" || tunnel.text.startsWith("tor:\n")) {
                val line = bridgeFromStored(tunnel.text)
                val dir = TorCoordinator.resolvePtBinDir(
                    context.applicationInfo.nativeLibraryDir,
                    "",
                )
                writeTorSidecar(context, line, dir)
                try {
                    netImportTor(tunnel.id, tunnel.name, tunnel.importedAt)
                } catch (error: CoreException.Network) {
                    if (error.reason != "duplicate_tunnel") {
                        Log.i(TAG, "restore ${tunnel.id} ${error.reason}")
                        continue
                    }
                } catch (error: CoreException) {
                    Log.i(TAG, "restore ${tunnel.id} ${reason(error)}")
                    continue
                }
                mirror.put(tunnel.id, tunnel.name, "Tor", TunnelProtocol.TUNNEL_PROTOCOL_TOR)
                continue
            }
            if (OpenVpnCoordinator.isOpenVpnConfig(tunnel.text)) {
                val stored = OpenVpnAuthBlock.load(
                    context,
                    File(context.noBackupFilesDir, OpenVpnAuthBlock.FILE_NAME),
                    tunnel.id,
                )
                val text = OpenVpnAuthBlock.textForRestore(tunnel.text, stored)
                if (text == null) {
                    Log.i(TAG, "restore ${tunnel.id} openvpn auth missing")
                    continue
                }
                try {
                    netImportOpenvpn(tunnel.id, tunnel.name, text, tunnel.importedAt)
                } catch (error: CoreException.Network) {
                    if (error.reason != "duplicate_tunnel") {
                        Log.i(TAG, "restore ${tunnel.id} ${error.reason}")
                        continue
                    }
                } catch (error: CoreException) {
                    Log.i(TAG, "restore ${tunnel.id} ${reason(error)}")
                    continue
                }
                mirror.put(tunnel.id, tunnel.name, "OpenVPN", TunnelProtocol.TUNNEL_PROTOCOL_OPENVPN)
                continue
            }
            try {
                netReloadWgQuick(
                    tunnel.id,
                    tunnel.name,
                    tunnel.text,
                    tunnel.signature,
                    tunnel.importedAt,
                )
            } catch (error: CoreException) {
                Log.i(TAG, "restore ${tunnel.id} ${reason(error)}")
                continue
            }
            mirror.put(tunnel.id, tunnel.name, endpointOf(tunnel.text), TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD)
        }
        if (saved.activeId.isNotEmpty() && mirror.tunnels.containsKey(saved.activeId)) {
            try {
                netReloadActive(saved.activeId, System.currentTimeMillis())
                netSyncSelectedProfile(saved.activeId, mono(), System.currentTimeMillis())
            } catch (error: CoreException) {
                Log.i(TAG, "restore active ${reason(error)}")
            }
        }
        if (saved.onDemand.isNotEmpty()) {
            try {
                netSetOnDemand(saved.onDemand)
                mirror.onDemand = OnDemandRules.parseFrom(saved.onDemand)
            } catch (error: CoreException) {
                Log.i(TAG, "restore demand ${reason(error)}")
            } catch (_: InvalidProtocolBufferException) {
                Log.i(TAG, "restore demand unreadable")
            }
        }
        OnDemandWatch.arm(context)
        val text = DesireStore.text(context.noBackupFilesDir)
        if (text == null) {
            if (File(context.noBackupFilesDir, DesireStore.FILE_NAME).exists()) {
                Log.i(TAG, "restore desire unreadable")
            }
            restoredAfterUnlock = true
            return
        }
        restoredAfterUnlock = true
        val desire = decodeNetDesire(text)
        val granted = VpnService.prepare(context) == null
        val step = try {
            replayDesire(desire.networking, text, granted, mono(), System.currentTimeMillis())
        } catch (error: CoreException) {
            Log.i(TAG, "restore desire ${reason(error)}")
            return
        }
        if (captureRequested(desire)) {
            if (!granted) {
                pendingForegroundRestore = false
                VpnStatus.note = "Open Lock-In to grant VPN permission."
                Log.i(TAG, "restored VPN waiting for user consent")
            } else if (yieldsToOtherVpn(otherVpnActive(context), desire.forceSlot)) {
                Log.i(TAG, "restored VPN yielded to another active VPN")
                if (step.establishGeneration != 0UL) {
                    runCatching {
                        submitFact(
                            NetFact(kind = "capture_gone", generation = step.establishGeneration),
                            mono(),
                            System.currentTimeMillis(),
                        )
                    }
                }
            } else if (!perform(context, step) && step.establishGeneration != 0UL) {
                abandonDeniedEstablish(context, step.establishGeneration)
                Log.i(TAG, "deferred restored VPN start until Lock-In is foreground")
            }
        }
    }

    fun setSplit(context: Context, included: List<String>, excluded: List<String>) {
        prepare(context)
        if (networkGuarded() && splitLoosens(mirror.included, mirror.excluded, included, excluded)) {
            refused("vpn_required_split")
        }
        val inUids = uids(context, included)
        val outUids = uids(context, excluded)
        call {
            netSetIncluded(inUids)
            netSetExcluded(outUids)
        }
        mirror.included = included
        mirror.excluded = excluded
        if (VpnStatus.running) LockinVpnService.reconfigureIfNeeded(context, forceWake = true)
    }

    fun setDomainAllow(context: Context, enabled: Boolean, names: List<String>) {
        prepare(context)
        if (networkGuarded() && domainAllowLoosens(mirror.domainAllow, mirror.domains, enabled, names)) {
            refused("vpn_required_domain_allow")
        }
        val allow = DomainAllow.newBuilder().setEnabled(enabled).addAllNames(names).build()
        call { netSetDomainAllow(allow.toByteArray()) }
        mirror.domainAllow = enabled
        mirror.domains = names
    }

    fun setLanBypass(context: Context, enabled: Boolean) {
        prepare(context)
        if (networkGuarded() && enabled && !mirror.lanBypass) {
            refused("vpn_required_lan_bypass")
        }
        call { netSetLanBypass(enabled) }
        mirror.lanBypass = enabled
    }

    fun setHops(context: Context, tunnelIds: List<String>) {
        prepare(context)
        call { netSetHops(tunnelIds, System.currentTimeMillis()) }
        mirror.hops = tunnelIds
        if (VpnStatus.running) LockinVpnService.reconfigureIfNeeded(context, forceWake = true)
    }

    fun setMode(context: Context, dnsOnly: Boolean) {
        prepare(context)
        if (networkGuarded() && dnsOnly) {
            refused("vpn_required_mode")
        }
        writeNetworkMode(context, dnsOnly)
        mirror.configuredMode = if (dnsOnly) {
            NetworkMode.NETWORK_MODE_DNS_ONLY
        } else {
            NetworkMode.NETWORK_MODE_FULL_VPN
        }
    }

    fun setOnDemand(context: Context, rules: ByteArray) {
        prepare(context)
        val parsed = try {
            OnDemandRules.parseFrom(rules)
        } catch (_: InvalidProtocolBufferException) {
            refused("bad_rules")
        }
        if (networkGuarded() && onDemandLoosens(mirror.onDemand.mode, parsed.mode)) {
            refused("vpn_required_on_demand")
        }
        call { netSetOnDemand(parsed.toByteArray()) }
        mirror.onDemand = parsed
        TunnelStore.setOnDemand(context, parsed.toByteArray())
        OnDemandWatch.arm(context)
    }

    fun noteDns(context: Context) {
        val noted = try {
            netNotePrivateDns(privateDnsEnabled(context), System.currentTimeMillis())
        } catch (_: CoreException) {
            return
        }
        val key = "${noted.running}:${noted.degraded}"
        if (key == dnsKey) return
        dnsKey = key
        publisher?.invoke(encode(context))
    }

    /** Consent for the open start. A cancelled start does not establish. */
    internal fun consent(context: Context): CoordStep {
        val saved = openRequestId
        val step = submitFact(
            NetFact(kind = "consent", generation = 0UL, requestId = saved),
            mono(),
            System.currentTimeMillis(),
        )
        perform(context, step)
        return step
    }

    internal fun rememberEnabled(context: Context): Boolean =
        DesireStore.update(context.noBackupFilesDir, ::enabledDesire)

    internal fun perform(context: Context, step: CoordStep): Boolean {
        var established = true
        if (step.establishGeneration != 0UL) {
            established = LockinVpnService.establish(context, step.establishGeneration.toLong())
        }
        if (step.teardownGeneration != 0UL) {
            LockinVpnService.teardown(context, step.teardownGeneration.toLong(), "")
        }
        if (openRequestId.isEmpty() &&
            (step.permissionGeneration != 0UL || step.establishGeneration != 0UL)
        ) {
            openRequestId = step.requestId
        }
        LockinVpnService.refreshStatusNotification()
        return established
    }

    private fun command(
        kind: String,
        tunnelId: String = "",
        target: String = "",
        consent: Boolean = false,
    ): CoordStep = submitCommand(
        NetCommand(
            kind = kind,
            tunnelId = tunnelId,
            targetRequestId = target,
            consentGranted = consent,
        ),
        mono(),
        System.currentTimeMillis(),
    )

    private fun mono(): ULong = SystemClock.elapsedRealtime().toULong()

    private fun kept(step: CoordStep): Boolean = step.status != "failed" &&
        step.status != "blocked_by_policy" &&
        step.status != "blocked_by_os" &&
        step.status != "superseded" &&
        step.status != "cancelled"

    internal fun networkingDesire(context: Context): String =
        DesireStore.read(context.noBackupFilesDir).networking

    private fun enabledDesire(current: NetDesire): NetDesire {
        val egress = when {
            current.egress == "block" || current.egress == "local_direct" -> current.egress
            activeId().isEmpty() -> "local_direct"
            else -> current.egress
        }
        return current.copy(networking = "enabled", egress = egress)
    }

    private fun activateSaved(
        context: Context,
        change: (NetDesire) -> NetDesire,
        run: () -> CoordStep,
    ): CoordStep {
        val commit = DesireStore.commitThen(context.noBackupFilesDir, change, run, ::kept)
        if (commit.rollbackFailed) Log.i(TAG, "desire rollback failed")
        return commit.value ?: refused("desire_write")
    }

    private fun prepare(context: Context) {
        val ready = sawBundle && NetworkSession.isOpen()
        if (!ready) {
            val bundle = runCatching { reapplyFlowEdits(context) }.getOrDefault(ByteArray(0))
            if (bundle.isNotEmpty()) rememberBundle(bundle)
            if (!NetworkSession.isOpen() && bundle.isNotEmpty()) {
                NetworkSession.ensure(context, bundle)
            }
        }
        if (shouldRunDeferredRestore(NetworkSession.isOpen(), isUserUnlocked(context), restoredAfterUnlock)) {
            restore(context)
        }
    }

    private fun sign(context: Context, text: String, now: Long): ByteArray =
        signWithSeed(DeviceSigningKey.seed(context), text, now)

    private fun signWithSeed(seed: ByteArray, text: String, now: Long): ByteArray = try {
        signWgQuick(seed, text, now)
    } catch (error: CoreException.Network) {
        raise(error.reason)
    } catch (error: CoreException) {
        raise(error.message ?: "session")
    }

    private fun encode(context: Context): ByteArray {
        val now = System.currentTimeMillis()
        val health = try {
            NetworkHealth.parseFrom(netHealth(now))
        } catch (_: CoreException) {
            NetworkHealth.getDefaultInstance()
        }
        val active = try {
            netActiveId()
        } catch (_: CoreException) {
            ""
        }
        val counts = try {
            UidByteCounts.parseFrom(netUidCounts())
        } catch (_: CoreException) {
            UidByteCounts.getDefaultInstance()
        }
        val dnsOn = runCatching { privateDnsEnabled(context) }.getOrDefault(false)
        val degraded = dnsOn || health.runningMode == NetworkMode.NETWORK_MODE_DNS_ONLY
        val builder = NetworkClientState.newBuilder()
            .setActiveId(active)
            .setHealth(health)
            .setLanBypass(mirror.lanBypass)
            .setLockdown(requireVpn)
            .setPrivateDnsDegraded(degraded)
            .setDomainAllow(
                DomainAllow.newBuilder()
                    .setEnabled(mirror.domainAllow)
                    .addAllNames(mirror.domains),
            )
            .setOnDemand(mirror.onDemand)
            .setByteCounts(counts)
            .addAllIncludedPackages(mirror.included)
            .addAllExcludedPackages(mirror.excluded)
            .setServiceRunning(VpnStatus.running)
            .setServiceNote(VpnStatus.note)
            .setConfiguredMode(mirror.configuredMode)
            .setTailsocksExcepted(tailsocksExcepted)
            .setBlockedRequestCount(
                runCatching { netBlockedRequestCount().toInt() }.getOrDefault(0),
            )
            .setTorStatus(torStatus())
        val seen = HashSet<String>()
        for (tunnel in mirror.tunnels.values) {
            seen.add(tunnel.id)
            val proto = if (tunnel.protocol != TunnelProtocol.TUNNEL_PROTOCOL_UNSPECIFIED) {
                tunnel.protocol
            } else {
                protocolOf(TunnelStore.text(context, tunnel.id).orEmpty())
            }
            builder.addTunnels(
                summary(
                    tunnel.id,
                    tunnel.name,
                    tunnel.endpoint,
                    tunnel.id == active,
                    proto,
                ),
            )
        }
        val listed = try {
            netListIds()
        } catch (_: CoreException) {
            emptyList()
        }
        for (id in listed) {
            if (!seen.add(id)) continue
            builder.addTunnels(
                summary(
                    id,
                    id,
                    "",
                    id == active,
                    protocolOf(TunnelStore.text(context, id).orEmpty()),
                ),
            )
        }
        return builder.build().toByteArray()
    }

    private fun summary(
        id: String,
        name: String,
        endpoint: String,
        active: Boolean,
        protocol: TunnelProtocol,
    ): TunnelSummary = TunnelSummary.newBuilder()
        .setId(id)
        .setName(name)
        .setEndpoint(endpoint)
        .setActive(active)
        .setProtocol(protocol)
        .addAllHops(mirror.hops)
        .build()

    /** Stored config, not the display name. Empty text stays unspecified. */
    private fun protocolOf(text: String): TunnelProtocol {
        if (text.isEmpty()) return TunnelProtocol.TUNNEL_PROTOCOL_UNSPECIFIED
        if (TorCoordinator.isTorConfig(text)) return TunnelProtocol.TUNNEL_PROTOCOL_TOR
        if (text.contains("[Interface]")) return TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD
        if (OpenVpnCoordinator.isOpenVpnConfig(text)) return TunnelProtocol.TUNNEL_PROTOCOL_OPENVPN
        return TunnelProtocol.TUNNEL_PROTOCOL_UNSPECIFIED
    }

    private fun uids(context: Context, packages: List<String>): List<UInt> {
        val manager = context.packageManager
        val resolved = ArrayList<UInt>(packages.size)
        for (name in packages) {
            if (name.isBlank()) continue
            val info = try {
                manager.getApplicationInfo(name, 0)
            } catch (_: PackageManager.NameNotFoundException) {
                refused("unknown_package")
            }
            resolved.add(info.uid.toUInt())
        }
        return resolved
    }

    private fun noteMode(bundle: ByteArray) {
        val network = try {
            val parsed = PolicyBundle.parseFrom(bundle)
            if (!parsed.hasNetwork()) return
            parsed.network
        } catch (_: Exception) {
            return
        }
        val mode = network.mode
        if (
            mode == NetworkMode.NETWORK_MODE_DNS_ONLY ||
            mode == NetworkMode.NETWORK_MODE_FULL_VPN
        ) {
            mirror.configuredMode = mode
        }
        tailsocksExcepted = network.exceptionsList.any { it.key == TAILSOCKS_PACKAGE }
    }

    private fun callGrant(id: String, body: () -> Unit) {
        try {
            body()
        } catch (error: CoreException.Network) {
            val grant = ffiGrant(error.reason)
            if (grant != null) missing(if (id.isEmpty()) grant else "$grant:$id")
            raise(error.reason)
        } catch (error: CoreException) {
            raise(error.message ?: "session")
        }
    }

    private inline fun <T> callGrantResult(id: String, body: () -> T): T {
        try {
            return body()
        } catch (error: CoreException.Network) {
            val grant = ffiGrant(error.reason)
            if (grant != null) missing(if (id.isEmpty()) grant else "$grant:$id")
            raise(error.reason)
        } catch (error: CoreException) {
            raise(error.message ?: "session")
        }
    }

    private fun call(body: () -> Unit) {
        try {
            body()
        } catch (error: CoreException.Network) {
            raise(error.reason)
        } catch (error: CoreException) {
            raise(error.message ?: "session")
        }
    }

    private fun reason(error: CoreException): String = when (error) {
        is CoreException.Network -> error.reason
        else -> error.message ?: "session"
    }

    private fun holdVpnStop(context: Context) {
        if (!stopNeedsChallenge(networkGuarded(), consumeVpnStopPass())) return
        val text = try {
            queueVpnStop(context)
        } catch (error: CoreException) {
            refused(error.message ?: "session")
        }
        if (text.isNotEmpty()) throw FlutterError("EDIT_CHALLENGE", text, null)
    }

    private fun holdForceSlotOff(context: Context, turningOn: Boolean) {
        if (!forceSlotOffNeedsChallenge(networkGuarded(), turningOn, consumeVpnForceSlotPass())) return
        val text = try {
            queueVpnForceSlotOff(context)
        } catch (error: CoreException) {
            refused(error.message ?: "session")
        }
        if (text.isNotEmpty()) throw FlutterError("EDIT_CHALLENGE", text, null)
    }

    private fun storedTorText(bridgeLine: String): String {
        val line = bridgeLine.trim()
        return if (line.isEmpty()) "tor:" else "tor:\n$line"
    }

    private fun bridgeFromStored(text: String): String =
        if (text.startsWith("tor:\n")) text.removePrefix("tor:\n").trim() else ""

    private fun writeTorSidecar(context: Context, bridgeLine: String, ptBinDir: String) {
        val arti = File(context.filesDir, "arti")
        if (!arti.isDirectory && !arti.mkdirs()) return
        File(arti, "bridge-line").writeText(bridgeLine.trim())
        File(arti, "pt-bin-dir").writeText(ptBinDir.trim())
    }

    private fun raise(reason: String): Nothing {
        val grant = ffiGrant(reason)
        if (grant != null) missing(grant)
        refused(reason)
    }

    private fun missing(message: String): Nothing =
        throw FlutterError("MISSING_GRANT", message, null)

    private fun refused(reason: String): Nothing =
        throw FlutterError("refused", reason, null)
}

private class ClientMirror {
    val tunnels = LinkedHashMap<String, StoredTunnel>()
    var included: List<String> = emptyList()
    var excluded: List<String> = emptyList()
    var domainAllow = false
    var domains: List<String> = emptyList()
    var lanBypass = false
    var hops: List<String> = emptyList()
    var onDemand: OnDemandRules = OnDemandRules.getDefaultInstance()
    var configuredMode: NetworkMode = NetworkMode.NETWORK_MODE_FULL_VPN

    fun put(
        id: String,
        name: String,
        endpoint: String,
        protocol: TunnelProtocol = TunnelProtocol.TUNNEL_PROTOCOL_UNSPECIFIED,
    ) {
        tunnels[id] = StoredTunnel(id, name, endpoint, protocol)
    }

    fun remove(id: String) {
        tunnels.remove(id)
    }
}

private class StoredTunnel(
    val id: String,
    val name: String,
    val endpoint: String,
    val protocol: TunnelProtocol,
)
