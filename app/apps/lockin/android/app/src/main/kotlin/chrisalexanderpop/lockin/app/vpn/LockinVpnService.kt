package chrisalexanderpop.lockin.app.vpn

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.VpnService
import android.os.Handler
import android.os.Build
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.system.OsConstants
import android.util.Log
import androidx.core.content.ContextCompat
import dev.lockin.enforcer.TAILSOCKS_PACKAGE
import dev.lockin.enforcer.LockinNotificationHub
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.refreshNetworkRulesAsync
import chrisalexanderpop.lockin.app.MainActivity
import chrisalexanderpop.lockin.app.R
import uniffi.lockin_ffi.CoordStep
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.NetFact
import uniffi.lockin_ffi.NetIo
import uniffi.lockin_ffi.enqueueBuddyBrowsing
import uniffi.lockin_ffi.submitFact
import dev.lockin.enforcer.UnknownBrowsers
import uniffi.lockin_ffi.netAdvanceCoordinator
import uniffi.lockin_ffi.netApplyObserved
import uniffi.lockin_ffi.netDnsProbeSpec
import uniffi.lockin_ffi.netForceHandshake
import uniffi.lockin_ffi.netForwardAdvance
import uniffi.lockin_ffi.netForwardClose
import uniffi.lockin_ffi.netForwardOffer
import uniffi.lockin_ffi.netForwardReply
import uniffi.lockin_ffi.netForwardReset
import uniffi.lockin_ffi.netForwardTakeReleased
import uniffi.lockin_ffi.netLastDns
import uniffi.lockin_ffi.netOnPacket
import uniffi.lockin_ffi.netPoll
import uniffi.lockin_ffi.netReceiveDns
import uniffi.lockin_ffi.netReceiveUpstream
import uniffi.lockin_ffi.netSetOwnUid
import uniffi.lockin_ffi.netTakeFacts
import uniffi.lockin_ffi.netTorClearProtector
import uniffi.lockin_ffi.netTorPrepare
import uniffi.lockin_ffi.netTorSetProtector
import uniffi.lockin_ffi.netOpenvpnClearProtector
import uniffi.lockin_ffi.netOpenvpnPrepare
import uniffi.lockin_ffi.netOpenvpnSetProtector
import uniffi.lockin_ffi.networkRuntime
import uniffi.lockin_ffi.stampedHop
import uniffi.lockin_ffi.TorSocketProtector
import uniffi.lockin_ffi.OpenVpnSocketProtector
import java.io.File
import java.io.FileDescriptor
import java.net.InetAddress
import java.net.InetSocketAddress
import java.nio.ByteBuffer
import java.nio.channels.DatagramChannel
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * Holds the single VPN slot and drives the process-wide netcore session.
 * The session stays threadless: this service owns the thread, the scratch
 * buffer stays inside the FFI mutex, and netcore is only polled.
 *
 * The user starts it from the network screen after VPN consent. Local capture
 * uses 10.7.0.2 when no WireGuard profile is stored. Device owner is not required.
 */
class LockinVpnService : VpnService() {
    private val running = AtomicBoolean(false)
    private val loopGeneration = AtomicLong(0)
    private val tunRef = AtomicReference<ParcelFileDescriptor?>(null)
    private val channelRef = AtomicReference<DatagramChannel?>(null)
    private var worker: Thread? = null
    private val closing = ClosingGenerations()
    private var noted: String? = null
    private var notedDnsAt = 0L
    private var foreground = false
    private var trafficLoggedAt = 0L
    private var outerSentPackets = 0
    private var outerSentBytes = 0L
    private var outerReceivedPackets = 0
    private var outerReceivedBytes = 0L
    private var sendWouldBlock = 0
    private var sendFailures = 0
    private var tunWrittenPackets = 0
    private var tunWriteFailures = 0
    private var lastSendFailure = ""
    private var lastSendEndpoint = ""
    private val leakDefense = LeakDefenseEngine(
        networkState = LockdownWatch.NetworkChurnState.CONNECTED_WIFI,
        isUpstreamV4Only = true,
        lockdownEngaged = true,
    )
    @Volatile private var currentShape: TunInterface? = null
    @Volatile private var currentBypass: List<String> = emptyList()
    private val reconfigureRequested = AtomicBoolean(false)
    private val wakeRef = AtomicReference<WakePipe?>(null)
    private val leakDefenseDirty = AtomicBoolean(true)
    private val udpRebindRequested = AtomicBoolean(false)
    private var leakDefenseCheckedAt = 0L
    private val privateDnsDirty = AtomicBoolean(true)
    private val uidPackageCache = ConcurrentHashMap<Int, String>()
    private val flowOwnerCache = HashMap<FlowOwnerKey, CachedFlowOwner>(256)
    private val tcpV4OwnerCache = HashMap<Long, CachedFlowOwner>(256)
    private val udpV4OwnerCache = HashMap<Long, CachedFlowOwner>(256)
    private val lastContactedEndpointIp = AtomicReference("")
    @Volatile private var cachedConnectivity: ConnectivityManager? = null
    @Volatile private var cachedPowerManager: PowerManager? = null
    private val lastProbeAtMs = AtomicLong(0L)
    private val probeInFlight = AtomicBoolean(false)
    private val consecutiveDnsFailures = AtomicInteger(0)
    private var consecutiveSendErrors = 0
    private var handshakeWaitSinceMs = 0L
    private var lastStallRefreshAtMs = 0L
    @Volatile private var peerLive = false
    private val openVpnTcp = OpenVpnTcpLink()
    private var pushedShape: TunInterface? = null
    private var lastOpenVpnPush = ""
    @Volatile private var activeTunnelId = ""
    private var cachedOpenVpnId = ""
    private var cachedOpenVpnText: String? = null
    private var cachedOpenVpnIsProfile = false
    private var cachedOpenVpnIsTcp = false
    private var cachedOpenVpnStatusAtMs = 0L
    private var cachedOpenVpnBlocksCleartext = false

    private data class FlowOwnerKey(
        val protocol: Int,
        val localPort: Int,
        val remotePort: Int,
        val remoteAddress: InetAddress,
    )

    private data class CachedFlowOwner(
        val uid: Int,
        val appId: String,
        val expiresAtMs: Long,
    )

    override fun onCreate() {
        super.onCreate()
        activeService = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val fromFgs = intent?.getBooleanExtra(EXTRA_FROM_FGS, false) == true
        var generation = intent?.getLongExtra(EXTRA_GENERATION, 0L) ?: 0L
        if (intent?.action == ACTION_STOP) {
            if (generation != 0L && generation == liveGeneration.get()) {
                shutdown(intent.getStringExtra(EXTRA_NOTE).orEmpty(), generation)
            } else if (!running.get()) {
                stopSelf()
            }
            return START_NOT_STICKY
        }
        if (generation == 0L) {
            NetworkControls.ensureRestoredIfUnlocked(this)
            val existing = liveGeneration.get()
            if (existing != 0L && running.get()) {
                if (!foreground) goForeground()
                return START_STICKY
            }
            val alwaysOn = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                runCatching { isAlwaysOn }.getOrDefault(false)
            } else {
                false
            }
            val sysGen = NetworkControls.startFromSystem(this, alwaysOn = alwaysOn)
            if (sysGen <= 0L) {
                if (fromFgs && !foreground) {
                    goForeground()
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    LockinNotificationHub.remove(this, NOTIFICATION_SOURCE)
                }
                stopSelf()
                return START_NOT_STICKY
            }
            liveGeneration.set(sysGen)
            generation = sysGen
        }
        if (generation != liveGeneration.get()) {
            if (fromFgs && !foreground) {
                goForeground()
                if (!running.get()) {
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    LockinNotificationHub.remove(this, NOTIFICATION_SOURCE)
                    stopSelf()
                }
            }
            return if (running.get()) START_STICKY else START_NOT_STICKY
        }
        liveStartId.set(startId)
        NetworkControls.ensureSession(this)
        val foreground = goForeground()
        if (!foreground.ok) {
            liveGeneration.compareAndSet(generation, 0L)
            VpnStatus.note = foreground.note
            noteCapture("capture_gone", generation)
            stopSelf()
            return START_NOT_STICKY
        }
        val oldLoop = loopGeneration.get()
        if (oldLoop == generation && running.get()) {
            return START_STICKY
        }
        val shape = tunShape()
        val oldLive = liveGeneration.get()
        if (oldLoop != 0L && oldLoop != generation) closing.ask(oldLoop)
        if (oldLive != 0L && oldLive != generation && oldLive != oldLoop) closing.ask(oldLive)
        stopLoop()
        startLoop(shape, generation)
        return START_STICKY
    }

    override fun onRevoke() {
        val generation = liveGeneration.get()
        NetworkControls.disableFromRevoke(this)
        if (generation != 0L) {
            noteCapture("capture_revoked", generation)
        }
        shutdown(NOTE_REVOKED, generation)
    }

    override fun onDestroy() {
        if (activeService === this) activeService = null
        val generation = loopGeneration.get()
        stopLoop()
        if (generation == 0L || liveGeneration.get() != generation) {
            super.onDestroy()
            return
        }
        if (closing.contains(generation)) {
            submitExitFact("teardown_finished", generation)
        } else {
            noteCapture("capture_gone", generation)?.let { }
        }
        if (liveGeneration.compareAndSet(generation, 0L) && VpnStatus.running) {
            VpnStatus.running = false
            NetworkControls.publish(this)
        }
        super.onDestroy()
    }

    private fun tunShape(): TunInterface {
        val id = NetworkControls.activeId()
        val text = if (id.isEmpty()) null else TunnelStore.text(this, id)
        if (text != null) return tunInterface(text)
        if (id.isNotEmpty()) Log.i(TAG, "active upstream $id is not stored")
        return localCaptureShape()
    }

    private fun shutdown(note: String, generation: Long) {
        val signal = planShutdown(generation, liveGeneration.get())
        if (!signal.accept) return
        if (signal.markAbsent || signal.clearGeneration) {
            Log.i(TAG, "teardown $generation stayed draining")
            return
        }
        val current = worker
        val onWorker = current === Thread.currentThread()
        val alive = current != null && current.isAlive && !onWorker
        if (note.isNotEmpty()) Log.i(TAG, "stop: $note")
        VpnStatus.note = note
        if (alive || onWorker) closing.ask(generation)
        stopLoop()
        if (!alive && !onWorker) {
            finishStopped(generation, WorkerStop.Teardown, "", resourcesStopped = true)
        }
    }

    private fun goForeground(): CarrierReady {
        return try {
            startForeground(
                LockinNotificationHub.NOTIFICATION_ID,
                statusNotification(),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
            )
            foreground = true
            foregroundReady(started = true)
        } catch (error: RuntimeException) {
            foreground = false
            Log.i(TAG, "foreground ${error.javaClass.simpleName}")
            foregroundReady(started = false)
        }
    }

    private fun statusNotification(): Notification {
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_CLEAR_TOP or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP,
                )
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val title = networkStatusTitle(runtimeBytes())
        LockinNotificationHub.noteNetworkStatus(title)
        return LockinNotificationHub.post(
            context = this,
            source = NOTIFICATION_SOURCE,
            title = title,
            detail = "Lock-In is protecting network traffic",
            channelId = CHANNEL,
            channelName = "Lock-In VPN",
            importance = NotificationManager.IMPORTANCE_LOW,
            priority = 40,
            foreground = true,
            ongoing = true,
            category = Notification.CATEGORY_SERVICE,
            contentIntent = open,
            smallIcon = R.drawable.ic_vpn_notification,
        )
    }

    private fun refreshTitle() {
        if (!foreground) return
        statusNotification()
    }

    private fun runtimeBytes(): ByteArray = try {
        networkRuntime()
    } catch (error: Exception) {
        Log.i(TAG, "runtime ${error.javaClass.simpleName}")
        ByteArray(0)
    }

    private fun startLoop(shape: TunInterface, generation: Long) {
        if (generation != 0L && generation != liveGeneration.get()) return
        if (!running.compareAndSet(false, true)) return
        val started = startWorker(generation)
        val held = started.generation
        loopGeneration.set(held)
        // The Rust protectors and capture owner are process-wide. Wait for
        // the old worker's finally block here, never on Android's main thread.
        worker = Thread({
            synchronized(workerLock) {
                if (currentWorker(held)) {
                    runLoop(shape, held)
                } else if (closing.take(held)) {
                    finishStopped(held, WorkerStop.Teardown, "", resourcesStopped = true)
                }
            }
        }, "lockin-vpn").also { it.start() }
    }

    private fun currentWorker(generation: Long): Boolean =
        running.get() && loopGeneration.get() == generation && liveGeneration.get() == generation

    private fun pokeLoop() {
        wakeRef.get()?.wake()
    }

    private fun stopLoop() {
        running.set(false)
        pokeLoop()
        tunRef.getAndSet(null)?.closeQuiet()
        channelRef.getAndSet(null)?.closeQuiet()
        if (stopJoinsWorker()) error("stop must not join the worker")
        worker = null
    }

    private fun runLoop(shape: TunInterface, generation: Long) {
        val wake = WakePipe.open()
        wakeRef.set(wake)
        prepareTorUpstream()
        prepareOpenVpnUpstream()
        var failure: Exception? = null
        try {
            drive(shape, wake, generation)
        } catch (error: Exception) {
            Log.i(TAG, "loop ended ${error.javaClass.simpleName}")
            // A close during an asked teardown is not capture loss. The fact waits until the sockets stop.
            if (!closing.contains(generation)) failure = error
        } finally {
            wakeRef.compareAndSet(wake, null)
            wake.close()
            try {
                netTorClearProtector()
            } catch (_: Exception) {
            }
            try {
                netOpenvpnClearProtector()
            } catch (_: Exception) {
            }
            openVpnTcp.close()
            if (generation != 0L) {
                try {
                    netForwardClose(generation.toULong())
                } catch (_: CoreException) {
                    // Forward generation already closed or session stopped.
                }
            }
            val teardown = closing.take(generation)
            val live = liveGeneration.get()
            val newer = generation != 0L && live != 0L && live != generation
            // The successor cannot own these until workerLock is released.
            currentShape = null
            pushedShape = null
            lastOpenVpnPush = ""
            PacketTrace.markTun(false)
            tunRef.getAndSet(null)?.closeQuiet()
            channelRef.getAndSet(null)?.closeQuiet()
            val stop = when {
                failure != null -> WorkerStop.Failed
                teardown -> WorkerStop.Teardown
                else -> WorkerStop.Ended
            }
            if (stop == WorkerStop.Ended) {
                if (newer) return
                val unasked = running.getAndSet(false)
                if (generation != 0L) liveGeneration.compareAndSet(generation, 0L)
                VpnStatus.running = false
                NetworkControls.publish(this)
                if (unasked) {
                    Handler(Looper.getMainLooper()).post {
                        val currentLive = liveGeneration.get()
                        if (currentLive == 0L || currentLive == generation) {
                            stopForeground(STOP_FOREGROUND_REMOVE)
                            LockinNotificationHub.remove(this@LockinVpnService, NOTIFICATION_SOURCE)
                            stopSelf()
                        }
                    }
                }
                return
            }
            finishStopped(
                generation,
                stop,
                failure?.javaClass?.simpleName.orEmpty(),
                resourcesStopped = true,
            )
        }
    }

    private fun finishStopped(
        generation: Long,
        stop: WorkerStop,
        failureName: String,
        resourcesStopped: Boolean,
    ) {
        val probed = planWorkerExit(
            generation,
            liveGeneration.get(),
            stop,
            resourcesStopped,
            factConfirmed = false,
            failureName = failureName,
        )
        val confirmed = if (probed.factKind == null || probed.generation == 0L) {
            false
        } else {
            submitExitFact(probed.factKind, probed.generation)
        }
        val plan = planWorkerExit(
            generation,
            liveGeneration.get(),
            stop,
            resourcesStopped,
            factConfirmed = confirmed,
            failureName = failureName,
        )
        if (plan.note != null) VpnStatus.note = plan.note
        if (!confirmed && stop == WorkerStop.Teardown) {
            Log.i(TAG, "teardown was not confirmed")
            return
        }
        if (!plan.markServiceDown) return
        if (liveGeneration.get() != generation && liveGeneration.get() != 0L) return
        if (plan.clearGeneration) liveGeneration.compareAndSet(generation, 0L)
        running.set(false)
        VpnStatus.running = false
        NetworkControls.publish(this)
        if (!plan.stopService) return
        Handler(Looper.getMainLooper()).post {
            if (liveGeneration.get() != generation && liveGeneration.get() != 0L) return@post
            stopForeground(STOP_FOREGROUND_REMOVE)
            LockinNotificationHub.remove(this@LockinVpnService, NOTIFICATION_SOURCE)
            stopSelf()
        }
    }

    private fun submitExitFact(kind: String, generation: Long): Boolean {
        return try {
            submitFact(
                NetFact(kind = kind, generation = generation.toULong()),
                SystemClock.elapsedRealtime().toULong(),
                System.currentTimeMillis(),
            )
            refreshTitle()
            true
        } catch (error: CoreException) {
            Log.i(TAG, "fact ${error.message}")
            false
        }
    }

    private fun drive(
        shape: TunInterface,
        wake: WakePipe,
        generation: Long,
    ) {
        runCatching { netSetOwnUid(android.os.Process.myUid().toUInt()) }
        PacketTrace.markTun(false)
        val initialTun = establishTun(shape)
        if (initialTun == null) {
            Log.i(TAG, "tun was not established")
            if (generation == liveGeneration.get()) {
                noteCapture("capture_gone", generation)
                VpnStatus.note = NOTE_NO_TUN
            }
            return
        }
        if (generation != 0L && liveGeneration.get() != generation) {
            initialTun.closeQuiet()
            return
        }
        tunRef.set(initialTun)
        currentShape = shape
        currentBypass = NetworkControls.bypassPackages()
        PacketTrace.markTun(true)
        val initialUdp = openProtectedUdp(generation) ?: return
        val (initialChannel, initialUdpPfd) = initialUdp
        val up = if (generation == 0L) null else noteCapture("capture_up", generation)
        if (generation != 0L && up?.status != "applied") {
            Log.i(TAG, "capture_up rejected status=${up?.status} generation=$generation")
            initialUdpPfd.closeQuiet()
            channelRef.getAndSet(null)?.closeQuiet()
            tunRef.getAndSet(null)?.closeQuiet()
            PacketTrace.markTun(false)
            if (liveGeneration.get() == generation) VpnStatus.note = NOTE_NO_TUN
            return
        }
        // capture_up may have just auto-activated a WireGuard/OpenVPN profile whose
        // interface address/MTU differs from the initial placeholder shape (e.g. 10.7.0.2
        // vs 10.14.0.2/16). Reconfigure TUN immediately so outbound source IPs match.
        val activeTunFd = hotSwapTun(initialTun.fileDescriptor)
        VpnStatus.running = true
        VpnStatus.note = ""
        LockinNotificationHub.noteSessionStart()
        NetworkControls.publish(this)
        val unregisterWatchers = registerSignalWatchers(generation)
        try {
            pump(activeTunFd, initialUdpPfd, initialChannel, wake, generation)
        } finally {
            unregisterWatchers()
        }
    }

    private fun openProtectedUdp(generation: Long): Pair<DatagramChannel, ParcelFileDescriptor>? {
        val channel = DatagramChannel.open()
        channel.configureBlocking(false)
        runCatching {
            channel.socket().receiveBufferSize = SOCKET_BUFFER_BYTES
            channel.socket().sendBufferSize = SOCKET_BUFFER_BYTES
        }
        val bound = try {
            channel.bind(null)
            true
        } catch (error: Exception) {
            Log.i(TAG, "bind ${error.javaClass.simpleName}")
            false
        }
        val bind = bindReady(bound)
        if (!bind.ok) {
            channel.closeQuiet()
            tunRef.getAndSet(null)?.closeQuiet()
            PacketTrace.markTun(false)
            refuseCarrier(generation, bind.note)
            return null
        }
        val protect = protectReady(protect(channel.socket()))
        if (!protect.ok) {
            Log.i(TAG, "upstream socket was not protected")
            channel.closeQuiet()
            tunRef.getAndSet(null)?.closeQuiet()
            PacketTrace.markTun(false)
            refuseCarrier(generation, protect.note)
            return null
        }
        channelRef.set(channel)
        val udp = ParcelFileDescriptor.fromDatagramSocket(channel.socket())
        return channel to udp
    }

    private fun rebindProtectedUdp(reason: String): Pair<DatagramChannel, ParcelFileDescriptor>? {
        val channel = try {
            DatagramChannel.open()
        } catch (error: Exception) {
            Log.i(TAG, "udp rebind open failed reason=$reason error=${error.javaClass.simpleName}")
            return null
        }
        val udp = try {
            channel.configureBlocking(false)
            runCatching {
                channel.socket().receiveBufferSize = SOCKET_BUFFER_BYTES
                channel.socket().sendBufferSize = SOCKET_BUFFER_BYTES
            }
            channel.bind(null)
            check(protect(channel.socket())) { "carrier not protected" }
            ParcelFileDescriptor.fromDatagramSocket(channel.socket())
        } catch (error: Exception) {
            Log.i(TAG, "udp rebind failed reason=$reason error=${error.javaClass.simpleName}")
            channel.closeQuiet()
            return null
        }
        val previous = channelRef.getAndSet(channel)
        previous?.closeQuiet()
        Log.i(TAG, "rebound protected udp socket reason=$reason")
        return channel to udp
    }

    private fun registerSignalWatchers(generation: Long): () -> Unit {
        leakDefenseDirty.set(true)
        privateDnsDirty.set(true)
        val connectivity = getSystemService(ConnectivityManager::class.java)
        cachedConnectivity = connectivity
        val callback = object : ConnectivityManager.NetworkCallback() {
            private fun resample() {
                if (!currentWorker(generation)) return
                leakDefenseDirty.set(true)
                pokeLoop()
            }

            override fun onAvailable(network: Network) = resample()
            override fun onLost(network: Network) = resample()
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) = resample()
        }
        val callbackRegistered = if (connectivity != null) {
            runCatching {
                val request = NetworkRequest.Builder()
                    .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                    .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                    .build()
                connectivity.registerNetworkCallback(request, callback)
                true
            }.getOrDefault(false)
        } else {
            false
        }
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                if (!currentWorker(generation)) return
                leakDefenseDirty.set(true)
                privateDnsDirty.set(true)
                pokeLoop()
            }
        }
        val resolver = contentResolver
        val uris = listOfNotNull(
            Settings.Global.getUriFor(Settings.Global.AIRPLANE_MODE_ON),
            Settings.Global.getUriFor("private_dns_mode"),
            Settings.Global.getUriFor("private_dns_specifier"),
            Settings.Secure.getUriFor("always_on_vpn_lockdown"),
        )
        var observerRegistered = false
        for (uri in uris) {
            runCatching {
                resolver.registerContentObserver(uri, false, observer)
                observerRegistered = true
            }
        }
        return {
            if (callbackRegistered && connectivity != null) {
                runCatching { connectivity.unregisterNetworkCallback(callback) }
            }
            if (observerRegistered) {
                runCatching { resolver.unregisterContentObserver(observer) }
            }
        }
    }

    /** Bind or protect failed. Do not publish capture_up or mark the service running. */
    private fun refuseCarrier(generation: Long, note: String) {
        if (generation == liveGeneration.get()) {
            noteCapture("capture_gone", generation)
            VpnStatus.note = note
            VpnStatus.running = false
            NetworkControls.publish(this)
        }
    }

    private fun establishTun(shape: TunInterface): ParcelFileDescriptor? {
        repeat(ESTABLISH_TRIES) { attempt ->
            val tun = try {
                tunBuilder(shape).establish()
            } catch (_: SecurityException) {
                null
            } catch (_: IllegalStateException) {
                null
            } catch (_: IllegalArgumentException) {
                null
            }
            if (tun != null) return tun
            if (attempt < ESTABLISH_TRIES - 1) Thread.sleep(ESTABLISH_WAIT_MS)
        }
        return null
    }

    private fun tunBuilder(shape: TunInterface): Builder {
        val builder = Builder()
            .setSession("Lock-In")
            .setMtu(shape.mtu)
            // Inherit the physical network's metering, including mobile data.
            .setMetered(false)
            .setBlocking(false)
        for (address in shape.addresses) builder.addAddress(address.host, address.prefix)
        if (shape.addresses.none { !it.v6 }) builder.addAddress(OWNER_V4, 32)
        builder.addRoute("0.0.0.0", 0)
        Ipv6Capture.apply(builder, shape)
        builder.addDnsServer(FALLBACK_DNS)
        for (name in listOf(TAILSOCKS_PACKAGE) + NetworkControls.bypassPackages()) {
            if (name == packageName) continue
            try {
                builder.addDisallowedApplication(name)
            } catch (_: PackageManager.NameNotFoundException) {
                Log.i(TAG, "bypass $name is not installed")
            }
        }
        return builder
    }

    private fun hotSwapTun(currentTun: FileDescriptor): FileDescriptor {
        val nextShape = pushedShape ?: tunShape()
        val nextBypass = NetworkControls.bypassPackages()
        if (nextShape == currentShape && nextBypass == currentBypass) return currentTun
        val next = establishTun(nextShape) ?: return currentTun
        val old = tunRef.getAndSet(next)
        currentShape = nextShape
        currentBypass = nextBypass
        old?.closeQuiet()
        Log.i(TAG, "reconfigured tun mtu=${nextShape.mtu} bypass=${nextBypass.size}")
        return next.fileDescriptor
    }

    private fun pump(
        initialTun: FileDescriptor,
        initialUdpPfd: ParcelFileDescriptor,
        initialChannel: DatagramChannel,
        wake: WakePipe,
        generation: Long,
    ) {
        fun newDirect() = DirectForward(generation, { protect(it) }, { protect(it) }, wake::wake)
        var dns = DnsForward(wake::wake)
        var direct = newDirect()
        val recovery = UnderlayRecovery()
        var tun = initialTun
        var udpPfd = initialUdpPfd
        var channel = initialChannel
        val poller = TunPoller(tun, udpPfd.fileDescriptor, wake.readFd)
        lastProbeAtMs.set(0L)
        probeInFlight.set(false)
        consecutiveDnsFailures.set(0)
        consecutiveSendErrors = 0
        peerLive = false
        leakDefenseDirty.set(true)
        privateDnsDirty.set(true)
        udpRebindRequested.set(false)
        lastContactedEndpointIp.set("")
        trafficLoggedAt = SystemClock.elapsedRealtime()
        handshakeWaitSinceMs = trafficLoggedAt
        lastStallRefreshAtMs = 0L
        var lastActivityMs = trafficLoggedAt
        var lastObservedAtMs = 0L
        var lastForwardAdvanceAtMs = 0L
        var lastPollAtMs = 0L
        var lastOpenVpnPushAtMs = 0L
        var lastRulesRefreshAtMs = trafficLoggedAt
        var forceHousekeeping = true
        activeTunnelId = NetworkControls.activeId()
        clearFlowOwners()
        resetTrafficCounters()
        val packet = ByteArray(PACKET_BYTES)
        val inbound = ByteBuffer.allocate(PACKET_BYTES)
        try {
            while (currentWorker(generation)) {
                val nowMono = SystemClock.elapsedRealtime()
                val nextTunnelId = NetworkControls.activeId()
                if (nextTunnelId != activeTunnelId) {
                    activeTunnelId = nextTunnelId
                    pushedShape = null
                    lastOpenVpnPush = ""
                    peerLive = false
                    handshakeWaitSinceMs = nowMono
                    lastStallRefreshAtMs = 0L
                    lastContactedEndpointIp.set("")
                    if (openVpnActive()) prepareOpenVpnUpstream()
                    leakDefenseDirty.set(true)
                    reconfigureRequested.set(true)
                    forceHousekeeping = true
                }
                if (reconfigureRequested.compareAndSet(true, false)) {
                    tun = hotSwapTun(tun)
                    poller.updateTun(tun)
                    lastActivityMs = nowMono
                    forceHousekeeping = true
                }
                val screenInteractive = isScreenInteractive()
                val loopIdleMs = (nowMono - lastActivityMs).coerceAtLeast(0L)
                val rulesDue = if (screenInteractive) RULES_REFRESH_MS else RULES_REFRESH_SCREEN_OFF_MS
                if (nowMono - lastRulesRefreshAtMs >= rulesDue) {
                    lastRulesRefreshAtMs = nowMono
                    refreshNetworkRulesAsync(this)
                }
                notePrivateDns()
                val change = refreshLeakDefense(recovery, nowMono)
                if (change?.retire == true) {
                    dns.close()
                    openVpnTcp.close()
                    for (flow in direct.close()) resetDirect(tun, generation, flow)
                    // Also discard UDP seats and half-open TCPs with no physical
                    // socket yet. The next offer recreates this capture's stack.
                    runCatching { netForwardClose(generation.toULong()) }
                    clearFlowOwners()
                    direct = newDirect()
                    dns = DnsForward(wake::wake)
                    probeInFlight.set(false)
                    lastProbeAtMs.set(0L)
                    consecutiveDnsFailures.set(0)
                    forceHousekeeping = true
                }
                if (change?.reportLoss == true) noteFact("route_failed", generation)
                if (change?.rebind == true) {
                    udpRebindRequested.set(true)
                    if (openVpnActive()) {
                        openTcpCarrier()
                        OpenVpnCoordinator.requestHandshakeRestart(filesDir)
                    }
                    if (!peerLive) refreshEndpoint(dns, generation)
                }
                if (recovery.canRebind(nowMono) && udpRebindRequested.compareAndSet(true, false)) {
                    val reason = if (consecutiveSendErrors >= SEND_ERROR_REBIND_THRESHOLD) "send_error" else "underlay"
                    val rebound = rebindProtectedUdp(reason)
                    if (rebound != null) {
                        val (nextChannel, nextUdpPfd) = rebound
                        udpPfd.closeQuiet()
                        channel = nextChannel
                        udpPfd = nextUdpPfd
                        poller.updateUdp(udpPfd.fileDescriptor)
                        consecutiveSendErrors = 0
                        lastContactedEndpointIp.set("")
                        if (activeTunnelId.isNotEmpty()) runCatching { netForceHandshake() }
                        if (leakDefenseDirty.get()) {
                            udpRebindRequested.set(true)
                        } else if (recovery.rebound()) {
                            noteFact("direct_ready", generation)
                        }
                        lastActivityMs = nowMono
                    } else {
                        udpRebindRequested.set(true)
                        if (recovery.rebindFailed(nowMono)) noteFact("route_failed", generation)
                    }
                    forceHousekeeping = true
                }
                if (forceHousekeeping || (openVpnActive() && nowMono - lastOpenVpnPushAtMs >= OPENVPN_PUSH_CHECK_MS)) {
                    lastOpenVpnPushAtMs = nowMono
                    if (openVpnActive()) noteOpenVpnPush()
                }
                val housekeepingDue = when {
                    loopIdleMs < 1_000L -> HOUSEKEEPING_INTERVAL_MS
                    loopIdleMs < 10_000L -> HOUSEKEEPING_IDLE_MS
                    else -> HOUSEKEEPING_DEEP_IDLE_MS
                }
                if (forceHousekeeping || nowMono - lastObservedAtMs >= housekeepingDue) {
                    lastObservedAtMs = nowMono
                    try {
                        if (netAdvanceCoordinator(nowMono.toULong(), System.currentTimeMillis())) {
                            refreshTitle()
                            NetworkControls.publish(this)
                        }
                    } catch (error: CoreException) {
                        Log.i(TAG, "advance ${error.message}")
                    }
                    applyObserved()
                }
                if (drainDns(tun, channel, dns, direct, generation)) {
                    lastActivityMs = SystemClock.elapsedRealtime()
                }
                val directActive = drainDirect(tun, direct, generation)
                if (directActive) {
                    lastActivityMs = SystemClock.elapsedRealtime()
                }
                val hasActiveDirect = direct.hasActiveFlows()
                val forwardDue = when {
                    hasActiveDirect && loopIdleMs < 2_000L -> FORWARD_ADVANCE_INTERVAL_MS
                    hasActiveDirect && loopIdleMs < 10_000L -> FORWARD_IDLE_ADVANCE_MS
                    hasActiveDirect -> FORWARD_DEEP_IDLE_ADVANCE_MS
                    loopIdleMs < 10_000L -> FORWARD_DEEP_IDLE_ADVANCE_MS
                    else -> HOUSEKEEPING_DEEP_IDLE_MS
                }
                if (
                    directActive ||
                    forceHousekeeping ||
                    nowMono - lastForwardAdvanceAtMs >= forwardDue
                ) {
                    lastForwardAdvanceAtMs = nowMono
                    try {
                        val pumped = netForwardAdvance(generation.toULong(), SystemClock.elapsedRealtime())
                        for (out in pumped.tun) writeTun(tun, out)
                        val released = netForwardTakeReleased(generation.toULong())
                        for (flowId in released) {
                            direct.release(flowId)
                        }
                        if (pumped.tun.isNotEmpty() || released.isNotEmpty()) {
                            lastActivityMs = SystemClock.elapsedRealtime()
                        }
                    } catch (error: CoreException) {
                        Log.i(TAG, "forward advance ${error.message}")
                    }
                }
                val hasUpstream = activeTunnelId.isNotEmpty()
                val pollDue = when {
                    !hasUpstream -> if (loopIdleMs < 2_000L) POLL_LOCAL_ACTIVE_MS else HOUSEKEEPING_DEEP_IDLE_MS
                    !peerLive && nowMono - handshakeWaitSinceMs < 15_000L -> POLL_HANDSHAKE_INTERVAL_MS
                    !peerLive -> POLL_LOCAL_ACTIVE_MS
                    loopIdleMs < 3_000L -> POLL_LIVE_INTERVAL_MS
                    loopIdleMs < 10_000L -> HOUSEKEEPING_IDLE_MS
                    else -> HOUSEKEEPING_DEEP_IDLE_MS
                }
                if (forceHousekeeping || nowMono - lastPollAtMs >= pollDue) {
                    lastPollAtMs = nowMono
                    var burst = 0
                    while (burst < POLL_BURST_MAX && currentWorker(generation)) {
                        val polled = call { netPoll(System.currentTimeMillis()) } ?: break
                        if (polled.tag == "none" || polled.tag == "idle") break
                        burst++
                        lastActivityMs = SystemClock.elapsedRealtime()
                        route(tun, channel, polled, dns, direct, generation)
                    }
                    noteSession(dns, generation)
                }
                if (!peerLive && hasUpstream) {
                    val waitElapsed = nowMono - handshakeWaitSinceMs
                    if (
                        waitElapsed >= HANDSHAKE_STALL_REFRESH_MS &&
                        nowMono - lastStallRefreshAtMs >= HANDSHAKE_STALL_REFRESH_MS
                    ) {
                        lastStallRefreshAtMs = nowMono
                        if (recovery.available) refreshEndpoint(dns, generation)
                    }
                }
                val probeDue = if (screenInteractive) PROBE_INTERVAL_MS else PROBE_INTERVAL_SCREEN_OFF_MS
                if (recovery.available && peerLive && SystemClock.elapsedRealtime() - lastProbeAtMs.get() >= probeDue) {
                    triggerReachabilityProbe(dns, generation, force = false)
                }
                noteTraffic(generation)
                forceHousekeeping = false
                val nowForWait = SystemClock.elapsedRealtime()
                val idleMs = (nowForWait - lastActivityMs).coerceAtLeast(0L)
                val idleWait = when {
                    !screenInteractive && idleMs >= 30_000L && (!hasUpstream || peerLive) ->
                        SCREEN_OFF_IDLE_POLL_MS
                    else -> idlePollTimeoutMs(idleMs)
                }
                var waitMs = direct.inbound.waitMs(nowForWait, recovery.waitMs(nowForWait, idleWait))
                if (openVpnTcp.isActive() && waitMs > OPENVPN_TCP_POLL_MS) {
                    waitMs = OPENVPN_TCP_POLL_MS
                }
                if (!poller.waitReady(waitMs) || !currentWorker(generation)) break
                if (poller.wakeReady()) {
                    wake.drain()
                    forceHousekeeping = true
                    // A tun swap has to happen before the next read. Leak-defense
                    // refreshes can wait one loop; app packets cannot.
                    if (skipTunDrain(reconfigureRequested.get())) continue
                }
                // Poll timeout or a missed POLLIN still leaves packets in the
                // nonblocking tun. Drain them here or the queue fills and drops.
                var processed = 0
                val nowWall = System.currentTimeMillis()
                val batchMono = SystemClock.elapsedRealtime()
                while (processed < TUN_DRAIN_MAX && currentWorker(generation)) {
                    val bytes = readTun(tun, packet) ?: break
                    processed++
                    val (uid, appId) = owner(bytes, batchMono)
                    call {
                        netOnPacket(uid.toUInt(), appId, bytes, nowWall)
                    }?.let { io ->
                        noteBrowserDns(uid, appId, bytes)
                        noteFlow(uid, appId, bytes, io)
                        route(tun, channel, io, dns, direct, generation)
                    }
                }
                if (processed > 0) {
                    lastActivityMs = SystemClock.elapsedRealtime()
                    noteSession(dns, generation)
                }
                processed = 0
                val udpNowWall = System.currentTimeMillis()
                while (processed < BATCH_MAX && currentWorker(generation)) {
                    val received = readUpstream(channel, inbound) ?: break
                    processed++
                    val (bytes, source) = received
                    outerReceivedPackets++
                    outerReceivedBytes += bytes.size
                    call {
                        netReceiveUpstream(bytes, source, udpNowWall)
                    }?.let { io ->
                        if (io.tag == "peer") forceHousekeeping = true
                        route(tun, channel, io, dns, direct, generation)
                    }
                }
                if (processed > 0) {
                    lastActivityMs = SystemClock.elapsedRealtime()
                    noteSession(dns, generation)
                }
                if (openVpnTcp.isActive()) {
                    val nowWall = System.currentTimeMillis()
                    var tcpPackets = 0
                    for (pkt in openVpnTcp.takePackets()) {
                        tcpPackets++
                        lastActivityMs = SystemClock.elapsedRealtime()
                        call {
                            netReceiveUpstream(pkt, openVpnTcp.endpoint(), nowWall)
                        }?.let { io ->
                            if (io.tag == "peer") forceHousekeeping = true
                            route(tun, channel, io, dns, direct, generation)
                        }
                    }
                    if (tcpPackets > 0) noteSession(dns, generation)
                }
            }
        } finally {
            dns.close()
            direct.close()
            udpPfd.closeQuiet()
        }
    }

    /**
     * `forward` and `straight` are allowed TCP or UDP for this generation.
     * Neither can leave as a raw packet, so both are copied by the local relay.
     * In-tunnel DNS stays on [DnsForward] and is not protected onto the physical
     * network.
     */
    private fun route(
        tun: FileDescriptor,
        channel: DatagramChannel,
        io: NetIo,
        dns: DnsForward,
        direct: DirectForward,
        generation: Long,
    ) {
        when (io.tag) {
            "inject", "tun" -> {
                val written = writeTun(tun, io.bytes)
                tunWrittenPackets++
                if (written != io.bytes.size) tunWriteFailures++
            }
            "upstream", "datagram", "peer" -> {
                if (!allowEgress(io.bytes, encapsulated = true, isIpPacket = false)) return
                if (openVpnTcpWants() && !openVpnTcp.isActive()) return
                if (openVpnTcp.isActive()) {
                    val sent = openVpnTcp.send(io.bytes)
                    if (sent > 0) {
                        outerSentPackets++
                        outerSentBytes += sent
                    } else {
                        sendFailures++
                    }
                    lastSendEndpoint = openVpnTcp.endpoint()
                    return
                }
                val sent = sendUpstream(channel, io.endpoint, io.bytes)
                if (sent.bytesSent > 0) {
                    outerSentPackets++
                    outerSentBytes += sent.bytesSent
                    consecutiveSendErrors = 0
                    val host = endpointHostOf(io.endpoint)
                    if (host.isNotEmpty()) lastContactedEndpointIp.set(host)
                } else if (sent.failure == null) {
                    sendWouldBlock++
                } else {
                    sendFailures++
                    lastSendFailure = sent.failure
                    consecutiveSendErrors++
                    if (consecutiveSendErrors >= SEND_ERROR_REBIND_THRESHOLD) {
                        udpRebindRequested.set(true)
                    }
                }
                lastSendEndpoint = io.endpoint
            }
            "forward", "straight" -> {
                if (openVpnBlocksCleartext()) return
                if (!allowEgress(io.bytes, encapsulated = false, isIpPacket = true)) return
                forward(tun, direct, generation, io.bytes)
            }
            "forward_dns" -> {
                if (!allowEgress(io.bytes, encapsulated = true, isIpPacket = false)) return
                dns.submit(io.dnsToken, io.endpoint, io.bytes)
            }
            "forward_dns_direct" -> {
                if (openVpnBlocksCleartext()) return
                if (!allowEgress(io.bytes, encapsulated = false, isIpPacket = false)) return
                direct.submitDns(io.dnsToken, io.endpoint, io.bytes)
            }
            else -> Unit
        }
    }

    /** Arti data dir + VpnService.protect so bootstrap does not hairpin into TUN. */
    private fun prepareTorUpstream() {
        // vpn-02
        TorDormancyWatch.attach(this)
        try {
            netTorSetProtector(
                object : TorSocketProtector {
                    override fun protectFd(fd: Int): Boolean = protect(fd)
                },
            )
            val dir = File(filesDir, "arti").absolutePath
            netTorPrepare(dir)
        } catch (error: Exception) {
            Log.w(TAG, "tor prepare skipped", error)
        }
    }

    /** OpenVPN data dir + VpnService.protect so bootstrap does not hairpin into TUN. */
    private fun prepareOpenVpnUpstream() {
        try {
            netOpenvpnSetProtector(
                object : OpenVpnSocketProtector {
                    override fun protectFd(fd: Int): Boolean = protect(fd)
                },
            )
            val dir = File(filesDir, "openvpn").absolutePath
            netOpenvpnPrepare(dir)
        } catch (error: Exception) {
            Log.w(TAG, "openvpn prepare skipped", error)
        }
    }

    private fun activeConfigText(): String? {
        val id = activeTunnelId.ifEmpty { NetworkControls.activeId() }
        if (id.isEmpty()) {
            if (cachedOpenVpnId.isNotEmpty()) {
                cachedOpenVpnId = ""
                cachedOpenVpnText = null
                cachedOpenVpnIsProfile = false
                cachedOpenVpnIsTcp = false
                cachedOpenVpnBlocksCleartext = false
            }
            return null
        }
        if (id != cachedOpenVpnId) {
            val text = TunnelStore.text(this, id)
            cachedOpenVpnId = id
            cachedOpenVpnText = text
            cachedOpenVpnIsProfile = text != null && OpenVpnCoordinator.isOpenVpnConfig(text)
            cachedOpenVpnIsTcp = text != null && OpenVpnCoordinator.isTcpProfile(text)
            cachedOpenVpnStatusAtMs = 0L
            cachedOpenVpnBlocksCleartext = false
        }
        return cachedOpenVpnText
    }

    private fun openVpnTcpWants(): Boolean {
        activeConfigText()
        return cachedOpenVpnIsTcp
    }

    private fun openTcpCarrier() {
        val text = activeConfigText() ?: return
        if (!cachedOpenVpnIsTcp) {
            openVpnTcp.close()
            return
        }
        openVpnTcp.open(this, text)
    }

    private fun openVpnActive(): Boolean {
        activeConfigText()
        return cachedOpenVpnIsProfile
    }

    private fun openVpnBlocksCleartext(): Boolean {
        val text = activeConfigText() ?: return false
        if (!cachedOpenVpnIsProfile) return false
        val now = SystemClock.elapsedRealtime()
        if (cachedOpenVpnStatusAtMs == 0L || now - cachedOpenVpnStatusAtMs >= 500L) {
            cachedOpenVpnStatusAtMs = now
            val status = File(filesDir, "openvpn/status.txt").takeIf { it.isFile }?.let {
                runCatching { it.readText() }.getOrNull()
            }
            cachedOpenVpnBlocksCleartext = OpenVpnCoordinator.blocksPlainForward(text, status)
        }
        return cachedOpenVpnBlocksCleartext
    }

    private fun noteOpenVpnPush() {
        val file = File(filesDir, "openvpn/push-reply.txt")
        if (!file.isFile) return
        val text = try {
            file.readText()
        } catch (_: Exception) {
            return
        }
        if (text.isEmpty() || text == lastOpenVpnPush) return
        val base = currentShape ?: tunShape()
        val next = OpenVpnCoordinator.applyPushReply(base, text)
        lastOpenVpnPush = text
        if (next == base && pushedShape == next) return
        pushedShape = next
        reconfigureRequested.set(true)
    }

    private fun refreshLeakDefense(recovery: UnderlayRecovery, now: Long): UnderlayRecovery.Change? {
        if (
            !leakDefenseDirty.getAndSet(false) &&
            !recovery.needsSample(now) &&
            now - leakDefenseCheckedAt < LEAK_DEFENSE_REFRESH_MS
        ) {
            return null
        }
        leakDefenseCheckedAt = now
        val status = LockdownWatch.checkLockdown(this, this)
        val hasPrivacyHop = activeTunnelId.isNotEmpty()
        leakDefense.setLockdownEngaged(hasPrivacyHop && (status.failClosedActive || status.isLockdown))
        val tunnelHasV6 = currentShape?.addresses?.any { it.v6 } == true
        leakDefense.setUpstreamV4Only(hasPrivacyHop && !tunnelHasV6)
        val observed = LockdownWatch.observeUnderlay(this, status.airplaneMode)
        val change = recovery.observe(observed, activeTunnelId, now)
        leakDefense.setNetworkState(
            if (recovery.settling()) LockdownWatch.NetworkChurnState.TUNNEL_TRANSITIONING else observed.state,
        )
        return change
    }

    /**
     * Fail-closed on churn / airplane / captive / IPv6 / lockdown cleartext.
     * LEAK_DETECTED is counted but still sent: that is local-direct when lockdown is off.
     */
    private fun allowEgress(packet: ByteArray, encapsulated: Boolean, isIpPacket: Boolean): Boolean {
        val verdict = leakDefense.processPacket(packet, encapsulated, isIpPacket)
        if (
            verdict == LockdownWatch.PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED ||
            verdict == LockdownWatch.PacketVerdict.LEAK_DETECTED
        ) {
            return true
        }
        Log.i(TAG, "leak defense drop $verdict")
        return false
    }

    private fun applyObserved() {
        try {
            netApplyObserved()
        } catch (error: CoreException.Network) {
            note(error.reason)
        } catch (error: CoreException) {
            note(error.message ?: "session")
        }
    }

    private fun forward(tun: FileDescriptor, direct: DirectForward, generation: Long, packet: ByteArray) {
        val step = try {
            netForwardOffer(generation.toULong(), packet, SystemClock.elapsedRealtime())
        } catch (error: CoreException.Network) {
            note(error.reason)
            return
        } catch (error: CoreException) {
            note(error.message ?: "forward")
            return
        }
        for (out in step.tun) writeTun(tun, out)
        direct.dispatch(step.sends)
    }

    private fun resetDirect(tun: FileDescriptor, generation: Long, flow: ULong) {
        val step = try {
            netForwardReset(generation.toULong(), flow, SystemClock.elapsedRealtime())
        } catch (error: CoreException) {
            note(error.message ?: "forward reset")
            return
        }
        for (out in step.tun) writeTun(tun, out)
    }

    private fun drainDirect(tun: FileDescriptor, direct: DirectForward, generation: Long): Boolean {
        var active = false
        while (true) {
            val flow = direct.pollReset() ?: break
            active = true
            resetDirect(tun, generation, flow)
        }
        if (direct.takeForwardFailure()) {
            // Confirm a protection failure with a fresh carrier before
            // withdrawing Direct from every app.
            udpRebindRequested.set(true)
            active = true
        }
        repeat(DIRECT_DRAIN_BATCH) {
            val chunk = direct.inbound.poll(SystemClock.elapsedRealtime()) ?: return active
            val flow = chunk.lane.flow
            val bytes = chunk.bytes
            val step = try {
                netForwardReply(generation.toULong(), flow, bytes, SystemClock.elapsedRealtime())
            } catch (error: CoreException) {
                note(error.message ?: "forward")
                direct.release(flow)
                resetDirect(tun, generation, flow)
                return@repeat
            }
            for (out in step.tun) writeTun(tun, out)
            val taken = step.accepted.toLong().coerceIn(0L, bytes.size.toLong()).toInt()
            direct.inbound.complete(chunk, taken, SystemClock.elapsedRealtime())
            if (taken > 0 || bytes.isEmpty() || step.tun.isNotEmpty()) active = true
        }
        return active
    }

    private fun drainDns(
        tun: FileDescriptor,
        channel: DatagramChannel,
        dns: DnsForward,
        direct: DirectForward,
        generation: Long,
    ): Boolean {
        var active = false
        dns.takeProbe()?.let { ok ->
            probeInFlight.set(false)
            if (ok) {
                consecutiveDnsFailures.set(0)
                noteFact("dns_ready", generation)
            } else if (consecutiveDnsFailures.incrementAndGet() >= DNS_FAIL_THRESHOLD) {
                noteFact("dns_failing", generation)
            }
        }
        if (dns.takeFailure() || direct.takeDnsFailure()) {
            active = true
            if (consecutiveDnsFailures.incrementAndGet() >= DNS_FAIL_THRESHOLD) {
                noteFact("dns_failing", generation)
            }
        }
        while (true) {
            val answer = dns.poll() ?: direct.pollDns() ?: return active
            active = true
            val (token, bytes) = answer
            call { netReceiveDns(bytes, System.currentTimeMillis(), token) }?.let {
                if (it.tag != "none") consecutiveDnsFailures.set(0)
                route(tun, channel, it, dns, direct, generation)
            }
            noteSession(dns, generation)
        }
    }

    private fun call(body: () -> NetIo): NetIo? {
        return try {
            body()
        } catch (error: CoreException.Network) {
            note(error.reason)
            null
        } catch (error: CoreException) {
            note(error.message ?: "session")
            null
        }
    }

    private fun notePrivateDns() {
        val now = SystemClock.elapsedRealtime()
        if (!privateDnsDirty.getAndSet(false) && now - notedDnsAt < PRIVATE_DNS_REFRESH_MS) return
        notedDnsAt = now
        NetworkControls.noteDns(this)
    }

    private fun note(reason: String) {
        if (reason == noted) return
        noted = reason
        Log.i(TAG, "session $reason")
    }

    private var lastPowerCpuNanos = 0L

    private fun isScreenInteractive(): Boolean {
        val pm = cachedPowerManager
            ?: getSystemService(PowerManager::class.java)?.also { cachedPowerManager = it }
        return runCatching { pm?.isInteractive ?: true }.getOrDefault(true)
    }

    private fun noteTraffic(generation: Long) {
        val now = SystemClock.elapsedRealtime()
        if (now - trafficLoggedAt < TRAFFIC_LOG_INTERVAL_MS) return
        val cpuNow = PowerLedger.safeThreadCpuNanos()
        val intervalPackets =
            (outerSentPackets + outerReceivedPackets + tunWrittenPackets).toLong()
        val intervalBytes = outerSentBytes + outerReceivedBytes
        val cpuDelta = if (lastPowerCpuNanos > 0L) (cpuNow - lastPowerCpuNanos).coerceAtLeast(0L) else 0L
        if (cpuDelta > 0L || intervalPackets > 0L) {
            PowerLedger.recordVpnBatch(
                cpuNanos = cpuDelta,
                activeMs = if (intervalPackets > 0L) {
                    (now - trafficLoggedAt).coerceIn(0L, TRAFFIC_LOG_INTERVAL_MS * 2)
                } else {
                    0L
                },
                packets = intervalPackets,
                bytes = intervalBytes,
            )
        }
        lastPowerCpuNanos = cpuNow
        if (intervalPackets > 0L || sendWouldBlock > 0 || sendFailures > 0 || tunWriteFailures > 0) {
            Log.i(
                TAG,
                "wireguard io generation=$generation " +
                    "outer_tx_packets=$outerSentPackets outer_tx_bytes=$outerSentBytes " +
                    "outer_rx_packets=$outerReceivedPackets outer_rx_bytes=$outerReceivedBytes " +
                    "tun_write_packets=$tunWrittenPackets tun_write_failures=$tunWriteFailures " +
                    "send_would_block=$sendWouldBlock send_failures=$sendFailures " +
                    "last_send_failure=$lastSendFailure last_send_endpoint=$lastSendEndpoint",
            )
        }
        trafficLoggedAt = now
        resetTrafficCounters()
    }

    private fun resetTrafficCounters() {
        outerSentPackets = 0
        outerSentBytes = 0
        outerReceivedPackets = 0
        outerReceivedBytes = 0
        sendWouldBlock = 0
        sendFailures = 0
        tunWrittenPackets = 0
        tunWriteFailures = 0
        lastSendFailure = ""
        lastSendEndpoint = ""
    }

    private fun clearFlowOwners() {
        flowOwnerCache.clear()
        tcpV4OwnerCache.clear()
        udpV4OwnerCache.clear()
    }

    private fun owner(packet: ByteArray, now: Long = SystemClock.elapsedRealtime()): Pair<Int, String> {
        if (packet.size >= 28 && (packet[0].toInt() ushr 4) == 4) {
            val ihl = (packet[0].toInt() and 0x0f) * 4
            if (ihl >= 20 && packet.size >= ihl + 4) {
                val protocol = packet[9].toInt() and 0xff
                if (protocol == OsConstants.IPPROTO_TCP || protocol == OsConstants.IPPROTO_UDP) {
                    val syn = protocol == OsConstants.IPPROTO_TCP &&
                        packet.size >= ihl + 14 &&
                        (packet[ihl + 13].toInt() and 0x02) != 0
                    val localPort = ((packet[ihl].toInt() and 0xff) shl 8) or (packet[ihl + 1].toInt() and 0xff)
                    val remotePort = ((packet[ihl + 2].toInt() and 0xff) shl 8) or (packet[ihl + 3].toInt() and 0xff)
                    val dstIp = ((packet[16].toInt() and 0xff) shl 24) or
                        ((packet[17].toInt() and 0xff) shl 16) or
                        ((packet[18].toInt() and 0xff) shl 8) or
                        (packet[19].toInt() and 0xff)
                    val key = (dstIp.toLong() shl 32) or (localPort.toLong() shl 16) or remotePort.toLong()
                    val v4Cache = if (protocol == OsConstants.IPPROTO_TCP) tcpV4OwnerCache else udpV4OwnerCache
                    if (!syn) {
                        val cached = v4Cache[key]
                        if (cached != null && now < cached.expiresAtMs) {
                            return cached.uid to cached.appId
                        }
                    }
                    val ends = packetEnds(packet) ?: return 0 to ""
                    val connectivity = cachedConnectivity
                        ?: getSystemService(ConnectivityManager::class.java)?.also { cachedConnectivity = it }
                        ?: return 0 to ""
                    val (uid, appId) = dnsOwner(connectionUid(connectivity, ends), ends)
                    if (uid < 0) return uid to appId
                    if (rememberOwner(ends, uid, appId)) {
                        if (v4Cache.size >= FLOW_OWNER_CACHE_CAP) v4Cache.clear()
                        v4Cache[key] = CachedFlowOwner(uid, appId, now + FLOW_OWNER_TTL_MS)
                    }
                    return uid to appId
                }
            }
        }
        val ends = packetEnds(packet) ?: return 0 to ""
        val key = FlowOwnerKey(ends.protocol, ends.local.port, ends.remote.port, ends.remote.address)
        val syn = isTcpSyn(packet, ends.protocol)
        if (!syn) {
            val cached = flowOwnerCache[key]
            if (cached != null && now < cached.expiresAtMs) {
                return cached.uid to cached.appId
            }
        }
        val connectivity = cachedConnectivity
            ?: getSystemService(ConnectivityManager::class.java)?.also { cachedConnectivity = it }
            ?: return 0 to ""
        val (uid, appId) = dnsOwner(connectionUid(connectivity, ends), ends)
        if (uid < 0) return uid to appId
        if (rememberOwner(ends, uid, appId)) {
            if (flowOwnerCache.size >= FLOW_OWNER_CACHE_CAP) flowOwnerCache.clear()
            flowOwnerCache[key] = CachedFlowOwner(uid, appId, now + FLOW_OWNER_TTL_MS)
        }
        return uid to appId
    }

    /**
     * Never cache an unattributed or shared-resolver owner for port 443.
     * Caching a transient miss for 15s would keep an allowed app's QUIC/HTTPS stream blocked.
     */
    private fun rememberOwner(ends: PacketEnds, uid: Int, appId: String): Boolean {
        if (ends.remote.port != 443) return true
        return appId.isNotEmpty() && !isSharedResolverUid(uid)
    }

    /**
     * Resolves the app package for a TUN packet UID.
     *
     * On Android 10+ (API 29+), `/proc/net/{tcp,udp}*` is blocked by SELinux
     * (`proc_net_tcp_udp`), so owner lookup relies on [connectionUid] (which handles
     * connected TCP/UDP, IPv6, and unconnected/dual-stack QUIC sockets via
     * `ConnectivityManager.getConnectionOwnerUid`). On API < 29, `/proc/net` remains
     * a fallback. A DNS query owned only by a shared resolver stays unattributed.
     */
    private fun dnsOwner(uid: Int, ends: PacketEnds): Pair<Int, String> {
        val dns = ends.protocol == OsConstants.IPPROTO_UDP && ends.remote.port == 53
        var resolved = uid
        if ((resolved < 0 || isSharedResolverUid(resolved)) && Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            val fromProc = when (ends.protocol) {
                OsConstants.IPPROTO_UDP -> DnsSockets.appUidForPort(ends.local.port)
                OsConstants.IPPROTO_TCP -> DnsSockets.appUidForTcpPort(ends.local.port)
                else -> null
            }
            if (fromProc != null) resolved = fromProc
        }
        if (resolved < 0) return resolved to ""
        if (dns && isSharedResolverUid(resolved)) return resolved to ""
        return resolved to packageNameForUid(resolved)
    }

    private fun packageNameForUid(uid: Int): String = uidPackageCache[uid] ?: run {
        if (uidPackageCache.size >= 256) uidPackageCache.clear()
        packageManager.getPackagesForUid(uid)?.firstOrNull().orEmpty().also {
            uidPackageCache[uid] = it
        }
    }

    private fun isUdpPort53(packet: ByteArray): Boolean {
        if (packet.isEmpty()) return false
        return when (packet[0].toInt() ushr 4) {
            4 -> {
                if (packet.size < 28) return false
                val ihl = (packet[0].toInt() and 0x0f) * 4
                ihl >= 20 &&
                    packet.size >= ihl + 4 &&
                    (packet[9].toInt() and 0xff) == OsConstants.IPPROTO_UDP &&
                    (((packet[ihl + 2].toInt() and 0xff) shl 8) or (packet[ihl + 3].toInt() and 0xff)) == 53
            }
            6 -> {
                packet.size >= 48 &&
                    (packet[6].toInt() and 0xff) == OsConstants.IPPROTO_UDP &&
                    (((packet[42].toInt() and 0xff) shl 8) or (packet[43].toInt() and 0xff)) == 53
            }
            else -> false
        }
    }

    private fun handleEndpointApplied(address: String) {
        val previous = lastContactedEndpointIp.get()
        if (address.isNotEmpty() && previous.isNotEmpty() && previous != address) {
            udpRebindRequested.set(true)
        }
        pokeLoop()
    }

    private fun endpointHostOf(endpoint: String): String {
        if (endpoint.isEmpty()) return ""
        return if (endpoint.startsWith("[")) {
            endpoint.substringAfter('[').substringBefore(']')
        } else {
            endpoint.substringBeforeLast(':')
        }
    }

    private fun isTcpSyn(packet: ByteArray, protocol: Int): Boolean {
        if (protocol != OsConstants.IPPROTO_TCP || packet.isEmpty()) return false
        val ipHeader = when (packet[0].toInt() ushr 4) {
            4 -> (packet[0].toInt() and 0x0f) * 4
            6 -> 40
            else -> return false
        }
        if (ipHeader < 20 || packet.size < ipHeader + 14) return false
        val flags = packet[ipHeader + 13].toInt() and 0xff
        return (flags and 0x02) != 0
    }

    private fun connectionUid(connectivity: ConnectivityManager, ends: PacketEnds): Int =
        resolveConnectionUid(
            ends.local,
            ends.remote,
            ends.protocol == OsConstants.IPPROTO_UDP,
        ) { local, remote ->
            lookupUid(connectivity, ends.protocol, local, remote)
        }

    private fun lookupUid(
        connectivity: ConnectivityManager,
        protocol: Int,
        local: InetSocketAddress,
        remote: InetSocketAddress,
    ): Int {
        return try {
            connectivity.getConnectionOwnerUid(protocol, local, remote)
        } catch (_: RuntimeException) {
            -1
        }
    }

    private fun noteBrowserDns(uid: Int, appId: String, packet: ByteArray) {
        if (appId.isEmpty() || !isUdpPort53(packet)) return
        val note = try {
            netLastDns()
        } catch (_: Exception) {
            return
        }
        if (note.name.isEmpty() || note.uid != uid.toUInt()) return
        val now = System.currentTimeMillis()
        UnknownBrowsers.noteTraffic(this, appId, note.name, now)
        val dnsHost = note.name
        val filesPath = createDeviceProtectedStorageContext().filesDir.absolutePath
        browsingExecutor.execute {
            runCatching {
                enqueueBuddyBrowsing(
                    filesPath,
                    appId,
                    dnsHost,
                    3, // BROWSING_ENTRY_KIND_DNS_QUERY
                    now,
                )
            }
        }
    }

    private fun noteFlow(uid: Int, appId: String, packet: ByteArray, io: NetIo) {
        if (!PacketTrace.isEnabled()) return
        val ends = packetEnds(packet) ?: return
        if (!PacketTrace.watch(ends.remote.port)) return
        val host = ends.remote.address?.hostAddress?.substringBefore('%').orEmpty()
        val localHost = ends.local.address?.hostAddress?.substringBefore('%').orEmpty()
        val shown = appId.ifEmpty { "none" }
        Log.i(
            TAG,
            "flow uid=$uid app=$shown tag=${io.tag} dest=$host:${ends.remote.port} local=$localHost:${ends.local.port}",
        )
    }

    companion object {
        private val workerLock = Any()
        private const val TAG = "LockinVpn"
        private val browsingExecutor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "lockin-vpn-browsing").apply { isDaemon = true }
        }
        @Volatile private var activeService: LockinVpnService? = null

        /** Reads OS policy through VpnService, which has access to Android's authoritative state. */
        fun observedAlwaysOn(): Boolean? {
            val service = activeService ?: return null
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.N) return null
            return try {
                service.isAlwaysOn
            } catch (error: Throwable) {
                Log.w(TAG, "VpnService.isAlwaysOn observation failed", error)
                null
            }
        }

        fun observedLockdown(): Boolean? {
            val service = activeService ?: return null
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
            return try {
                service.isLockdownEnabled
            } catch (error: Throwable) {
                Log.w(TAG, "VpnService.isLockdownEnabled observation failed", error)
                null
            }
        }
        private val liveGeneration = AtomicLong(0)
        private val liveStartId = AtomicInteger(0)
        private const val ACTION_STOP = "chrisalexanderpop.lockin.app.vpn.STOP"
        private const val EXTRA_NOTE = "note"
        private const val EXTRA_GENERATION = "generation"
        private const val EXTRA_FROM_FGS = "from_fgs"
        private const val CHANNEL = "vpn"
        private const val NOTIFICATION_SOURCE = "vpn"
        private const val ESTABLISH_TRIES = 3
        private const val ESTABLISH_WAIT_MS = 200L
        private const val PROBE_INTERVAL_MS = 45_000L
        private const val RECOVERY_PROBE_INTERVAL_MS = 10_000L
        private const val DNS_FAIL_THRESHOLD = 3
        private const val PROBE_INTERVAL_SCREEN_OFF_MS = 300_000L
        private const val TRAFFIC_LOG_INTERVAL_MS = 15_000L
        private const val LEAK_DEFENSE_REFRESH_MS = 30_000L
        private const val PRIVATE_DNS_REFRESH_MS = 30_000L
        private const val HOUSEKEEPING_INTERVAL_MS = 250L
        private const val HOUSEKEEPING_IDLE_MS = 1_000L
        private const val HOUSEKEEPING_DEEP_IDLE_MS = 5_000L
        private const val FORWARD_ADVANCE_INTERVAL_MS = 20L
        private const val FORWARD_IDLE_ADVANCE_MS = 250L
        private const val FORWARD_DEEP_IDLE_ADVANCE_MS = 1_000L
        private const val POLL_HANDSHAKE_INTERVAL_MS = 50L
        private const val POLL_LOCAL_ACTIVE_MS = 500L
        private const val POLL_LIVE_INTERVAL_MS = 250L
        private const val SCREEN_OFF_IDLE_POLL_MS = 15_000
        private const val POLL_BURST_MAX = 8
        private const val OPENVPN_TCP_POLL_MS = 20
        private const val HANDSHAKE_STALL_REFRESH_MS = 4_000L
        private const val SEND_ERROR_REBIND_THRESHOLD = 3
        private const val OPENVPN_PUSH_CHECK_MS = 500L
        private const val RULES_REFRESH_MS = 30_000L
        private const val RULES_REFRESH_SCREEN_OFF_MS = 300_000L
        private const val FLOW_OWNER_TTL_MS = 15_000L
        private const val FLOW_OWNER_CACHE_CAP = 512
        private const val BATCH_MAX = 128
        private const val DIRECT_DRAIN_BATCH = 32
        private const val PACKET_BYTES = 65_536
        private const val SOCKET_BUFFER_BYTES = 2 * 1024 * 1024
        private const val OWNER_V4 = "10.7.0.2"
        private const val FALLBACK_DNS = "10.7.0.1"
        private const val NOTE_REVOKED = "Another VPN took the slot, or Android turned this one off."
        private const val NOTE_NO_TUN = "Android did not open the VPN. Check that no other app holds Always-on VPN."

        internal fun refreshStatusNotification() {
            activeService?.refreshTitle()
        }

        internal fun isPeerLive(): Boolean = activeService?.peerLive == true

        internal fun onEndpointChanged(address: String) {
            activeService?.handleEndpointApplied(address)
        }

        internal fun reconfigureIfNeeded(context: Context, forceWake: Boolean = false) {
            val service = activeService ?: return
            if (!VpnStatus.running && !service.running.get()) return
            val next = service.tunShape()
            val nextBypass = NetworkControls.bypassPackages()
            val switched = service.activeTunnelId != NetworkControls.activeId()
            if (switched || service.currentShape != next || service.currentBypass != nextBypass) {
                service.reconfigureRequested.set(true)
                service.pokeLoop()
            } else if (forceWake) {
                service.pokeLoop()
            }
        }

        /** True when a VPN session is running or its startService intent is already in flight. */
        internal fun isActiveOrStarting(): Boolean =
            VpnStatus.running || liveGeneration.get() != 0L

        /** Opens the tun for [generation] only. Returns false if Android denied background FGS start. */
        internal fun establish(context: Context, generation: Long): Boolean {
            if (generation <= 0L) return false
            val current = liveGeneration.get()
            if (current > generation) return true
            if (current == generation && VpnStatus.running) return true
            liveGeneration.set(generation)
            val intent = Intent(context, LockinVpnService::class.java)
                .putExtra(EXTRA_GENERATION, generation)
                .putExtra(EXTRA_FROM_FGS, true)
            return try {
                ContextCompat.startForegroundService(context, intent)
                true
            } catch (error: IllegalStateException) {
                liveGeneration.compareAndSet(generation, current)
                VpnStatus.note = "Open Lock-In, then start the VPN while the app is on screen."
                Log.i(TAG, "start denied ${error.javaClass.simpleName}: ${error.message.orEmpty()}")
                false
            } catch (error: SecurityException) {
                liveGeneration.compareAndSet(generation, current)
                VpnStatus.note = "Open Lock-In, then start the VPN while the app is on screen."
                Log.i(TAG, "start denied ${error.javaClass.simpleName}: ${error.message.orEmpty()}")
                false
            }
        }

        /** Closes the tun when [generation] is still the live one. */
        internal fun teardown(context: Context, generation: Long, note: String) {
            if (generation <= 0L || liveGeneration.get() != generation) return
            val runningService = activeService
            if (runningService != null) {
                Handler(Looper.getMainLooper()).post {
                    runningService.shutdown(note, generation)
                }
                return
            }
            val intent = Intent(context, LockinVpnService::class.java)
                .setAction(ACTION_STOP)
                .putExtra(EXTRA_NOTE, note)
                .putExtra(EXTRA_GENERATION, generation)
            try {
                context.startService(intent)
            } catch (error: IllegalStateException) {
                Log.i(TAG, "stop ${error.javaClass.simpleName}")
            }
        }
    }

    private fun noteFact(kind: String, generation: Long) {
        if (generation == 0L || liveGeneration.get() != generation) return
        val revision = try {
            stampedHop()
        } catch (error: CoreException) {
            Log.i(TAG, "hop ${error.message}")
            0UL
        }
        try {
            submitFact(
                NetFact(
                    kind = kind,
                    generation = generation.toULong(),
                    hopRevision = revision,
                ),
                SystemClock.elapsedRealtime().toULong(),
                System.currentTimeMillis(),
            )
            refreshTitle()
            NetworkControls.publish(this)
        } catch (error: CoreException) {
            Log.i(TAG, "fact ${error.message}")
        }
    }

    /** Submits handshake, DNS, and encapsulate facts the session already recorded. */
    private fun noteSession(dns: DnsForward, generation: Long) {
        if (generation == 0L || liveGeneration.get() != generation) return
        val kinds = try {
            netTakeFacts(System.currentTimeMillis())
        } catch (error: CoreException) {
            Log.i(TAG, "session facts ${error.message}")
            return
        }
        for (kind in kinds) {
            if (kind == "handshake" || kind == "peer_lost" || kind == "peer_historical") {
                Log.i(TAG, "wireguard peer_fact kind=$kind generation=$generation")
            }
            noteFact(kind, generation)
            if (kind == "handshake") {
                peerLive = true
                handshakeWaitSinceMs = SystemClock.elapsedRealtime()
                triggerReachabilityProbe(dns, generation, force = true)
            } else if (kind == "peer_lost" || kind == "peer_historical") {
                peerLive = false
                handshakeWaitSinceMs = SystemClock.elapsedRealtime()
            }
            if (kind == "peer_lost") refreshEndpoint(dns, generation)
        }
    }

    private fun refreshEndpoint(dns: DnsForward, generation: Long) {
        val tunnel = activeTunnelId
        if (tunnel.isEmpty()) return
        fun current() = !dns.closed && currentWorker(generation) && !peerLive &&
            tunnel == activeTunnelId && tunnel == NetworkControls.activeId()
        noteEndpointRefreshAsync(
            context = this,
            protectSocket = { protect(it) },
            shouldApply = ::current,
        ) { address -> if (current()) handleEndpointApplied(address) }
    }

    private fun triggerReachabilityProbe(dns: DnsForward, generation: Long, force: Boolean) {
        if (!running.get() || liveGeneration.get() != generation) return
        val now = SystemClock.elapsedRealtime()
        if (!force) {
            val interval = if (consecutiveDnsFailures.get() > 0) {
                RECOVERY_PROBE_INTERVAL_MS
            } else {
                PROBE_INTERVAL_MS
            }
            if (now - lastProbeAtMs.get() < interval) return
        }
        if (!probeInFlight.compareAndSet(false, true)) return
        val spec = try {
            netDnsProbeSpec(System.currentTimeMillis())
        } catch (_: CoreException) {
            ""
        }
        if (spec.isEmpty()) {
            probeInFlight.set(false)
            return
        }
        lastProbeAtMs.set(now)
        dns.probe(spec)
    }

    private fun discardSessionFacts() {
        try {
            netTakeFacts(System.currentTimeMillis())
        } catch (_: CoreException) {
            // Session not open.
        }
    }

    private fun noteCapture(kind: String, generation: Long): CoordStep? {
        return try {
            val step = submitFact(
                NetFact(kind = kind, generation = generation.toULong()),
                SystemClock.elapsedRealtime().toULong(),
                System.currentTimeMillis(),
            )
            if (step.teardownGeneration != 0UL) {
                teardown(this, step.teardownGeneration.toLong(), "")
            }
            refreshTitle()
            step
        } catch (error: CoreException) {
            Log.i(TAG, "capture fact ${error.message}")
            null
        }
    }
}
