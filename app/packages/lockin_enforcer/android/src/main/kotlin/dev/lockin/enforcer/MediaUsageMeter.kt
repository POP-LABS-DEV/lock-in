package dev.lockin.enforcer

import android.content.Context
import android.os.PowerManager
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.SelectorHit
import dev.lockin.proto.policy.v1.UsageCounter
import dev.lockin.proto.sync.v1.RuntimeState
import org.json.JSONObject
import java.io.File
import java.util.TimeZone
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import uniffi.lockin_ffi.evaluate
import uniffi.lockin_ffi.evaluateSignalLockouts

private const val MEDIA_BUCKET_MS = 5 * 60_000L
private const val MEDIA_BUCKETS_PER_DAY = 288
private const val MEDIA_SAMPLE_MS = 15_000L
private const val MEDIA_MAX_STEP_MS = 30_000L
private const val MEDIA_FLUSH_MS = 60_000L
private const val MEDIA_LEDGER_FILE = "media_usage_ledger.json"

/**
 * Pure per-package media playback bucket accumulator.
 * Records background playback (packages actively in `STATE_PLAYING` while not actively
 * visible in the foreground) into 5-minute buckets so `QuotaGate.count_media` supports
 * day, hour, and rolling windows across screen-off playback and process restarts.
 */
internal class MediaPlaybackLedger {
    private val bucketsByPackage = ConcurrentHashMap<String, ConcurrentHashMap<Long, Long>>()
    @Volatile
    private var lastSampleUnixMs: Long = 0L
    @Volatile
    private var dirty = false

    fun recordSample(
        playingPackages: Set<String>,
        foregroundPackage: String?,
        nowUnixMs: Long,
    ): Boolean {
        val prev = lastSampleUnixMs
        lastSampleUnixMs = nowUnixMs
        if (prev <= 0L || nowUnixMs <= prev) return false
        val delta = (nowUnixMs - prev).coerceAtMost(MEDIA_MAX_STEP_MS)
        if (delta <= 0L || playingPackages.isEmpty()) return false
        val bucket = Math.floorDiv(nowUnixMs, MEDIA_BUCKET_MS)
        val pruneBefore = bucket - MEDIA_BUCKETS_PER_DAY - 12
        var recorded = false
        for (pkg in playingPackages) {
            if (pkg.isBlank() || pkg == foregroundPackage) continue
            val map = bucketsByPackage.computeIfAbsent(pkg) { ConcurrentHashMap() }
            map.merge(bucket, delta) { a, b -> a + b }
            map.keys.removeIf { it < pruneBefore }
            recorded = true
        }
        if (recorded) dirty = true
        return recorded
    }

    fun isDirty(): Boolean = dirty

    fun markSaved() {
        dirty = false
    }

    fun encodeJson(): String {
        val root = JSONObject()
        val pkgs = JSONObject()
        for ((pkg, map) in bucketsByPackage) {
            if (map.isEmpty()) continue
            val obj = JSONObject()
            for ((bucket, ms) in map) {
                if (ms > 0L) obj.put(bucket.toString(), ms)
            }
            if (obj.length() > 0) pkgs.put(pkg, obj)
        }
        root.put("packages", pkgs)
        return root.toString()
    }

    fun decodeJson(text: String, nowUnixMs: Long) {
        if (text.isBlank()) return
        val root = runCatching { JSONObject(text) }.getOrNull() ?: return
        val pkgs = root.optJSONObject("packages") ?: return
        val currentBucket = Math.floorDiv(nowUnixMs, MEDIA_BUCKET_MS)
        val pruneBefore = currentBucket - MEDIA_BUCKETS_PER_DAY - 12
        val keys = pkgs.keys()
        while (keys.hasNext()) {
            val pkg = keys.next()
            if (pkg.isBlank()) continue
            val obj = pkgs.optJSONObject(pkg) ?: continue
            val map = bucketsByPackage.computeIfAbsent(pkg) { ConcurrentHashMap() }
            val bucketKeys = obj.keys()
            while (bucketKeys.hasNext()) {
                val bKey = bucketKeys.next()
                val bucket = bKey.toLongOrNull() ?: continue
                if (bucket < pruneBefore) continue
                val ms = obj.optLong(bKey, 0L)
                if (ms > 0L) {
                    map.putIfAbsent(bucket, ms)
                }
            }
        }
        dirty = false
    }

    fun mergeInto(
        usage: List<UsageCounter>,
        nowUnixMs: Long,
        utcOffsetMinutes: Int,
        dayStartsMinute: Int,
    ): List<UsageCounter> {
        if (bucketsByPackage.isEmpty()) return usage
        val currentBucket = Math.floorDiv(nowUnixMs, MEDIA_BUCKET_MS)
        val dayKey = usageDayKey(nowUnixMs, utcOffsetMinutes, dayStartsMinute)
        val hourStartBucket = currentBucket - 11 // 12 x 5-min buckets = 60 min

        val byPkg = HashMap<String, UsageCounter>(usage.size)
        val others = ArrayList<UsageCounter>()
        for (counter in usage) {
            val sel = counter.selector
            if (sel.extensionId == APPS_EXT && sel.kind == "app" && sel.key.isNotBlank()) {
                byPkg[sel.key] = counter
            } else {
                others.add(counter)
            }
        }

        val allPackages = LinkedHashSet<String>(byPkg.keys)
        allPackages.addAll(bucketsByPackage.keys)
        val result = ArrayList<UsageCounter>(others.size + allPackages.size)
        result.addAll(others)

        for (pkg in allPackages) {
            val existing = byPkg[pkg]
            val bucketMap = bucketsByPackage[pkg]
            if (bucketMap == null || bucketMap.isEmpty()) {
                if (existing != null) result.add(existing)
                continue
            }
            var dayMs = 0L
            var hourMs = 0L
            val rolling = LongArray(MEDIA_BUCKETS_PER_DAY)
            val oldestBucket = currentBucket - MEDIA_BUCKETS_PER_DAY + 1
            for ((b, ms) in bucketMap) {
                val bTime = b * MEDIA_BUCKET_MS
                if (usageDayKey(bTime, utcOffsetMinutes, dayStartsMinute) == dayKey) {
                    dayMs += ms
                }
                if (b in hourStartBucket..currentBucket) {
                    hourMs += ms
                }
                val idx = (b - oldestBucket).toInt()
                if (idx in 0 until MEDIA_BUCKETS_PER_DAY) {
                    rolling[idx] = ms
                }
            }
            val builder = existing?.toBuilder() ?: UsageCounter.newBuilder().setSelector(
                SelectorRef.newBuilder()
                    .setExtensionId(APPS_EXT)
                    .setKind("app")
                    .setKey(pkg)
                    .build(),
            )
            builder
                .setMediaMsDay(dayMs)
                .setMediaMsHour(hourMs)
                .clearMediaMsBuckets()
            for (v in rolling) builder.addMediaMsBuckets(v)
            result.add(builder.build())
        }
        return result
    }

    private companion object {
        const val APPS_EXT = "lockin.builtin.apps"
    }
}

/** Background sampler and enforcer for active media playback sessions feeding [UsageWiring]. */
object MediaUsageMeter {
    private const val APPS_EXT = "lockin.builtin.apps"
    private val lock = Any()
    private val scheduler by lazy {
        Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "lockin-media-meter").apply { isDaemon = true }
        }
    }
    private var scheduled: ScheduledFuture<*>? = null
    internal val ledger = MediaPlaybackLedger()
    @Volatile
    private var appContext: Context? = null
    @Volatile
    private var currentForeground: String? = null
    @Volatile
    private var loadedFromDisk = false
    @Volatile
    private var lastSavedAtMs = 0L
    @Volatile
    private var wasPlaying = false

    fun noteForeground(packageName: String?) {
        currentForeground = packageName
    }

    internal fun effectiveForeground(foregroundPackage: String?, isInteractive: Boolean): String? =
        if (isInteractive) foregroundPackage else null

    fun start(context: Context) {
        setActive(context, true)
    }

    fun setActive(context: Context, active: Boolean) {
        val app = context.applicationContext
        appContext = app
        ensureLoaded(app)
        synchronized(lock) {
            if (active) {
                if (scheduled == null) {
                    scheduled = scheduler.scheduleWithFixedDelay(
                        ticker,
                        MEDIA_SAMPLE_MS,
                        MEDIA_SAMPLE_MS,
                        TimeUnit.MILLISECONDS,
                    )
                }
            } else {
                flushToDisk(app, force = true)
                scheduled?.cancel(false)
                scheduled = null
            }
        }
    }

    fun mergeInto(
        usage: List<UsageCounter>,
        nowUnixMs: Long,
        utcOffsetMinutes: Int,
        dayStartsMinute: Int,
    ): List<UsageCounter> {
        appContext?.let(::ensureLoaded)
        return ledger.mergeInto(usage, nowUnixMs, utcOffsetMinutes, dayStartsMinute)
    }

    private fun ensureLoaded(context: Context) {
        if (loadedFromDisk) return
        synchronized(lock) {
            if (loadedFromDisk) return
            loadedFromDisk = true
            runCatching {
                val file = File(deviceFiles(context), MEDIA_LEDGER_FILE)
                if (file.isFile) {
                    ledger.decodeJson(file.readText(), System.currentTimeMillis())
                }
            }
        }
    }

    private fun flushToDisk(context: Context, force: Boolean) {
        if (!ledger.isDirty()) return
        val now = System.currentTimeMillis()
        if (!force && now - lastSavedAtMs < MEDIA_FLUSH_MS) return
        runCatching {
            val dir = deviceFiles(context)
            dir.mkdirs()
            File(dir, MEDIA_LEDGER_FILE).writeText(ledger.encodeJson())
            ledger.markSaved()
            lastSavedAtMs = now
        }
    }

    private fun isScreenInteractive(context: Context): Boolean {
        val pm = context.getSystemService(PowerManager::class.java) ?: return true
        return pm.isInteractive
    }

    private val ticker = Runnable {
        val ctx = appContext ?: return@Runnable
        runCatching {
            ensureLoaded(ctx)
            val playing = MediaSessions.active(ctx)
                .filter { it.playing && it.packageName.isNotBlank() }
                .map { it.packageName }
                .toSet()
            val now = System.currentTimeMillis()
            val interactive = isScreenInteractive(ctx)
            val fg = effectiveForeground(currentForeground, interactive)
            val recorded = ledger.recordSample(playing, fg, now)
            val stopped = wasPlaying && playing.isEmpty()
            wasPlaying = playing.isNotEmpty()
            flushToDisk(ctx, force = stopped)
            if (playing.isNotEmpty() && (recorded || !interactive)) {
                enforcePlayingPackages(ctx, playing, fg, now)
            }
        }
    }

    private fun enforcePlayingPackages(
        context: Context,
        playing: Set<String>,
        effectiveFg: String?,
        now: Long,
    ) {
        val bundle = PolicyBundleFile.read(context)
        if (bundle.isEmpty()) return
        val offset = if (SensorWatch.dateTimeLocked()) {
            SensorWatch.offsetMinutes()
        } else {
            TimeZone.getDefault().getOffset(now) / 60_000
        }
        val fill = runCatching {
            UsageRuntime.host(context).snapshot(bundle, now, offset)
        }.getOrNull() ?: return
        val lockoutFile = File(deviceFiles(context), "foreground_lockouts.pb")
        val lockouts = runCatching { ForegroundLockoutStore(lockoutFile).active(now) }.getOrDefault(emptyList())
        val strikes = runCatching { StrikeRuntimeBridge.readStrikes(now) }.getOrDefault(emptyList())
        val baseContext = WindowHit.context(
            nowUnixMs = now,
            utcOffsetMinutes = offset,
            outages = SensorWatch.outages(emptyList()),
            grants = evalGrants(context, now),
            signals = SignalHub.current(),
            trustedUnixMs = SensorWatch.trustedUnixMs(),
            dayStartsMinute = fill.dayStartsMinute,
            usage = fill.usage,
            lockouts = lockouts,
        ).toBuilder()
            .addAllStrikes(strikes)
            .build()

        val triggeredBytes = runCatching {
            evaluateSignalLockouts(bundle, baseContext.toByteArray())
        }.getOrDefault(ByteArray(0))
        val evalContext = if (triggeredBytes.isNotEmpty()) {
            val triggered = runCatching { RuntimeState.parseFrom(triggeredBytes).lockoutsList }
                .getOrDefault(emptyList())
            if (triggered.isNotEmpty()) {
                baseContext.toBuilder().addAllLockouts(triggered).build()
            } else {
                baseContext
            }
        } else {
            baseContext
        }
        val evalBytes = evalContext.toByteArray()

        for (pkg in playing) {
            if (pkg == effectiveFg) continue
            val event = Event.newBuilder()
                .setAtUnixMs(now)
                .setHit(
                    SelectorHit.newBuilder()
                        .setAppId(pkg)
                        .setSource(HitSource.HIT_SOURCE_FOREGROUND)
                        .addSelectors(
                            SelectorRef.newBuilder()
                                .setExtensionId(APPS_EXT)
                                .setKind("app")
                                .setKey(pkg)
                                .build(),
                        )
                        .build(),
                )
                .build()
                .toByteArray()
            val verdictBytes = runCatching { evaluate(bundle, evalBytes, event) }.getOrNull() ?: continue
            val copy = BlockCopy.fromVerdict(verdictBytes) ?: continue
            MediaController.pausePackage(context, pkg, copy.abandonAudioFocus)
            if (AppSuspender.isDeviceOwner(context) && (copy.suspendPackage || copy.dismiss)) {
                val until = lockouts.firstOrNull { it.flowId == copy.flowId }?.untilUnixMs ?: 0L
                if (copy.suspendPackage || until > now) {
                    AppSuspender.suspendPackage(context, pkg, until)
                }
            }
            ForegroundEnforcer.reconsider()
        }
    }
}
