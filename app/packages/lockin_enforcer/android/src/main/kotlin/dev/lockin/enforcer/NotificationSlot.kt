package dev.lockin.enforcer

/** The caller serializes updates and publication. Only successful posts are reusable. */
internal class NotificationSlot<T : Any> {
    private data class Item(val entry: LockinNotificationHub.Entry, val sequence: Long)
    private val entries = linkedMapOf<String, Item>()
    private val order = compareBy<Item> { it.entry.priority }.thenBy { it.sequence }
    private var sequence = 0L
    private var current: Frame? = null
    private var last: Frame? = null
    private var lastTelemetry: HudKey? = null
    private var lastSnapshot: NotificationTelemetry? = null
    private var expiresAt = 0L
    private var posted: T? = null

    data class Frame(
        val selected: LockinNotificationHub.Entry,
        val ongoing: Boolean,
        val alert: NotificationHudBinder.Card?,
        val limit: NotificationHudBinder.Card?,
    )

    fun put(entry: LockinNotificationHub.Entry): Boolean {
        if (entries[entry.source]?.entry == entry) return false
        // Only real transitions win a priority tie. Repeated status polls must not
        // displace a newer warning or change the order of the visible cards.
        entries[entry.source] = Item(entry, ++sequence)
        current = null
        return true
    }

    fun remove(source: String): Boolean {
        if (entries.remove(source) == null) return false
        current = null
        return true
    }

    fun clear() {
        entries.clear()
        current = null
        last = null
        lastTelemetry = null
        lastSnapshot = null
        posted = null
    }

    fun frame(): Frame? {
        current?.let { return it }
        val selected = entries.values.maxWithOrNull(order)?.entry ?: return null
        val notices = entries.values.map { it.entry }
        val ongoing = notices.any { it.ongoing || (it.foreground && it.source != selected.source) }
        val alarm = selected.source.startsWith("alarm:")
        val alert = if (alarm) null else entries.values
            .filter { it.entry.source != "vpn" && !it.entry.source.startsWith("alarm:") && it.entry.priority >= 20 }
            .maxWithOrNull(order)?.entry
        val limit = if (alarm) null else notices.firstOrNull {
            it.source.startsWith("limit:") || it.source == "model-download"
        }
        return Frame(selected, ongoing, alert?.toCard(), limit?.toCard()).also { current = it }
    }

    fun publish(frame: Frame, telemetry: NotificationTelemetry, now: Long, send: () -> T): T {
        val previous = posted
        if (previous != null && last === frame && lastSnapshot == telemetry && now < expiresAt) return previous
        val key = hudKey(telemetry, now)
        val result = if (previous != null && last == frame && lastTelemetry == key) previous else send()
        last = frame
        lastTelemetry = key
        lastSnapshot = telemetry
        expiresAt = minOf(
            telemetry.passEndsAtUnixMs.takeIf { it > now } ?: Long.MAX_VALUE,
            telemetry.loweringEligibleAtUnixMs.takeIf { it > now } ?: Long.MAX_VALUE,
            if (telemetry.lastEventAtUnixMs > 0) now + 30_000L else Long.MAX_VALUE,
        )
        posted = result
        return result
    }

    private fun LockinNotificationHub.Entry.toCard() =
        NotificationHudBinder.Card(source, title, detail, progress, indeterminate)
}

/** Compare displayed values, not the collection time or sub-minute counter noise. */
private data class HudKey(
    val status: NotificationTelemetry,
    val screen: String,
    val delta: String,
    val traffic: String,
    val bedtime: String,
    val age: String,
)

private fun hudKey(t: NotificationTelemetry, now: Long) = HudKey(
    status = t.copy(
        screenMsToday = 0,
        screenMsAvg7d = 0,
        allowedBytes = 0,
        droppedBytes = 0,
        bedtimeInMs = 0,
        lastEventAtUnixMs = 0,
        passEndsAtUnixMs = t.passEndsAtUnixMs.takeIf { it > now } ?: 0,
        loweringEligibleAtUnixMs = t.loweringEligibleAtUnixMs.takeIf { it > now } ?: 0,
    ),
    screen = NotificationFormat.durationShort(t.screenMsToday),
    delta = NotificationFormat.screenDelta(t.screenMsToday, t.screenMsAvg7d),
    traffic = NotificationFormat.netTraffic(t.allowedBytes, t.droppedBytes),
    bedtime = if (t.bedtimeMinute < 0) "" else {
        NotificationFormat.bedtimeLine(t.bedtimeMinute, t.bedtimeInMs, t.profileLabel)
    },
    age = if (t.lastEventAtUnixMs > 0) NotificationFormat.relativeAge(now - t.lastEventAtUnixMs) else "",
)
