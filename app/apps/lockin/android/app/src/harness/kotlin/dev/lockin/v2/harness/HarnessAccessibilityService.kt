package dev.lockin.v2.harness

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo
import android.content.ComponentName
import android.content.Intent
import android.os.SystemClock
import android.view.accessibility.AccessibilityEvent
import dev.lockin.enforcer.ForegroundEnforcer
import dev.lockin.enforcer.WindowEventGate
import chrisalexanderpop.lockin.app.protections.AccessibilitySettingGuard
import chrisalexanderpop.lockin.app.wiring.VerticalWiring

/**
 * The service provision binds. It evaluates the same way the prod service does, and logs the marks
 * the harness scrapes. Event, verdict, and overlay share one id so a run can time the gaps.
 * Prod does not ship this class.
 */
class HarnessAccessibilityService : AccessibilityService() {
    private lateinit var enforcer: ForegroundEnforcer
    private val gate = WindowEventGate(
        AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED,
        AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED,
        AccessibilityEvent.TYPE_WINDOWS_CHANGED,
    )

    override fun onServiceConnected() {
        super.onServiceConnected()
        val info = serviceInfo
        info.flags = info.flags or
            AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS or
            AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        info.eventTypes = info.eventTypes or AccessibilityEvent.TYPE_WINDOWS_CHANGED
        serviceInfo = info
        if (::enforcer.isInitialized) enforcer.stop()
        enforcer = ForegroundEnforcer(
            this,
            { decision ->
                when (decision) {
                    is ForegroundEnforcer.Decision.Block ->
                        Marks.mark("verdict", decision.traceId)
                    is ForegroundEnforcer.Decision.Allow ->
                        Marks.mark("verdict", decision.traceId)
                    ForegroundEnforcer.Decision.Ignore -> Unit
                }
            },
            { traceId -> Marks.mark("overlay", traceId) },
        )
        enforcer.start()
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent) {
        val pkg = event.packageName?.toString().orEmpty()
        val windowsChanged = event.eventType == AccessibilityEvent.TYPE_WINDOWS_CHANGED
        if (pkg.isEmpty() && !windowsChanged) return
        if (event.eventType == AccessibilityEvent.TYPE_VIEW_SCROLLED) {
            enforcer.offer(pkg, event.className?.toString(), scrolled = true)
            return
        }
        if (!gate.accept(event.eventType, SystemClock.uptimeMillis())) return
        val traceId = "$pkg-${SystemClock.elapsedRealtimeNanos()}"
        Marks.mark("event", traceId)
        val windowEvent = windowsChanged ||
            event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED
        enforcer.offer(pkg, event.className?.toString(), traceId, windowEvent = windowEvent)
    }

    override fun onInterrupt() {}

    override fun onUnbind(intent: Intent?): Boolean {
        if (::enforcer.isInitialized) enforcer.stop()
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        if (::enforcer.isInitialized) enforcer.stop()
        val admin = ComponentName(packageName, VerticalWiring.ADMIN_CLASS)
        AccessibilitySettingGuard.restoreNow(
            this,
            admin,
            "dev.lockin.v2.harness.HarnessAccessibilityService",
        )
        super.onDestroy()
    }
}
