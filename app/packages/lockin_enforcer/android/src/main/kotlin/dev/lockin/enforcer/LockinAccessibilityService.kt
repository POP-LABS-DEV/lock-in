package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityEvent
import java.util.concurrent.atomic.AtomicLong

/**
 * The callback records the foreground window and returns. Evaluation and the overlay run off that thread.
 */
class LockinAccessibilityService : AccessibilityService() {
    private lateinit var enforcer: ForegroundEnforcer
    private val gate = WindowEventGate(
        AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED,
        AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED,
        AccessibilityEvent.TYPE_WINDOWS_CHANGED,
    )
    private val offerSequence = AtomicLong(0)
    private var droppedEventCount = 0L
    private var acceptedContentCount = 0L
    private var acceptedScrollCount = 0L
    private var lastScrollOfferUptimeMs = 0L
    private var lastScrollPackage = ""

    override fun onServiceConnected() {
        super.onServiceConnected()
        val info = serviceInfo
        info.flags = info.flags or
            AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS or
            AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        info.eventTypes = info.eventTypes or
            AccessibilityEvent.TYPE_WINDOWS_CHANGED or
            AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED or
            AccessibilityEvent.TYPE_VIEW_SCROLLED
        serviceInfo = info
        if (::enforcer.isInitialized) enforcer.stop()
        OsAppCategories.syncAsync(this)
        enforcer = ForegroundEnforcer(
            this,
            onDecided = ::logDecision,
            onOverlay = { traceId ->
                Log.i(
                    TAG,
                    "LOCKIN_ENFORCEMENT operation=overlay trace_id=$traceId outcome=placed",
                )
            },
        )
        enforcer.start()
        dev.lockin.enforcer.namida.NamidaWatch.refresh(this)
        DownloadProtectionWatch.refresh(this)
        Log.i(TAG, "LOCKIN_ACCESSIBILITY operation=service_start outcome=started")
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent) {
        if (!::enforcer.isInitialized) return
        val packageName = event.packageName?.toString().orEmpty()
        val windowsChanged = event.eventType == AccessibilityEvent.TYPE_WINDOWS_CHANGED
        if (packageName.isEmpty() && !windowsChanged) {
            logDropped(event.eventType, "missing_package")
            return
        }
        if (event.eventType == AccessibilityEvent.TYPE_VIEW_SCROLLED) {
            if (packageName == this.packageName) return
            val nowUptime = SystemClock.uptimeMillis()
            if (packageName == lastScrollPackage && nowUptime - lastScrollOfferUptimeMs < SCROLL_DEBOUNCE_MS) {
                logDropped(event.eventType, "scroll_throttled")
                return
            }
            lastScrollPackage = packageName
            lastScrollOfferUptimeMs = nowUptime
            offer(event, packageName, scrolled = true)
            return
        }
        if (!gate.accept(event.eventType, SystemClock.uptimeMillis())) {
            logDropped(event.eventType, "gate_rejected")
            return
        }
        val windowEvent = windowsChanged ||
            event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED
        offer(event, packageName, windowEvent = windowEvent)
    }

    private fun offer(
        event: AccessibilityEvent,
        packageName: String,
        scrolled: Boolean = false,
        windowEvent: Boolean = false,
    ) {
        val traceId = "access-${offerSequence.incrementAndGet()}"
        if (windowEvent || (!scrolled && event.eventType != AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)) {
            Log.d(
                TAG,
                "LOCKIN_ACCESSIBILITY operation=event_offer trace_id=$traceId event_type=${event.eventType} " +
                    "package=$packageName window_event=$windowEvent scrolled=$scrolled",
            )
        } else if (scrolled) {
            acceptedScrollCount += 1
            if (acceptedScrollCount == 1L || acceptedScrollCount % CONTENT_LOG_SAMPLE == 0L) {
                Log.d(
                    TAG,
                    "LOCKIN_ACCESSIBILITY operation=event_offer_scroll trace_id=$traceId " +
                        "package=$packageName accepted_scroll_count=$acceptedScrollCount",
                )
            }
        } else {
            acceptedContentCount += 1
            if (acceptedContentCount == 1L || acceptedContentCount % CONTENT_LOG_SAMPLE == 0L) {
                Log.d(
                    TAG,
                    "LOCKIN_ACCESSIBILITY operation=event_offer_sample trace_id=$traceId event_type=${event.eventType} " +
                        "package=$packageName accepted_content_count=$acceptedContentCount",
                )
            }
        }
        if (event.eventType == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED) {
            // Android owns the callback event. Keep only the latest accepted copy;
            // resolving its source can block on another app, so do that on the worker.
            enforcer.offerContent(packageName, AccessibilityEvent(event), traceId)
            return
        }
        enforcer.offer(
            packageName,
            event.className?.toString(),
            traceId = traceId,
            scrolled = scrolled,
            windowEvent = windowEvent,
        )
    }

    private fun logDropped(eventType: Int, reason: String) {
        droppedEventCount += 1
        if (droppedEventCount == 1L || droppedEventCount % DROP_LOG_SAMPLE == 0L) {
            Log.d(
                TAG,
                "LOCKIN_ACCESSIBILITY operation=event_drop event_type=$eventType reason=$reason " +
                    "dropped_count=$droppedEventCount",
            )
        }
    }

    private fun logDecision(decision: ForegroundEnforcer.Decision) {
        when (decision) {
            ForegroundEnforcer.Decision.Ignore -> Unit
            is ForegroundEnforcer.Decision.Allow -> {
                Log.d(
                    TAG,
                    "LOCKIN_ENFORCEMENT operation=decision trace_id=${decision.traceId} outcome=allow",
                )
            }
            is ForegroundEnforcer.Decision.Block -> {
                Log.i(
                    TAG,
                    "LOCKIN_ENFORCEMENT operation=decision trace_id=${decision.traceId} " +
                        "outcome=block flow=${decision.flowId}",
                )
            }
        }
    }

    override fun onUnbind(intent: Intent?): Boolean {
        if (::enforcer.isInitialized) enforcer.stop()
        return super.onUnbind(intent)
    }

    override fun onInterrupt() {
        Log.w(TAG, "LOCKIN_ACCESSIBILITY operation=service_interrupt outcome=interrupted")
    }

    override fun onDestroy() {
        if (::enforcer.isInitialized) enforcer.stop()
        Log.i(TAG, "LOCKIN_ACCESSIBILITY operation=service_stop outcome=stopped offers=${offerSequence.get()}")
        super.onDestroy()
    }

    private companion object {
        const val TAG = "LockinAccessibility"
        const val DROP_LOG_SAMPLE = 50L
        const val CONTENT_LOG_SAMPLE = 20L
        const val SCROLL_DEBOUNCE_MS = 150L
    }
}
