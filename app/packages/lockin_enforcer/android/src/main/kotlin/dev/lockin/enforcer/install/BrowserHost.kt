package dev.lockin.enforcer.install

import android.content.Context
import android.os.SystemClock
import android.util.Log
import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.enforcer.evalGrants
import dev.lockin.enforcer.PolicyBundleFile
import dev.lockin.enforcer.SensorWatch
import dev.lockin.enforcer.SignalHub
import dev.lockin.enforcer.StrikeRuntimeBridge
import dev.lockin.enforcer.applyNetworkRules
import dev.lockin.enforcer.deviceFiles
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.browser.v1.BrowserWelcome
import dev.lockin.proto.browser.v1.BrowserStatus
import dev.lockin.proto.browser.v1.ExtensionToHost
import dev.lockin.proto.browser.v1.HostToExtension
import dev.lockin.proto.browser.v1.PageCheckResult
import dev.lockin.proto.browser.v1.ScreenBlockRequest
import dev.lockin.proto.browser.v1.PolicyPush
import dev.lockin.proto.browser.v1.ViewportCaptureRequest
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.policy.v1.Explanation
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.SelectorHit
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.URI
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread

/**
 * Loopback page and socket for the browser extension. Binds `127.0.0.1` only.
 * A hello is accepted when its pairing token matches the page this process opened.
 */
object BrowserHost {
    private val started = AtomicBoolean(false)
    @Volatile
    private var appContext: Context? = null
    @Volatile
    var onPageBlockRedirected: ((appId: String, flowId: String) -> Unit)? = null
    @Volatile
    var onViewportReady: ((appId: String) -> Unit)? = null
    @Volatile
    var onNetworkControl: ((Context, dev.lockin.proto.browser.v1.NetworkControlRequest) -> dev.lockin.proto.browser.v1.NetworkControlResult)? = null
    private val proxyBlocked = ConcurrentHashMap<String, Boolean>()
    private val connections = ConcurrentHashMap<String, BufferedOutputStream>()
    private val viewportCapable = ConcurrentHashMap<String, Boolean>()
    private val pendingViewport = ConcurrentHashMap<String, CompletableFuture<ViewportCaptureOutcome>>()
    private val pendingScreenBlock = ConcurrentHashMap<String, CompletableFuture<Boolean>>()
    private val pendingPageBlock = ConcurrentHashMap<String, CompletableFuture<Boolean>>()
    private val recentPageBlock = ConcurrentHashMap<String, PageBlockAck>()
    private val lastPolicyNudgeAt = ConcurrentHashMap<String, Long>()
    private val viewportSeq = AtomicLong(0)
    private val screenBlockRandom = SecureRandom()
    private val socketSlots = Semaphore(MAX_BROWSER_SOCKETS)
    private val browsingExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "browser-buddy-browsing").apply { isDaemon = true }
    }

    data class ViewportFrame(val jpeg: ByteArray, val width: Int, val height: Int, val requestId: String)

    private data class PageBlockAck(val redirected: Boolean, val atElapsedMs: Long)

    sealed interface ViewportCaptureOutcome {
        data class Frame(val value: ViewportFrame) : ViewportCaptureOutcome
        data class BrowserUi(val reason: String) : ViewportCaptureOutcome
        data class Unavailable(val reason: String) : ViewportCaptureOutcome
    }

    fun canHandleFlow(context: Context, appId: String, flowId: String): Boolean {
        if (appId.isEmpty() || flowId.isEmpty() || !connections.containsKey(appId)) return false
        val registration = BrowserRegistrationFile.read(context).browsersList
            .firstOrNull { it.appId == appId } ?: return false
        if (registration.status != BrowserStatus.BROWSER_STATUS_CONNECTED ||
            !fresh(registration, System.currentTimeMillis())
        ) return false
        val bundle = try {
            PolicyBundle.parseFrom(PolicyBundleFile.read(context))
        } catch (_: InvalidProtocolBufferException) {
            return false
        }
        if (browserExtensionRuleEnabled(bundle) &&
            (!registration.privateBrowsingSupported || !registration.privateBrowsingGranted)
        ) return false
        val flow = bundle.flowsList.firstOrNull { it.id == flowId } ?: return false
        return browserExtensionCanHandle(flow, appId)
    }

    /** Catalog browser that loads the extension: use viewport frames, not native screenshots. */
    fun catalogBrowserNeedsExtensionFrame(context: Context, appId: String): Boolean {
        if (appId.isEmpty()) return false
        val entry = BrowserCatalogIndex(installCatalog(context)).entry(appId) ?: return false
        return supportsExtensions(entry)
    }

    /** True when [appId] is listed in the browser catalog (whether or not an extension is connected). */
    fun isKnownBrowser(context: Context, appId: String): Boolean {
        if (appId.isEmpty()) return false
        return BrowserCatalogIndex(installCatalog(context)).entry(appId) != null
    }

    /**
     * Live connection + fresh CONNECTED registration + extension reported viewport_capture.
     * Do not reuse [canHandleFlow]: that rejects every screenWatch flow.
     */
    fun canCaptureViewport(context: Context, appId: String): Boolean {
        if (appId.isEmpty()) return false
        if (!connections.containsKey(appId)) {
            Log.i(TAG, "viewport unavailable app=$appId reason=not_connected")
            return false
        }
        if (viewportCapable[appId] != true) {
            Log.i(TAG, "viewport unavailable app=$appId reason=capability_not_reported")
            return false
        }
        val registration = BrowserRegistrationFile.read(context).browsersList
            .firstOrNull { it.appId == appId }
        if (registration == null) {
            Log.i(TAG, "viewport unavailable app=$appId reason=registration_missing")
            return false
        }
        if (registration.status != BrowserStatus.BROWSER_STATUS_CONNECTED) {
            Log.i(
                TAG,
                "viewport unavailable app=$appId reason=registration_status " +
                    "status=${registration.status}",
            )
            return false
        }
        if (!fresh(registration, System.currentTimeMillis())) {
            Log.i(
                TAG,
                "viewport unavailable app=$appId reason=stale_heartbeat " +
                    "heartbeat_ms=${registration.lastHeartbeatUnixMs}",
            )
            return false
        }
        return true
    }

    /** Blocks the caller (screen worker) until the extension replies or the timeout elapses. */
    fun requestViewport(
        appId: String,
        maxEdgePx: Int = VIEWPORT_MAX_EDGE_PX,
        jpegQuality: Int = VIEWPORT_JPEG_QUALITY,
        timeoutMs: Long = VIEWPORT_TIMEOUT_MS,
    ): ViewportCaptureOutcome {
        val output = connections[appId]
        if (output == null) {
            Log.w(TAG, "viewport skipped app=$appId reason=not_connected")
            return ViewportCaptureOutcome.Unavailable("not_connected")
        }
        if (viewportCapable[appId] != true) {
            Log.w(TAG, "viewport skipped app=$appId reason=capability_not_reported")
            return ViewportCaptureOutcome.Unavailable("capability_not_reported")
        }
        val requestId = "viewport-${viewportSeq.incrementAndGet()}"
        val pendingKey = "$appId:$requestId"
        val future = CompletableFuture<ViewportCaptureOutcome>()
        pendingViewport[pendingKey] = future
        val started = System.nanoTime()
        return try {
            val payload = HostToExtension.newBuilder()
                .setRequestId(requestId)
                .setViewportCapture(
                    ViewportCaptureRequest.newBuilder()
                        .setMaxEdgePx(maxEdgePx)
                        .setJpegQuality(jpegQuality)
                        .build(),
                )
                .build()
                .toByteArray()
            Log.i(
                TAG,
                "viewport request app=$appId request_id=$requestId max_edge=$maxEdgePx " +
                    "jpeg_quality=$jpegQuality timeout_ms=$timeoutMs",
            )
            send(output, payload)
            val outcome = future.get(timeoutMs, TimeUnit.MILLISECONDS)
            Log.i(
                TAG,
                "viewport complete app=$appId request_id=$requestId " +
                    "outcome=${when (outcome) {
                        is ViewportCaptureOutcome.Frame -> "frame"
                        is ViewportCaptureOutcome.BrowserUi -> "browser_ui"
                        is ViewportCaptureOutcome.Unavailable -> "unavailable"
                    }} " +
                    "elapsed_ms=${elapsedMs(started)}",
            )
            outcome
        } catch (_: TimeoutException) {
            Log.w(TAG, "viewport timeout app=$appId request_id=$requestId timeout_ms=$timeoutMs")
            ViewportCaptureOutcome.Unavailable("timeout")
        } catch (error: Exception) {
            Log.w(
                TAG,
                "viewport failure app=$appId request_id=$requestId " +
                    "error=${error.javaClass.simpleName} elapsed_ms=${elapsedMs(started)}",
            )
            ViewportCaptureOutcome.Unavailable(error.javaClass.simpleName)
        } finally {
            pendingViewport.remove(pendingKey)
        }
    }

    fun start(context: Context) {
        appContext = context.applicationContext
        StrikeRuntimeBridge.init(context)
        if (!started.compareAndSet(false, true)) return
        val app = context.applicationContext
        thread(name = "browser-host", isDaemon = true) {
            val server = ServerSocket()
            try {
                server.reuseAddress = true
                server.bind(InetSocketAddress(InetAddress.getByName("127.0.0.1"), BROWSER_HOST_PORT))
                while (true) {
                    val socket = server.accept()
                    Log.i(TAG, "accepted browser socket")
                    if (!socketSlots.tryAcquire()) {
                        Log.w(TAG, "browser socket refused: too many connections")
                        runCatching { socket.close() }
                        continue
                    }
                    thread(name = "browser-host-conn", isDaemon = true) {
                        try {
                            handle(app, socket)
                        } catch (_: IOException) {
                            // The extension reconnects.
                        } finally {
                            runCatching { socket.close() }
                            socketSlots.release()
                        }
                    }
                }
            } catch (error: IOException) {
                Log.i(TAG, "host ${error.message}")
                started.set(false)
            }
        }
    }

    private fun handle(context: Context, socket: Socket) {
        val remote = socket.inetAddress
        if (remote == null || !remote.isLoopbackAddress) {
            socket.close()
            return
        }
        val input = BufferedInputStream(socket.getInputStream())
        val output = BufferedOutputStream(socket.getOutputStream())
        socket.soTimeout = HEADER_READ_TIMEOUT_MS
        val request = try {
            readHeaders(input)
        } catch (_: SocketTimeoutException) {
            Log.w(TAG, "browser socket did not send request headers")
            return
        } ?: run {
            Log.i(TAG, "browser closed before sending request headers")
            return
        }
        val originScheme = request.origin.substringBefore("://").ifEmpty { "none" }
        Log.i(TAG, "request path=${request.path} websocket=${request.key.isNotEmpty()} origin=$originScheme")
        if (request.path.startsWith("/pair")) {
            output.write(pairPage().toByteArray(Charsets.UTF_8))
            output.flush()
            return
        }
        if (request.path.startsWith("/setup")) {
            output.write(setupPage().toByteArray(Charsets.UTF_8))
            output.flush()
            return
        }
        if (!request.path.startsWith("/ext") || request.key.isEmpty()) return
        if (!browserWebSocketAllowed(request.host, request.origin)) {
            Log.w(TAG, "websocket upgrade refused host=${request.host} origin=${request.origin}")
            return
        }
        // Keep header reads bounded, but persistent WebSockets stay open across browser idle/suspend.
        socket.soTimeout = 0
        val accept = websocketAccept(request.key)
        val handshake = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: $accept\r\n\r\n"
        output.write(handshake.toByteArray(Charsets.US_ASCII))
        output.flush()
        Log.i(TAG, "websocket upgraded")
        var appId = ""
        var beat: Thread? = null
        try {
            while (true) {
                val frame = readClientFrame(input) ?: return
                if (frame.isEmpty()) continue
                val message = try {
                    ExtensionToHost.parseFrom(frame)
                } catch (error: InvalidProtocolBufferException) {
                    Log.w(TAG, "invalid extension frame bytes=${frame.size}", error)
                    continue
                }
                when (message.kindCase) {
                    ExtensionToHost.KindCase.HELLO -> {
                        val hello = message.hello
                        val now = System.currentTimeMillis()
                        val token = hello.pairingToken.toStringUtf8()
                        Log.i(
                            TAG,
                            "hello appId=${hello.appId} version=${hello.extensionVersion} tokenBytes=${hello.pairingToken.size()}",
                        )
                        val resolved = InstallRegistry.acceptHello(
                            context,
                            hello.appId,
                            token,
                            hello.extensionVersion,
                            now,
                        )
                        if (resolved.isEmpty()) {
                            Log.w(TAG, "hello rejected appId=${hello.appId}")
                            if (token.isEmpty()) {
                                InstallRegistry.offerPairingIfForeground(context, hello.appId, now)
                            }
                            return
                        }
                        appId = resolved
                        Log.i(TAG, "hello accepted appId=$appId")
                        connections[appId] = output
                        beat?.interrupt()
                        beat = heartbeat(context, appId, output)
                        send(output, welcome())
                        send(output, policy(context))
                    }
                    ExtensionToHost.KindCase.HEARTBEAT -> {
                        if (appId.isEmpty()) return
                        if (proxyBlocked[appId] == true && browserVpnBlockOn(context)) {
                            InstallRegistry.noteProxyBlock(context, appId, true)
                        } else {
                            InstallRegistry.noteHeartbeat(context, appId, System.currentTimeMillis())
                        }
                    }
                    ExtensionToHost.KindCase.PROXY_REPORT -> {
                        if (appId.isEmpty()) return
                        val report = message.proxyReport
                        val active = report.controlledByOther || report.proxyExtensionIdsCount > 0
                        proxyBlocked[appId] = active
                        if (active && browserVpnBlockOn(context)) {
                            InstallRegistry.noteProxyBlock(context, appId, true)
                        } else {
                            InstallRegistry.noteHeartbeat(context, appId, System.currentTimeMillis())
                        }
                    }
                    ExtensionToHost.KindCase.NETWORK_CONTROL -> {
                        if (appId.isEmpty()) return
                        val result = onNetworkControl?.invoke(context, message.networkControl)
                            ?: dev.lockin.proto.browser.v1.NetworkControlResult.newBuilder()
                                .setOk(false)
                                .setReason("Lock-In is not ready.")
                                .build()
                        send(
                            output,
                            HostToExtension.newBuilder()
                                .setRequestId(message.requestId)
                                .setNetworkControlResult(result)
                                .build()
                                .toByteArray(),
                        )
                    }
                    ExtensionToHost.KindCase.POLICY_PULL -> {
                        if (appId.isEmpty()) return
                        send(output, policy(context))
                    }
                    ExtensionToHost.KindCase.CAPABILITY_REPORT -> {
                        if (appId.isEmpty()) return
                        viewportCapable[appId] = message.capabilityReport.viewportCapture
                        Log.i(
                            TAG,
                            "capability app=$appId viewport_capture=${message.capabilityReport.viewportCapture}",
                        )
                        InstallRegistry.noteCapabilityReport(context, appId, message.capabilityReport)
                        if (message.capabilityReport.viewportCapture) {
                            onViewportReady?.invoke(appId)
                        }
                    }
                    ExtensionToHost.KindCase.PAGE_CHECK -> {
                        if (appId.isEmpty()) return
                        val rawUrl = message.pageCheck.url
                        val pageSelectors = message.pageCheck.pageSelectorsList
                        send(output, pageCheck(context, appId, message.requestId, rawUrl, pageSelectors))
                        if (rawUrl.isNotBlank()) {
                            val app = context.applicationContext
                            val now = System.currentTimeMillis()
                            browsingExecutor.execute {
                                runCatching {
                                    uniffi.lockin_ffi.enqueueBuddyBrowsing(
                                        deviceFiles(app).absolutePath,
                                        appId,
                                        rawUrl,
                                        1, // BROWSING_ENTRY_KIND_PAGE_VISIT
                                        now,
                                    )
                                }
                            }
                        }
                    }
                    ExtensionToHost.KindCase.APP_SIGNAL -> {
                        if (appId.isEmpty()) continue
                        val sig = message.appSignal
                        dev.lockin.enforcer.CallSignalWatch.observeWebSignal(
                            context = context,
                            extensionId = sig.extensionId,
                            signalPrefix = sig.signalPrefix,
                            active = sig.active,
                            target = sig.target,
                            elapsedMs = sig.elapsedMs,
                            atUnixMs = sig.atUnixMs,
                        )
                    }
                    ExtensionToHost.KindCase.FRONTEND_DETECTED -> {
                        if (appId.isEmpty()) return
                        val det = message.frontendDetected
                        val dir = deviceFiles(context).absolutePath
                        val now = System.currentTimeMillis()
                        val latched = runCatching {
                            uniffi.lockin_ffi.recordFrontendDetection(
                                dir,
                                det.host,
                                det.serviceId,
                                det.frontend,
                                now,
                            )
                        }.getOrDefault(false)
                        if (latched) {
                            val bundleBytes = PolicyBundleFile.read(context)
                            if (bundleBytes.isNotEmpty()) {
                                applyNetworkRules(context, bundleBytes)
                            }
                            publishPolicy(context)
                        }
                        send(output, pageCheck(context, appId, message.requestId, det.url))
                    }
                    ExtensionToHost.KindCase.VIEWPORT_CAPTURE_RESULT -> {
                        if (appId.isEmpty()) continue
                        val result = message.viewportCaptureResult
                        Log.i(
                            TAG,
                            "viewport reply app=$appId request_id=${message.requestId} " +
                                "ok=${result.ok} mime=${result.mime} width=${result.width} " +
                                "height=${result.height} jpeg_bytes=${result.jpegBytes.size()} " +
                                "error=${diagnosticText(result.error)}",
                        )
                        val pending = pendingViewport.remove("$appId:${message.requestId}")
                        if (pending == null) {
                            Log.w(TAG, "viewport reply unmatched app=$appId request_id=${message.requestId}")
                            continue
                        }
                        if (result.ok && !result.jpegBytes.isEmpty) {
                            pending.complete(
                                ViewportCaptureOutcome.Frame(
                                    ViewportFrame(
                                        result.jpegBytes.toByteArray(),
                                        result.width,
                                        result.height,
                                        message.requestId,
                                    ),
                                ),
                            )
                        } else if (result.error.startsWith(BROWSER_UI_SURFACE_PREFIX)) {
                            val reason = result.error.removePrefix(BROWSER_UI_SURFACE_PREFIX)
                            Log.i(TAG, "viewport browser_ui app=$appId request_id=${message.requestId} reason=${diagnosticText(reason)}")
                            pending.complete(ViewportCaptureOutcome.BrowserUi(reason))
                        } else {
                            pending.complete(ViewportCaptureOutcome.Unavailable(diagnosticText(result.error)))
                        }
                    }
                    ExtensionToHost.KindCase.SCREEN_BLOCK_RESULT -> {
                        if (appId.isEmpty()) {
                            Log.w(TAG, "screen block response refused: unpaired socket")
                            continue
                        }
                        val pending = pendingScreenBlock.remove("$appId:${message.requestId}")
                        if (pending == null) {
                            Log.w(TAG, "screen block response unmatched_or_late app=$appId request_id=${message.requestId}")
                            continue
                        }
                        val result = message.screenBlockResult
                        Log.i(TAG, "screen block response app=$appId request_id=${message.requestId} redirected=${result.redirected} reason=${diagnosticText(result.reason)}")
                        pending.complete(result.redirected)
                    }
                    ExtensionToHost.KindCase.PAGE_BLOCK_RESULT -> {
                        if (appId.isEmpty()) continue
                        val result = message.pageBlockResult
                        Log.i(
                            TAG,
                            "page block response app=$appId flow=${result.flowId} " +
                                "redirected=${result.redirected} reason=${diagnosticText(result.reason)}",
                        )
                        recordPageBlockResult(appId, result.flowId, result.redirected)
                    }
                    else -> Unit
                }
            }
        } finally {
            beat?.interrupt()
            Log.i(TAG, "socket closed appId=${appId.ifEmpty { "unpaired" }}")
            if (appId.isNotEmpty()) {
                connections.remove(appId, output)
                viewportCapable.remove(appId)
                val prefix = "$appId:"
                for ((key, future) in pendingViewport) {
                    if (key.startsWith(prefix) && pendingViewport.remove(key, future)) {
                        future.complete(ViewportCaptureOutcome.Unavailable("connection_closed"))
                    }
                }
                for ((key, future) in pendingPageBlock) {
                    if (key.startsWith(prefix) && pendingPageBlock.remove(key, future)) {
                        future.complete(false)
                    }
                }
                for (key in recentPageBlock.keys) {
                    if (key.startsWith(prefix)) recentPageBlock.remove(key)
                }
                lastPolicyNudgeAt.remove(appId)
            }
        }
    }

    fun redirectScreenBlock(
        appId: String,
        viewportRequestId: String,
        flowId: String,
        headline: String,
        detail: String,
        timeoutMs: Long = SCREEN_BLOCK_TIMEOUT_MS,
    ): Boolean {
        val output = connections[appId] ?: return false
        val startedAt = SystemClock.elapsedRealtime()
        val requestId = newScreenBlockRequestId()
        val pendingKey = "$appId:$requestId"
        val pending = CompletableFuture<Boolean>()
        pendingScreenBlock[pendingKey] = pending
        return try {
            val request = HostToExtension.newBuilder()
                .setRequestId(requestId)
                .setScreenBlock(
                    ScreenBlockRequest.newBuilder()
                        .setViewportRequestId(viewportRequestId)
                        .setFlowId(flowId)
                        .setHeadline(headline)
                        .setDetail(detail)
                        .build(),
                )
                .build()
            Log.i(TAG, "screen block request app=$appId request_id=$requestId viewport_request_id=$viewportRequestId timeout_ms=$timeoutMs")
            send(output, request.toByteArray())
            val redirected = pending.get(timeoutMs, TimeUnit.MILLISECONDS)
            Log.i(
                TAG,
                "screen block complete request_id=$requestId redirected=$redirected elapsed_ms=${SystemClock.elapsedRealtime() - startedAt}",
            )
            redirected
        } catch (_: TimeoutException) {
            Log.w(
                TAG,
                "screen block timeout request_id=$requestId timeout_ms=$timeoutMs elapsed_ms=${SystemClock.elapsedRealtime() - startedAt}",
            )
            false
        } catch (error: Exception) {
            Log.w(
                TAG,
                "screen block failed request_id=$requestId error=${error.javaClass.simpleName} elapsed_ms=${SystemClock.elapsedRealtime() - startedAt}",
            )
            false
        } finally {
            pendingScreenBlock.remove(pendingKey)
        }
    }

    private fun newScreenBlockRequestId(): String {
        val bytes = ByteArray(16)
        screenBlockRandom.nextBytes(bytes)
        return bytes.joinToString("") { byte -> "%02x".format(byte) }
    }

    /**
     * Wait for the connected extension to confirm a URL/keyword redirect. The native cover is
     * the fallback when this result is negative, missing, or late.
     */
    fun awaitPageBlockRedirect(
        appId: String,
        flowId: String,
        timeoutMs: Long = SCREEN_BLOCK_TIMEOUT_MS,
        clockMs: () -> Long = { SystemClock.elapsedRealtime() },
    ): Boolean {
        if (appId.isEmpty() || flowId.isEmpty()) return false
        val output = connections[appId] ?: return false
        val key = pageBlockKey(appId, flowId)
        val now = clockMs()
        recentPageBlock[key]?.let { ack ->
            if (now - ack.atElapsedMs <= PAGE_BLOCK_ACK_MAX_AGE_MS) {
                if (ack.redirected) recentPageBlock.remove(key, ack)
                runCatching {
                    Log.i(
                        TAG,
                        "page block complete app=$appId flow=$flowId " +
                            "result=${if (ack.redirected) "recent_extension_ack" else "recent_extension_failure"}",
                    )
                }
                return ack.redirected
            }
            recentPageBlock.remove(key, ack)
        }
        var created = false
        val future = pendingPageBlock.computeIfAbsent(key) {
            created = true
            CompletableFuture()
        }
        // The extension may have completed between the first cache check and waiter install.
        recentPageBlock[key]?.let { ack ->
            if (clockMs() - ack.atElapsedMs <= PAGE_BLOCK_ACK_MAX_AGE_MS) {
                if (ack.redirected) recentPageBlock.remove(key, ack)
                future.complete(ack.redirected)
            }
        }
        if (created && !future.isDone) {
            nudgeExtensionPolicy(appId, output, now)
        }
        val startedAt = clockMs()
        return try {
            val redirected = future.get(timeoutMs, TimeUnit.MILLISECONDS)
            runCatching {
                Log.i(
                    TAG,
                    "page block complete app=$appId flow=$flowId redirected=$redirected " +
                        "elapsed_ms=${clockMs() - startedAt}",
                )
            }
            redirected
        } catch (_: TimeoutException) {
            runCatching {
                Log.w(
                    TAG,
                    "page block timeout app=$appId flow=$flowId timeout_ms=$timeoutMs " +
                        "elapsed_ms=${clockMs() - startedAt}",
                )
            }
            false
        } catch (error: Exception) {
            runCatching {
                Log.w(
                    TAG,
                    "page block wait failed app=$appId flow=$flowId " +
                        "error=${error.javaClass.simpleName}",
                )
            }
            false
        } finally {
            pendingPageBlock.remove(key, future)
        }
    }

    internal fun recordPageBlockResult(
        appId: String,
        flowId: String,
        redirected: Boolean,
        atElapsedMs: Long = SystemClock.elapsedRealtime(),
    ) {
        val key = pageBlockKey(appId, flowId)
        recentPageBlock[key] = PageBlockAck(redirected, atElapsedMs)
        pendingPageBlock.remove(key)?.complete(redirected)
        if (redirected) {
            onPageBlockRedirected?.invoke(appId, flowId)
        }
    }

    private fun nudgeExtensionPolicy(appId: String, output: BufferedOutputStream, nowMs: Long) {
        val ctx = appContext ?: return
        val prev = lastPolicyNudgeAt[appId] ?: 0L
        if (prev != 0L && nowMs - prev < POLICY_NUDGE_COOLDOWN_MS) return
        lastPolicyNudgeAt[appId] = nowMs
        sendPolicy(ctx, output)
    }

    internal fun attachTestConnection(appId: String, output: BufferedOutputStream) {
        connections[appId] = output
    }

    internal fun resetPageBlockStateForTest(appId: String) {
        connections.remove(appId)
        lastPolicyNudgeAt.remove(appId)
        val prefix = "$appId:"
        for (key in pendingPageBlock.keys) {
            if (key.startsWith(prefix)) pendingPageBlock.remove(key)?.complete(false)
        }
        for (key in recentPageBlock.keys) {
            if (key.startsWith(prefix)) recentPageBlock.remove(key)
        }
        onPageBlockRedirected = null
    }

    private fun pageBlockKey(appId: String, flowId: String): String = "$appId:$flowId"

    /**
     * What the browser shows before the extension is connected. The steps are the
     * same list the block screen and Settings show, so one place owns the copy.
     */
    private fun pairPage(): String = buildString {
        append("HTTP/1.1 200 OK\r\n")
        append("Content-Type: text/html; charset=utf-8\r\n")
        append("Connection: close\r\n\r\n")
        append("<!doctype html><meta charset=utf-8><title>Lock-In</title>")
        append("<p><b>Lock-In browser pairing</b></p>")
        append("<p>If the Lock-In extension is installed, it connects automatically in a moment and you can go back or close this tab.</p>")
        append("<p>Not installed yet? Use <b>Export .xpi to Downloads</b> in Settings \u2192 Browsers and Links, then pick the file in Firefox (Add-ons \u2192 Install from file).</p>")
        for (step in firefoxGuideSteps) append("<p>$step</p>")
    }

    /** Blank loopback tab so a restored website can be left without a timed bypass. */
    private fun setupPage(): String = buildString {
        append("HTTP/1.1 200 OK\r\n")
        append("Content-Type: text/html; charset=utf-8\r\n")
        append("Connection: close\r\n\r\n")
        append("<!doctype html><meta charset=utf-8><title>Lock-In setup</title>")
        append("<p>This tab is local. Install or configure the Lock-In extension from here.</p>")
        for (step in firefoxGuideSteps) append("<p>$step</p>")
        append("<p>Also enable <b>Run in private windows</b> for the Lock-In add-on.</p>")
    }

    /**
     * The extension's own interval dies when Firefox suspends the background
     * script. An open socket is the liveness signal, so the host refreshes the
     * registration until that socket closes.
     */
    private fun heartbeat(context: Context, appId: String, output: BufferedOutputStream): Thread =
        thread(name = "browser-heartbeat", isDaemon = true) {
            try {
                while (!Thread.currentThread().isInterrupted) {
                    Thread.sleep(HEARTBEAT_SECONDS * 1000L)
                    if (connections[appId] !== output) return@thread
                    InstallRegistry.noteHeartbeat(context, appId, System.currentTimeMillis())
                }
            } catch (_: InterruptedException) {
                // Socket closed.
            }
        }

    private fun welcome(): ByteArray =
        HostToExtension.newBuilder()
            .setRequestId("hello")
            .setWelcome(
                BrowserWelcome.newBuilder()
                    .setDeviceId("lock-in")
                    .setHeartbeatSeconds(HEARTBEAT_SECONDS),
            )
            .build()
            .toByteArray()

    private fun policy(context: Context): ByteArray {
        val rawBytes = PolicyBundleFile.read(context)
        val bundle = try {
            if (rawBytes.isEmpty()) PolicyBundle.getDefaultInstance() else PolicyBundle.parseFrom(rawBytes)
        } catch (_: InvalidProtocolBufferException) {
            PolicyBundle.getDefaultInstance()
        }
        val pushBuilder = browserPolicyPush(bundle).toBuilder()
        val bundleBytes = bundle.toByteArray()
        val groups = runCatching {
            val encodedGroups = uniffi.lockin_ffi.serviceHostGroups(
                deviceFiles(context).absolutePath,
                bundleBytes,
            )
            PolicyPush.parseFrom(encodedGroups).serviceHostsList
        }.getOrDefault(emptyList())
        if (groups.isNotEmpty()) {
            pushBuilder.addAllServiceHosts(groups)
        }
        runCatching {
            val encodedProjection = uniffi.lockin_ffi.browserPolicyProjection(
                bundleBytes,
                System.currentTimeMillis(),
            )
            val projection = PolicyPush.parseFrom(encodedProjection)
            if (projection.webAppPacksCount > 0) {
                pushBuilder.addAllWebAppPacks(projection.webAppPacksList)
            }
            if (projection.pageActionsCount > 0) {
                pushBuilder.addAllPageActions(projection.pageActionsList)
            }
        }
        return HostToExtension.newBuilder()
            .setRequestId("policy")
            .setPolicyPush(pushBuilder.build())
            .build()
            .toByteArray()
    }

    private fun browserVpnBlockOn(context: Context): Boolean {
        val encoded = PolicyBundleFile.read(context)
        if (encoded.isEmpty()) return false
        val protections = dev.lockin.enforcer.activeNetworkProtections(encoded)
        return dev.lockin.proto.commitment.v1.NetworkProtections.parseFrom(protections)
            .blockBrowserVpnExtensions
    }

    private fun send(output: BufferedOutputStream, payload: ByteArray) {
        synchronized(output) {
            output.write(encodeServerFrame(payload))
            output.flush()
        }
    }

    private fun elapsedMs(startedNanos: Long): Long =
        TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - startedNanos)

    /** Keep extension diagnostics single-line and bounded; never log captured page data. */
    private fun diagnosticText(value: String): String =
        value.take(120).replace(Regex("\\s+"), "_").ifEmpty { "none" }

    fun requestCapabilityReport(context: Context, appId: String) {
        val output = connections[appId] ?: return
        sendPolicy(context.applicationContext, output)
    }

    fun publishPolicy(context: Context) {
        val app = context.applicationContext
        for (output in connections.values) sendPolicy(app, output)
    }

    private fun sendPolicy(context: Context, output: BufferedOutputStream) {
        thread(name = "browser-policy-push", isDaemon = true) {
            try {
                send(output, policy(context))
            } catch (_: IOException) {
                // The extension will reconnect and pull the current policy.
            }
        }
    }

    private const val TAG = "LockinBrowser"
    private const val VIEWPORT_MAX_EDGE_PX = 1280
    private const val VIEWPORT_JPEG_QUALITY = 70
    private const val VIEWPORT_TIMEOUT_MS = 2000L
    private const val BROWSER_UI_SURFACE_PREFIX = "surface:browser_ui:"
    // Firefox may acknowledge a same-tab navigation after its current page unloads.
    // Keep the extension-first path alive long enough to avoid showing native cover
    // over a redirect that is already completing; fall back promptly if it stalls.
    private const val SCREEN_BLOCK_TIMEOUT_MS = 3000L
    private const val PAGE_BLOCK_ACK_MAX_AGE_MS = 3000L
    private const val POLICY_NUDGE_COOLDOWN_MS = 1500L
    private const val MAX_BROWSER_SOCKETS = 16
    private const val HEADER_READ_TIMEOUT_MS = 5_000
    private const val FRAME_READ_TIMEOUT_MS = 45_000
}

internal fun browserExtensionCanHandle(
    flow: dev.lockin.proto.policy.v1.Flow,
    appId: String,
): Boolean {
    val browserFlow = normalizeLegacyBrowserTargets(flow)
    if (browserFlow.screenWatch || appId.isEmpty()) return false
    return browserFlow.selectsList.any { selector ->
        selector.extensionId == WEB_EXTENSION_ID ||
            selector.extensionId == "lockin.builtin.keyword" ||
            selector.extensionId.startsWith(LIST_EXTENSION_PREFIX)
    }
}

internal fun browserPolicyPush(bundle: PolicyBundle): PolicyPush {
    val browserFlows = bundle.flowsList.map(::normalizeLegacyBrowserTargets)
    val socialIds = bundle.extensionsList
        .filter {
            it.enabled && it.hasManifest() &&
                it.manifest.extensionClass == dev.lockin.proto.extension.v1.ExtensionClass.EXTENSION_CLASS_SOCIAL_APP
        }
        .map { it.manifest.id }
        .toSet()
    val isWebSelector: (SelectorRef) -> Boolean = {
        it.extensionId == WEB_EXTENSION_ID ||
            it.extensionId.startsWith(LIST_EXTENSION_PREFIX) ||
            it.extensionId in socialIds
    }
    val isKeywordSelector: (SelectorRef) -> Boolean = {
        it.extensionId == "lockin.builtin.keyword"
    }
    val flows = browserFlows.filter { flow ->
        flow.selectsList.any(isWebSelector) ||
            flow.exceptionsList.any(isWebSelector) ||
            (flow.enabled && flow.selectsList.any(isKeywordSelector))
    }
    return PolicyPush.newBuilder()
        .setRevision(bundle.revision)
        .addAllFlows(flows)
        .setForceSafeSearch(bundle.web.forceSafeSearch)
        .setYoutubeRestrictedMode(bundle.web.youtubeRestrictedMode)
        .setRequirePrivateBrowsing(browserExtensionRuleEnabled(bundle))
        .build()
}

private fun pageCheck(
    context: Context,
    appId: String,
    requestId: String,
    rawUrl: String,
    pageSelectors: List<SelectorRef> = emptyList(),
): ByteArray {
    val verdict = evaluatePage(context, appId, rawUrl, pageSelectors)
    return HostToExtension.newBuilder()
        .setRequestId(requestId)
        .setPageCheckResult(PageCheckResult.newBuilder().setVerdict(verdict))
        .build()
        .toByteArray()
}

private fun evaluatePage(
    context: Context,
    appId: String,
    rawUrl: String,
    pageSelectors: List<SelectorRef> = emptyList(),
): Verdict = try {
    val uri = URI(rawUrl)
    val host = uri.host?.trimEnd('.')?.lowercase(Locale.ROOT).orEmpty()
    if (host.isEmpty()) {
        Verdict.newBuilder().setDecision(Decision.DECISION_ALLOW).build()
    } else {
        val now = System.currentTimeMillis()
        val path = uri.rawPath?.ifEmpty { "/" } ?: "/"
        val storedBundle = PolicyBundleFile.read(context)
        val bundle = cachedBrowserCompatibleBundle(storedBundle)
        val hostSelector = SelectorRef.newBuilder()
            .setExtensionId("lockin.builtin.web")
            .setKind("host")
            .setKey(host)
            .putParams("path", path)
            .build()
        val appSelector = SelectorRef.newBuilder()
            .setExtensionId("lockin.builtin.apps")
            .setKind("app")
            .setKey(appId)
            .build()
        val allSelectors = mutableListOf(appSelector, hostSelector)
        runCatching {
            val encodedPackSelectors = uniffi.lockin_ffi.browserUrlPackSelectors(bundle, rawUrl)
            for (bytes in encodedPackSelectors) {
                allSelectors.add(SelectorRef.parseFrom(bytes))
            }
        }
        for (extra in pageSelectors) {
            if (extra.extensionId.isBlank() || extra.kind.isBlank() || extra.key.isBlank()) continue
            if (extra.key != "__unknown__") {
                allSelectors.removeAll {
                    it.extensionId == extra.extensionId &&
                        it.kind == extra.kind &&
                        it.key == "__unknown__"
                }
            }
            val exists = allSelectors.any {
                it.extensionId == extra.extensionId &&
                    it.kind == extra.kind &&
                    it.key.equals(extra.key, ignoreCase = true)
            }
            if (!exists) allSelectors.add(extra)
        }
        val event = Event.newBuilder()
            .setAtUnixMs(now)
            .setEventId("browser-${System.nanoTime()}")
            .setHit(
                SelectorHit.newBuilder()
                    .setAppId(appId)
                    .setSource(HitSource.HIT_SOURCE_BROWSER)
                    .addAllSelectors(allSelectors),
            )
            .build()
        val offset = TimeZone.getDefault().getOffset(now).toLong().div(60_000).toInt()
        val trusted = SensorWatch.trustedUnixMs()
        val grantNow = if (SensorWatch.dateTimeLocked() && trusted != 0L) trusted else now
        val evalContext = dev.lockin.enforcer.WindowHit.context(
            nowUnixMs = grantNow,
            utcOffsetMinutes = offset,
            outages = SensorWatch.outages(emptyList()),
            grants = evalGrants(context, grantNow),
            signals = SignalHub.current(),
            trustedUnixMs = trusted,
        )
        val cpuStart = PowerLedger.safeThreadCpuNanos()
        val wallStart = System.nanoTime()
        val verdict = Verdict.parseFrom(
            uniffi.lockin_ffi.browserPageCheck(
                deviceFiles(context).absolutePath,
                bundle,
                evalContext.toByteArray(),
                event.toByteArray(),
            ),
        )
        val cpuDelta = (PowerLedger.safeThreadCpuNanos() - cpuStart).coerceAtLeast(0L)
        val wallMs = ((System.nanoTime() - wallStart) / 1_000_000L).coerceAtLeast(0L)
        PowerLedger.record(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            PowerIds.FEATURE_BROWSER_HOST,
            cpuDelta,
            wallMs,
            1L,
        )
        PowerLedger.record(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            PowerIds.EXT_BROWSER_FIREFOX,
            cpuDelta,
            wallMs,
            1L,
        )
        if (verdict.flowId.isNotBlank()) {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE,
                verdict.flowId,
                cpuDelta,
                wallMs,
                1L,
            )
        }
        verdict
    }
} catch (_: Exception) {
    Log.i("LockinBrowser", "page check failed")
    Verdict.newBuilder()
        .setDecision(Decision.DECISION_BLOCK)
        .setExplanation(
            Explanation.newBuilder()
                .setHeadline("Lock-In couldn’t check this page.")
                .setDetail("Reconnect Lock-In and try again."),
        )
        .build()
}

/**
 * Older rule-target picker builds saved web target kinds under the app selector owner. Normalize
 * those selector identities at the browser boundary so installed rules keep enforcing without
 * requiring the user to edit and save each existing rule.
 */
private fun normalizeLegacyBrowserTargets(
    flow: dev.lockin.proto.policy.v1.Flow,
): dev.lockin.proto.policy.v1.Flow {
    fun normalize(selector: SelectorRef): SelectorRef {
        if (selector.extensionId != APPS_EXTENSION_ID) return selector
        val extensionId = when (selector.kind) {
            "host" -> WEB_EXTENSION_ID
            "list" -> "$LIST_EXTENSION_PREFIX${selector.key}"
            "category" -> DETECT_EXTENSION_ID
            else -> return selector
        }
        return selector.toBuilder().setExtensionId(extensionId).build()
    }

    val selects = flow.selectsList.map(::normalize)
    val exceptions = flow.exceptionsList.map(::normalize)
    if (selects == flow.selectsList && exceptions == flow.exceptionsList) return flow
    return flow.toBuilder()
        .clearSelects()
        .addAllSelects(selects)
        .clearExceptions()
        .addAllExceptions(exceptions)
        .build()
}

private val cachedCompatibleLock = Any()
private var cachedCompatibleSourceHash: Int = 0
private var cachedCompatibleSourceLen: Int = -1
private var cachedCompatibleOutput: ByteArray = ByteArray(0)

private fun cachedBrowserCompatibleBundle(storedBundle: ByteArray): ByteArray {
    if (storedBundle.isEmpty()) return PolicyBundle.getDefaultInstance().toByteArray()
    val hash = storedBundle.contentHashCode()
    val len = storedBundle.size
    synchronized(cachedCompatibleLock) {
        if (cachedCompatibleSourceLen == len && cachedCompatibleSourceHash == hash && cachedCompatibleOutput.isNotEmpty()) {
            return cachedCompatibleOutput
        }
    }
    val converted = browserCompatibleBundle(PolicyBundle.parseFrom(storedBundle)).toByteArray()
    synchronized(cachedCompatibleLock) {
        cachedCompatibleSourceLen = len
        cachedCompatibleSourceHash = hash
        cachedCompatibleOutput = converted
    }
    return converted
}

private fun browserCompatibleBundle(bundle: PolicyBundle): PolicyBundle {
    val flows = bundle.flowsList.map(::normalizeLegacyBrowserTargets)
    if (flows == bundle.flowsList) return bundle
    return bundle.toBuilder().clearFlows().addAllFlows(flows).build()
}

private const val APPS_EXTENSION_ID = "lockin.builtin.apps"
private const val WEB_EXTENSION_ID = "lockin.builtin.web"
private const val DETECT_EXTENSION_ID = "lockin.builtin.detect"
private const val LIST_EXTENSION_PREFIX = "lock-in.extension.list."

internal fun websocketAccept(key: String): String {
    val digest = MessageDigest.getInstance("SHA-1")
        .digest((key.trim() + WEBSOCKET_GUID).toByteArray(Charsets.US_ASCII))
    return Base64.getEncoder().encodeToString(digest)
}

internal fun encodeServerFrame(payload: ByteArray): ByteArray {
    val size = payload.size
    val header = when {
        size < 126 -> byteArrayOf(0x82.toByte(), size.toByte())
        size < 65_536 -> byteArrayOf(
            0x82.toByte(),
            126.toByte(),
            (size shr 8).toByte(),
            (size and 0xff).toByte(),
        )
        else -> {
            val bytes = ByteArray(10)
            bytes[0] = 0x82.toByte()
            bytes[1] = 127.toByte()
            var remaining = size.toLong()
            for (index in 9 downTo 2) {
                bytes[index] = (remaining and 0xff).toByte()
                remaining = remaining ushr 8
            }
            bytes
        }
    }
    return header + payload
}

internal fun encodeClientFrame(payload: ByteArray, mask: ByteArray = byteArrayOf(1, 2, 3, 4)): ByteArray {
    val masked = ByteArray(payload.size) { index ->
        (payload[index].toInt() xor mask[index % 4].toInt()).toByte()
    }
    val size = payload.size
    val header = when {
        size < 126 -> byteArrayOf(0x82.toByte(), (0x80 or size).toByte())
        else -> byteArrayOf(
            0x82.toByte(),
            (0x80 or 126).toByte(),
            (size shr 8).toByte(),
            (size and 0xff).toByte(),
        )
    }
    return header + mask + masked
}

internal fun readClientFrame(input: InputStream): ByteArray? {
    val first = input.read()
    if (first < 0) return null
    val second = input.read()
    if (second < 0) return null
    val opcode = first and 0x0f
    if (opcode == 0x8) return null
    val marker = second and 0x7f
    var length = marker.toLong()
    when (marker) {
        126 -> {
            val hi = input.read()
            val lo = input.read()
            if (hi < 0 || lo < 0) return null
            length = ((hi shl 8) or lo).toLong()
        }
        127 -> {
            val bytes = ByteArray(8)
            if (readFully(input, bytes) != bytes.size) return null
            // RFC 6455 reserves the high bit and encodes the remaining length big-endian.
            if ((bytes[0].toInt() and 0x80) != 0) return null
            length = bytes.fold(0L) { value, byte ->
                (value shl 8) or (byte.toLong() and 0xffL)
            }
            if (length < 65_536L) return null
            Log.i("LockinBrowser", "websocket client frame extended_length bytes=$length")
        }
    }
    if (length > MAX_CLIENT_FRAME_BYTES) {
        Log.w("LockinBrowser", "websocket client frame rejected reason=too_large bytes=$length")
        return null
    }
    val masked = second and 0x80 != 0
    val mask = if (masked) {
        val bytes = ByteArray(4)
        if (readFully(input, bytes) != bytes.size) return null
        bytes
    } else {
        null
    }
    val payload = ByteArray(length.toInt())
    var read = 0
    while (read < payload.size) {
        val count = input.read(payload, read, payload.size - read)
        if (count < 0) return null
        read += count
    }
    if (mask != null) {
        for (index in payload.indices) {
            payload[index] = (payload[index].toInt() xor mask[index % 4].toInt()).toByte()
        }
    }
    if (opcode == 0x9) return ByteArray(0)
    return payload
}

private const val MAX_CLIENT_FRAME_BYTES = 4 * 1024 * 1024

private fun readFully(input: InputStream, bytes: ByteArray): Int {
    var read = 0
    while (read < bytes.size) {
        val count = input.read(bytes, read, bytes.size - read)
        if (count < 0) return read
        read += count
    }
    return read
}

private data class HttpRequest(
    val path: String,
    val key: String,
    val host: String,
    val origin: String,
)

internal fun browserWebSocketAllowed(host: String, origin: String): Boolean {
    val normalizedHost = host.trim().lowercase()
    if (normalizedHost != "127.0.0.1:$BROWSER_HOST_PORT" &&
        normalizedHost != "localhost:$BROWSER_HOST_PORT"
    ) {
        return false
    }
    if (origin.isEmpty()) return true
    val normalizedOrigin = origin.trim()
    if (normalizedOrigin.equals("null", ignoreCase = true)) return false
    val lower = normalizedOrigin.lowercase()
    if (lower.startsWith("http://") ||
        lower.startsWith("https://") ||
        lower.startsWith("file://")
    ) {
        return false
    }
    return lower.startsWith("moz-extension://")
}

private fun headerValue(lines: List<String>, name: String): String =
    lines.firstOrNull { it.startsWith("$name:", ignoreCase = true) }
        ?.substringAfter(':')
        ?.trim()
        .orEmpty()

private fun readHeaders(input: InputStream): HttpRequest? {
    val text = StringBuilder()
    while (text.length < 8192 && !text.endsWith("\r\n\r\n")) {
        val next = input.read()
        if (next < 0) return null
        text.append(next.toChar())
    }
    val lines = text.split("\r\n")
    val request = lines.firstOrNull().orEmpty()
    val path = request.split(' ').getOrNull(1)?.substringBefore('?').orEmpty()
    val key = headerValue(lines, "Sec-WebSocket-Key")
    return HttpRequest(
        path = path,
        key = key,
        host = headerValue(lines, "Host"),
        origin = headerValue(lines, "Origin"),
    )
}

private const val WEBSOCKET_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
