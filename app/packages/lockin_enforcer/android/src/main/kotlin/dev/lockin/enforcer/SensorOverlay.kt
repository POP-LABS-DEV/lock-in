package dev.lockin.enforcer

import android.content.Context
import android.content.Intent
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.TextView

/** Full-screen cover used while accessibility is off. */
class SensorOverlay(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())
    private val windowManager = context.getSystemService(WindowManager::class.java)
    private var container: LinearLayout? = null
    private var messageView: TextView? = null
    private var added = false
    private var loggedPermission = false

    fun show(text: String) {
        main.post { showOnMain(text) }
    }

    fun hide() {
        main.post { hideOnMain() }
    }

    private fun showOnMain(text: String) {
        if (!Settings.canDrawOverlays(context)) {
            if (!loggedPermission) {
                loggedPermission = true
                Log.w(TAG, "overlay permission is off, so the sensor cover stays hidden")
            }
            return
        }
        val manager = windowManager ?: return
        val root = container ?: buildView().also { container = it }
        messageView?.text = text
        root.visibility = View.VISIBLE
        if (added) return
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
            PixelFormat.TRANSLUCENT,
        )
        try {
            manager.addView(root, params)
            added = true
        } catch (error: Exception) {
            Log.w(TAG, "sensor overlay did not attach", error)
        }
    }

    private fun hideOnMain() {
        val current = container ?: return
        if (added) {
            try {
                windowManager?.removeView(current)
            } catch (error: Exception) {
                Log.w(TAG, "sensor overlay did not detach", error)
            }
            added = false
        }
        current.visibility = View.GONE
    }

    private fun buildView(): LinearLayout {
        val root = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(FILL)
            val pad = dp(32)
            setPadding(pad, pad, pad, pad)
        }

        val message = TextView(context).apply {
            textSize = 20f
            setTextColor(INK)
            gravity = Gravity.CENTER
        }
        messageView = message

        val actionButton = TextView(context).apply {
            text = "Turn on accessibility"
            textSize = 16f
            setTextColor(ACCENT_INK)
            gravity = Gravity.CENTER
            background = GradientDrawable().apply {
                cornerRadius = dp(12).toFloat()
                setColor(ACCENT)
            }
            val hPad = dp(24)
            val vPad = dp(14)
            setPadding(hPad, vPad, hPad, vPad)
            setOnClickListener {
                hide()
                try {
                    val intent = Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                    context.startActivity(intent)
                } catch (error: Exception) {
                    Log.w(TAG, "failed to open accessibility settings", error)
                }
            }
        }

        val homeButton = TextView(context).apply {
            text = "Go home"
            textSize = 15f
            setTextColor(MUTED)
            gravity = Gravity.CENTER
            val hPad = dp(20)
            val vPad = dp(12)
            setPadding(hPad, vPad, hPad, vPad)
            setOnClickListener {
                hide()
                try {
                    val intent = Intent(Intent.ACTION_MAIN).apply {
                        addCategory(Intent.CATEGORY_HOME)
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                    context.startActivity(intent)
                } catch (error: Exception) {
                    Log.w(TAG, "failed to open home", error)
                }
            }
        }

        val messageParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply {
            bottomMargin = dp(24)
        }

        val actionParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply {
            bottomMargin = dp(12)
        }

        val homeParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        )

        root.addView(message, messageParams)
        root.addView(actionButton, actionParams)
        root.addView(homeButton, homeParams)
        return root
    }

    private fun dp(value: Int): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value.toFloat(),
            context.resources.displayMetrics,
        ).toInt()

    private companion object {
        const val TAG = "LockinSensors"
        const val FILL = 0xFF141612.toInt()
        const val INK = 0xFFF4F0E6.toInt()
        const val ACCENT = 0xFFE8C4A2.toInt()
        const val ACCENT_INK = 0xFF141612.toInt()
        const val MUTED = 0xFFA29D96.toInt()
    }
}
