package dev.lockin.v2.harness

import android.accessibilityservice.AccessibilityService
import android.view.accessibility.AccessibilityEvent

/** A third-party service the accessibility allow-list is supposed to refuse. */
class FakeAccessibilityService : AccessibilityService() {
    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit

    override fun onInterrupt() = Unit
}
