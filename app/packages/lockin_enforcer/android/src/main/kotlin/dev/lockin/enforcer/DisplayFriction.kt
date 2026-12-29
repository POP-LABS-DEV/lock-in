package dev.lockin.enforcer

import android.app.NotificationManager
import android.content.Context
import android.graphics.Color
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import android.view.View
import android.view.WindowManager

/**
 * Manages progressive display friction: system grayscale (via Settings.Secure or overlay filter),
 * touch-through screen dimming, and optional notification muting.
 *
 * Interaction is permitted under friction via FLAG_NOT_TOUCHABLE and FLAG_NOT_FOCUSABLE.
 */
class DisplayFriction(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())
    private val windowManager = try {
        context.getSystemService(WindowManager::class.java)
    } catch (_: Exception) {
        null
    }
    private val notificationManager = try {
        context.getSystemService(NotificationManager::class.java)
    } catch (_: Exception) {
        null
    }

    private var overlayView: View? = null
    private var closed = false
    private var overlayAttached = false
    private var daltonizerOverridden = false
    private var previousInterruptionFilter: Int? = null

    var isActive: Boolean = false
        private set

    fun apply(grayscale: Boolean, dimPercent: Int, muteNotifications: Boolean = false) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            applyOnMain(grayscale, dimPercent, muteNotifications)
        } else {
            main.post { applyOnMain(grayscale, dimPercent, muteNotifications) }
        }
    }

    fun clear() {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            clearOnMain()
        } else {
            main.post { clearOnMain() }
        }
    }

    /** Called on service unbind; an in-flight verdict may still post an apply. */
    internal fun close() {
        closed = true
        main.removeCallbacksAndMessages(null)
        clearOnMain()
    }

    private fun applyOnMain(grayscale: Boolean, dimPercent: Int, muteNotifications: Boolean) {
        if (closed) return
        isActive = true

        // 1. Grayscale
        if (grayscale) {
            applyGrayscale()
        } else if (daltonizerOverridden) {
            restoreGrayscale()
        }

        // 2. Dimming & Overlay
        applyDimmingOverlay(dimPercent, grayscale)

        // 3. Notification Muting
        if (muteNotifications) {
            applyNotificationMute()
        } else if (previousInterruptionFilter != null) {
            restoreNotificationMute()
        }
    }

    private fun clearOnMain() {
        if (!isActive) return
        isActive = false

        if (daltonizerOverridden) {
            restoreGrayscale()
        }
        removeOverlay()
        restoreNotificationMute()
    }

    private fun applyGrayscale() {
        try {
            val cr = context.contentResolver
            if (cr != null) {
                val current = Settings.Secure.getInt(cr, "accessibility_display_daltonizer_enabled", 0)
                if (current == 0) {
                    Settings.Secure.putInt(cr, "accessibility_display_daltonizer", 0) // Monochrome
                    Settings.Secure.putInt(cr, "accessibility_display_daltonizer_enabled", 1)
                    daltonizerOverridden = true
                }
            }
        } catch (error: Exception) {
            Log.d(TAG, "Settings.Secure daltonizer unavailable: ${error.message}")
        }
    }

    private fun restoreGrayscale() {
        try {
            val cr = context.contentResolver
            if (cr != null) {
                Settings.Secure.putInt(cr, "accessibility_display_daltonizer_enabled", 0)
            }
        } catch (error: Exception) {
            Log.d(TAG, "Failed to restore daltonizer: ${error.message}")
        } finally {
            daltonizerOverridden = false
        }
    }

    private fun applyDimmingOverlay(dimPercent: Int, grayscale: Boolean) {
        val manager = windowManager ?: return
        val clampedDim = dimPercent.coerceIn(0, 100)

        val view = overlayView ?: View(context).also { v ->
            overlayView = v
        }

        val alpha = (clampedDim * 255 / 100).coerceIn(0, 240)
        view.setBackgroundColor(Color.argb(alpha, 0, 0, 0))

        if (grayscale) {
            val colorMatrix = ColorMatrix().apply { setSaturation(0f) }
            val paint = Paint().apply { colorFilter = ColorMatrixColorFilter(colorMatrix) }
            view.setLayerType(View.LAYER_TYPE_HARDWARE, paint)
        } else {
            view.setLayerType(View.LAYER_TYPE_NONE, null)
        }

        view.visibility = if (clampedDim > 0 || grayscale) View.VISIBLE else View.GONE

        if (!overlayAttached) {
            val params = WindowManager.LayoutParams(
                WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                    WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                    WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                PixelFormat.TRANSLUCENT,
            )
            try {
                manager.addView(view, params)
                overlayAttached = true
            } catch (error: Exception) {
                Log.w(TAG, "Failed to add display friction overlay", error)
            }
        }
    }

    private fun removeOverlay() {
        val manager = windowManager ?: return
        val view = overlayView ?: return
        if (overlayAttached) {
            try {
                manager.removeView(view)
            } catch (error: Exception) {
                Log.w(TAG, "Failed to remove display friction overlay", error)
            } finally {
                overlayAttached = false
            }
        }
        overlayView = null
    }

    private fun applyNotificationMute() {
        val nm = notificationManager ?: return
        try {
            if (previousInterruptionFilter == null && nm.isNotificationPolicyAccessGranted) {
                previousInterruptionFilter = nm.currentInterruptionFilter
                nm.setInterruptionFilter(NotificationManager.INTERRUPTION_FILTER_ALARMS)
            }
        } catch (error: Exception) {
            Log.d(TAG, "Notification policy access not granted or failed: ${error.message}")
        }
    }

    private fun restoreNotificationMute() {
        val nm = notificationManager ?: return
        val prev = previousInterruptionFilter ?: return
        try {
            if (nm.isNotificationPolicyAccessGranted) {
                nm.setInterruptionFilter(prev)
            }
        } catch (error: Exception) {
            Log.d(TAG, "Failed to restore notification interruption filter: ${error.message}")
        } finally {
            previousInterruptionFilter = null
        }
    }

    companion object {
        private const val TAG = "DisplayFriction"
    }
}
