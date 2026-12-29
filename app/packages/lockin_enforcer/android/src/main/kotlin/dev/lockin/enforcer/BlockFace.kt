package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import dev.lockin.enforcer.install.InstallRegistry
import dev.lockin.enforcer.install.browserExtensionMissing
import dev.lockin.enforcer.install.browserPrivateBrowsingMissing
import dev.lockin.enforcer.install.browserSupportsExtension
import dev.lockin.enforcer.install.exportBundledExtension
import dev.lockin.enforcer.install.firefoxGuideSteps
import dev.lockin.enforcer.install.hasBundledExtension
import dev.lockin.enforcer.install.openBundledExtension
import dev.lockin.proto.moment.v1.MomentChoice

/** Full-screen host whose empty area does not take the touch. */
internal class HoleFrame(service: AccessibilityService) : FrameLayout(service) {
    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        if (childUnder(ev.x, ev.y) == null) return false
        return super.dispatchTouchEvent(ev)
    }

    private fun childUnder(x: Float, y: Float): View? {
        for (index in childCount - 1 downTo 0) {
            val child = getChildAt(index)
            if (child.visibility != View.VISIBLE || !child.isClickable) continue
            val params = child.layoutParams as? LayoutParams
            val left = if (child.width > 0) child.left.toFloat() else params?.leftMargin?.toFloat() ?: 0f
            val top = if (child.height > 0) child.top.toFloat() else params?.topMargin?.toFloat() ?: 0f
            val width = if (child.width > 0) child.width else params?.width ?: 0
            val height = if (child.height > 0) child.height else params?.height ?: 0
            if (width <= 0 || height <= 0) continue
            if (x >= left && y >= top && x < left + width && y < top + height) return child
        }
        return null
    }
}

private enum class GlyphKind { LOCK, CLOCK, SHIELD }

/** Crisp vector icon drawn directly on Canvas so the overlay needs no XML drawable assets. */
private class BlockGlyphDrawable(
    private var kind: GlyphKind,
    private var strokeColor: Int,
) : Drawable() {
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }

    fun update(nextKind: GlyphKind, nextColor: Int) {
        if (kind == nextKind && strokeColor == nextColor) return
        kind = nextKind
        strokeColor = nextColor
        invalidateSelf()
    }

    override fun draw(canvas: Canvas) {
        val b = bounds
        val size = minOf(b.width(), b.height()).toFloat()
        if (size <= 0f) return
        val s = size / 24f
        val ox = b.left + (b.width() - size) / 2f
        val oy = b.top + (b.height() - size) / 2f
        strokePaint.color = strokeColor
        strokePaint.strokeWidth = 2.1f * s
        fillPaint.color = strokeColor

        when (kind) {
            GlyphKind.LOCK -> {
                canvas.drawRoundRect(
                    RectF(ox + 4f * s, oy + 11f * s, ox + 20f * s, oy + 21f * s),
                    2.5f * s,
                    2.5f * s,
                    strokePaint,
                )
                val shackle = Path().apply {
                    moveTo(ox + 8f * s, oy + 11f * s)
                    lineTo(ox + 8f * s, oy + 7.5f * s)
                    arcTo(
                        RectF(ox + 8f * s, oy + 3.5f * s, ox + 16f * s, oy + 11.5f * s),
                        180f,
                        180f,
                        false,
                    )
                    lineTo(ox + 16f * s, oy + 11f * s)
                }
                canvas.drawPath(shackle, strokePaint)
                canvas.drawCircle(ox + 12f * s, oy + 16f * s, 1.3f * s, fillPaint)
            }
            GlyphKind.CLOCK -> {
                canvas.drawCircle(ox + 12f * s, oy + 12f * s, 9f * s, strokePaint)
                canvas.drawLine(ox + 12f * s, oy + 7f * s, ox + 12f * s, oy + 12f * s, strokePaint)
                canvas.drawLine(ox + 12f * s, oy + 12f * s, ox + 15.5f * s, oy + 14.2f * s, strokePaint)
            }
            GlyphKind.SHIELD -> {
                val shield = Path().apply {
                    moveTo(ox + 12f * s, oy + 21.5f * s)
                    cubicTo(
                        ox + 17.5f * s,
                        oy + 18.8f * s,
                        ox + 20f * s,
                        oy + 15.2f * s,
                        ox + 20f * s,
                        oy + 10.5f * s,
                    )
                    lineTo(ox + 20f * s, oy + 5.2f * s)
                    lineTo(ox + 12f * s, oy + 2.5f * s)
                    lineTo(ox + 4f * s, oy + 5.2f * s)
                    lineTo(ox + 4f * s, oy + 10.5f * s)
                    cubicTo(
                        ox + 4f * s,
                        oy + 15.2f * s,
                        ox + 6.5f * s,
                        oy + 18.8f * s,
                        ox + 12f * s,
                        oy + 21.5f * s,
                    )
                    close()
                }
                canvas.drawPath(shield, strokePaint)
                canvas.drawLine(ox + 12f * s, oy + 8f * s, ox + 12f * s, oy + 12.6f * s, strokePaint)
                canvas.drawCircle(ox + 12f * s, oy + 16f * s, 1.15f * s, fillPaint)
            }
        }
    }

    override fun setAlpha(alpha: Int) {
        strokePaint.alpha = alpha
        fillPaint.alpha = alpha
    }

    override fun setColorFilter(colorFilter: ColorFilter?) {
        strokePaint.colorFilter = colorFilter
        fillPaint.colorFilter = colorFilter
    }

    @Deprecated("Deprecated in Java")
    override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
}

/**
 * The block surface for one window.
 * A separate overlay window is the size of that window. If a second token is refused,
 * [reparent] moves the surface onto one full-screen host.
 */
internal class BlockFace(
    private val service: AccessibilityService,
    private val actions: BlockActions,
    private val runContinue: (Runnable) -> Unit,
    private val onTarget: (String, String?) -> Unit,
    private val onBack: (CoverSlot) -> Unit,
) {
    private val density = service.resources.displayMetrics.density
    private fun dp(value: Float): Int = (density * value).toInt()

    private val windowManager = service.getSystemService(WindowManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val appLabelCache = HashMap<String, String>()

    // Top ambient bar elements
    private val clock = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        setTextColor(BlockLook.MUTED)
        typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
        visibility = View.GONE
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { marginEnd = dp(10f) }
    }
    private val topPillDot = View(service).apply {
        layoutParams = LinearLayout.LayoutParams(dp(6f), dp(6f)).apply {
            marginEnd = dp(6f)
        }
    }
    private val topPillText = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
        setTextColor(BlockLook.ACCENT)
        typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
        text = "Blocked"
    }
    private val topPill = LinearLayout(service).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        background = roundedBox(BlockLook.PANEL, BlockLook.LINE, 999f)
        setPadding(dp(11f), dp(5f), dp(11f), dp(5f))
        addView(topPillDot)
        addView(topPillText)
    }
    private val topBar = LinearLayout(service).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(dp(20f), dp(42f), dp(20f), dp(8f))
        val brandIcon = ImageView(service).apply {
            setImageDrawable(BlockGlyphDrawable(GlyphKind.LOCK, BlockLook.ACCENT))
            layoutParams = LinearLayout.LayoutParams(dp(13f), dp(13f))
        }
        val brandBadge = FrameLayout(service).apply {
            background = roundedBox(BlockLook.PANEL, BlockLook.LINE, 7f)
            layoutParams = LinearLayout.LayoutParams(dp(22f), dp(22f)).apply {
                marginEnd = dp(8f)
            }
            addView(
                brandIcon,
                FrameLayout.LayoutParams(dp(13f), dp(13f), Gravity.CENTER),
            )
        }
        val brandText = TextView(service).apply {
            text = "LOCK-IN"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            setTextColor(BlockLook.FAINT)
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
            letterSpacing = 0.18f
        }
        val leftBrand = LinearLayout(service).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            addView(brandBadge)
            addView(brandText)
        }
        addView(leftBrand)
        addView(clock)
        addView(topPill)
    }

    // Concentric hero emblem
    private val emblemGlyph = BlockGlyphDrawable(GlyphKind.LOCK, BlockLook.ACCENT)
    private val emblemInner = FrameLayout(service).apply {
        layoutParams = FrameLayout.LayoutParams(dp(46f), dp(46f), Gravity.CENTER)
        val iconView = ImageView(service).apply {
            setImageDrawable(emblemGlyph)
            layoutParams = FrameLayout.LayoutParams(dp(22f), dp(22f), Gravity.CENTER)
        }
        addView(iconView)
    }
    private val emblemOuter = FrameLayout(service).apply {
        layoutParams = LinearLayout.LayoutParams(dp(64f), dp(64f)).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            bottomMargin = dp(14f)
        }
        addView(emblemInner)
    }

    // Target & Cause pills
    private val targetChip = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
        setTextColor(BlockLook.BODY)
        typeface = Typeface.MONOSPACE
        background = roundedBox(BlockLook.INSET, BlockLook.LINE, 999f)
        setPadding(dp(10f), dp(4f), dp(10f), dp(4f))
        visibility = View.GONE
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { marginEnd = dp(7f) }
    }
    private val causePill = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
        setTextColor(BlockLook.ACCENT)
        typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
        setPadding(dp(10f), dp(4f), dp(10f), dp(4f))
        text = "Blocked"
    }
    private val pillRow = LinearLayout(service).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { bottomMargin = dp(12f) }
        addView(targetChip)
        addView(causePill)
    }

    // Hero text
    private val headline = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
        setTextColor(BlockLook.BODY)
        typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
        gravity = Gravity.CENTER
        setLineSpacing(0f, 1.18f)
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        )
    }
    private val explanation = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14.5f)
        setTextColor(BlockLook.MUTED)
        gravity = Gravity.CENTER
        setLineSpacing(0f, 1.35f)
        visibility = View.GONE
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(8f) }
    }

    // Countdown panel (for pause / friction delays)
    private val countdownNum = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 34f)
        setTextColor(BlockLook.BODY)
        typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
        gravity = Gravity.CENTER
    }
    private val countdownCaption = TextView(service).apply {
        text = "Wait here to continue, or leave now."
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
        setTextColor(BlockLook.MUTED)
        gravity = Gravity.CENTER
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(4f) }
    }
    private val countdownBox = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        background = roundedBox(BlockLook.INSET, BlockLook.LINE, 14f)
        setPadding(dp(14f), dp(14f), dp(14f), dp(12f))
        visibility = View.GONE
        layoutParams = insetParams(topDp = 16f)
        addView(countdownNum)
        addView(countdownCaption)
    }

    // Cover line & Future-you recessed left-accented notes
    private val messageBar = View(service)
    private val message = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
        setTextColor(BlockLook.BODY)
        setLineSpacing(0f, 1.32f)
        visibility = View.GONE
    }
    private val messageBox = accentNoteBox("YOUR NOTE", message, messageBar)

    private val futureBar = View(service)
    private val future = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
        setTextColor(BlockLook.BODY)
        setLineSpacing(0f, 1.32f)
        visibility = View.GONE
    }
    private val futureBox = accentNoteBox("WHAT YOU MEANT TO DO", future, futureBar)

    // Stats & Source recessed boxes
    private val stats = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        setTextColor(BlockLook.MUTED)
        gravity = Gravity.CENTER
        visibility = View.GONE
    }
    private val statsBox = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        background = roundedBox(BlockLook.INSET, BlockLook.LINE, 12f)
        setPadding(dp(12f), dp(10f), dp(12f), dp(10f))
        visibility = View.GONE
        layoutParams = insetParams(topDp = 10f)
        addView(stats)
    }

    private val source = TextView(service).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
        setTextColor(BlockLook.FAINT)
        typeface = Typeface.MONOSPACE
        setLineSpacing(0f, 1.35f)
        visibility = View.GONE
    }
    private val sourceBox = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        background = roundedBox(BlockLook.INSET, BlockLook.LINE, 10f)
        setPadding(dp(12f), dp(10f), dp(12f), dp(10f))
        visibility = View.GONE
        layoutParams = insetParams(topDp = 12f)
        addView(source)
    }

    private val image = ImageView(service).apply {
        scaleType = ImageView.ScaleType.CENTER_CROP
        visibility = View.GONE
    }
    private val photoScrim = View(service).apply {
        setBackgroundColor(BlockLook.PHOTO_SCRIM)
        visibility = View.GONE
    }

    private var launchPackage = ""
    private var guideMissing = false
    private var guideExported = false
    private var slot: CoverSlot? = null
    private var countdownEndsAtMs = 0L
    private val countdownTick = object : Runnable {
        override fun run() {
            if (root.visibility != View.VISIBLE || countdownEndsAtMs <= 0L) return
            val leftMs = (countdownEndsAtMs - System.currentTimeMillis()).coerceAtLeast(0L)
            val secs = ((leftMs + 999L) / 1000L).toInt()
            val mins = secs / 60
            val rem = secs % 60
            countdownNum.text = String.format("%d:%02d", mins, rem)
            if (secs > 0) {
                main.postDelayed(this, 500L)
            }
        }
    }

    private val buttons = linkedMapOf(
        MomentChoice.MOMENT_CHOICE_GO_BACK to action("Go to home screen", primary = true) { slot ->
            // Same path as a close rule: Home, not Back. Back only steps inside the app.
            onBack(slot)
        },
        MomentChoice.MOMENT_CHOICE_LAUNCH_INTENTION to action("Open what you meant", primary = false) { slot ->
            if (guideMissing) {
                InstallRegistry.openInstallFlow(service, slot.packageName)
            } else {
                actions.openMeant(launchPackage)
            }
        },
        MomentChoice.MOMENT_CHOICE_CONTINUE to action("Continue", primary = false) { _ ->
            runContinue(Runnable { actions.continueMoment() })
        },
        MomentChoice.MOMENT_CHOICE_ASK_FOR_GRANT to action("Request unlock", primary = false) { _ ->
            actions.askForPass()
        },
    )
    private val guideTitle = TextView(service).apply {
        text = "Install the Lock-In extension"
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 15.5f)
        setTextColor(BlockLook.BODY)
        typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
        gravity = Gravity.CENTER
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        )
    }
    private val guideSteps = TextView(service).apply {
        text = firefoxGuideSteps.joinToString("\n")
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
        setTextColor(BlockLook.MUTED)
        setLineSpacing(0f, 1.35f)
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply {
            topMargin = dp(8f)
            bottomMargin = dp(4f)
        }
    }
    private val guideExport = action("Export .xpi to Downloads", primary = false) { exportToDownloads() }
    private val guideInstall = action("Install Lock-In extension", primary = true) { slot ->
        InstallRegistry.noteSetupTransition(slot.packageName)
        openBundledExtension(service, slot.packageName)
        hide()
    }
    private val guideOpenNewTab = action("Open setup tab in Firefox", primary = false) { slot ->
        InstallRegistry.openNewTab(service, slot.packageName)
        hide()
    }
    private val guideNotBundled = TextView(service).apply {
        text = "The extension file is missing from this build of Lock-In. Update or reinstall the app."
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        setTextColor(BlockLook.MUTED)
        gravity = Gravity.CENTER
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(8f) }
    }
    private val guideCheck = action("Check again", primary = false) { slot -> applyGuide(slot) }
    private val gapLog = action("Log this time", primary = true) { _ ->
        openCalendarQuickLog(service)
    }
    private val guide = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        visibility = View.GONE
        background = roundedBox(BlockLook.INSET, BlockLook.LINE, 14f)
        val pad = dp(14f)
        setPadding(pad, pad, pad, pad)
        layoutParams = insetParams(topDp = 14f)
        addView(guideTitle)
        addView(guideSteps)
        addView(guideInstall)
        addView(guideExport)
        addView(guideOpenNewTab)
        addView(guideNotBundled)
        addView(guideCheck)
    }
    private val buttonStack = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(10f) }
        addView(gapLog)
        for (button in buttons.values) addView(button)
    }

    private val panel = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        clipChildren = true
        clipToPadding = true
        background = roundedBox(BlockLook.PANEL, BlockLook.LINE, 22f)
        val px = dp(22f)
        val py = dp(24f)
        setPadding(px, py, px, dp(20f))
        addView(emblemOuter)
        addView(pillRow)
        addView(headline)
        addView(explanation)
        addView(countdownBox)
        addView(messageBox)
        addView(futureBox)
        addView(statsBox)
        addView(guide)
        addView(buttonStack)
        addView(sourceBox)
    }

    private val whisper = TextView(service).apply {
        text = "This app is hidden while it's blocked."
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
        setTextColor(BlockLook.FAINT)
        gravity = Gravity.CENTER
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(14f) }
    }

    private val cardColumn = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER
        val hMargin = dp(20f)
        setPadding(hMargin, dp(12f), hMargin, dp(28f))
        addView(
            panel,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
        )
        addView(whisper)
    }

    private val scrollHost = ScrollView(service).apply {
        isFillViewport = true
        isVerticalScrollBarEnabled = false
        overScrollMode = View.OVER_SCROLL_NEVER
        addView(
            cardColumn,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER,
            ),
        )
    }

    private val contentShell = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        addView(
            topBar,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
        )
        addView(
            scrollHost,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                0,
                1f,
            ),
        )
    }

    val root: FrameLayout = FrameLayout(service).apply {
        // 100% opaque obsidian canvas — zero pixels bleed through from the app underneath.
        setBackgroundColor(BlockLook.FILL)
        isClickable = true
        clipChildren = true
        clipToPadding = true
        visibility = View.GONE
        addView(
            image,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
            ),
        )
        addView(
            photoScrim,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
            ),
        )
        addView(
            contentShell,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
            ),
        )
    }
    var windowed = false
        private set

    fun currentBounds(): PaneRect = bounds
    private var hosted = false
    private var bounds = PaneRect(0, 0, 1, 1)
    private var attachedBounds: PaneRect? = null
    private var lastTouchThrough: Boolean? = null
    private var lastFocusable: Boolean? = null
    private var passThrough = false
    private var boundCopy: BlockCopy? = null
    private var boundPackage = ""
    private var boundFloating = false
    private var lastPanelMode = -1
    private val painter = BlockLookPainter(
        service = service,
        main = main,
        root = root,
        image = image,
        clock = clock,
        message = message,
        stats = stats,
        source = source,
        photoScrim = photoScrim,
        messageContainer = messageBox,
        statsContainer = statsBox,
        sourceContainer = sourceBox,
    )

    init {
        applyTone(BlockLook.ACCENT, GlyphKind.LOCK, "Blocked")
    }

    fun setPassThrough(enabled: Boolean) {
        passThrough = enabled
        val recentsCard = slot?.copy?.origin == "RecentsCard"
        root.isClickable = !(recentsCard || passThrough)
    }

    fun show(next: CoverSlot) {
        slot = next
        val copy = next.copy
        val recentsCard = copy.origin == "RecentsCard"
        val touchThrough = recentsCard || passThrough
        val floating = next.floating || next.isPictureInPicture
        root.isClickable = !touchThrough
        adaptRegion(next.bounds, recentsCard)
        if (root.visibility == View.VISIBLE &&
            copy == boundCopy &&
            next.packageName == boundPackage &&
            floating == boundFloating
        ) {
            return
        }
        boundCopy = copy
        boundPackage = next.packageName
        boundFloating = floating
        buttons[MomentChoice.MOMENT_CHOICE_GO_BACK]?.text =
            if (floating) "Close window" else "Go to home screen"
        painter.onShow(copy)

        val strict = copy.origin.equals("Screen", ignoreCase = true) || copy.lockoutRestOfDay
        val toneColor = when {
            strict -> BlockLook.DANGER
            copy.isFriction -> BlockLook.INFO
            else -> BlockLook.ACCENT
        }
        val glyph = when {
            strict -> GlyphKind.SHIELD
            copy.isFriction -> GlyphKind.CLOCK
            else -> GlyphKind.LOCK
        }
        val causeLabel = when {
            strict -> "Blocked"
            copy.isFriction -> "Pause"
            else -> "Blocked"
        }
        applyTone(toneColor, glyph, causeLabel)

        val appLabel = resolveAppLabel(next.packageName)
        if (appLabel.isNotBlank()) {
            targetChip.text = appLabel
            targetChip.visibility = View.VISIBLE
        } else {
            targetChip.visibility = View.GONE
        }

        val lines = copy.explanation.split('\n').map { it.trim() }.filter { it.isNotEmpty() }
        headline.text = lines.firstOrNull() ?: "This app is blocked."
        val rest = lines.drop(1).joinToString("\n")
        explanation.text = rest
        explanation.visibility = if (rest.isBlank()) View.GONE else View.VISIBLE

        bindCountdown(copy)

        gapLog.visibility = if (
            CalendarWatch.blocks(copy.flowId, copy.contributing, copy.explanation)
        ) {
            View.VISIBLE
        } else {
            View.GONE
        }
        future.text = copy.futureYou
        val futureVis = if (copy.futureYou.isBlank()) View.GONE else View.VISIBLE
        future.visibility = futureVis
        futureBox.visibility = futureVis

        launchPackage = copy.launchPackage
        val choices = if (copy.flowId == "browser-no-frame") {
            listOf(MomentChoice.MOMENT_CHOICE_GO_BACK) +
                copy.choices.filterNot { it == MomentChoice.MOMENT_CHOICE_GO_BACK }
        } else {
            copy.choices
        }
        val wanted = choices.toSet()
        for ((choice, button) in buttons) {
            button.visibility = if (choice in wanted) View.VISIBLE else View.GONE
        }
        for (choice in choices) {
            val button = buttons[choice] ?: continue
            buttonStack.removeView(button)
            buttonStack.addView(button)
        }
        root.visibility = View.VISIBLE
        root.contentDescription = copy.explanation
        applyGuide(next)
    }

    private fun bindCountdown(copy: BlockCopy) {
        main.removeCallbacks(countdownTick)
        if (copy.isFriction && copy.endsAtUnixMs > System.currentTimeMillis()) {
            countdownEndsAtMs = copy.endsAtUnixMs
            countdownBox.visibility = View.VISIBLE
            countdownTick.run()
        } else {
            countdownEndsAtMs = 0L
            countdownBox.visibility = View.GONE
        }
    }

    private fun applyTone(toneColor: Int, glyph: GlyphKind, causeLabel: String) {
        emblemGlyph.update(glyph, toneColor)
        emblemOuter.background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(BlockLook.withAlpha(toneColor, 18))
            setStroke(dp(1f).coerceAtLeast(1), BlockLook.withAlpha(toneColor, 64))
        }
        emblemInner.background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(BlockLook.withAlpha(toneColor, 38))
        }
        topPillDot.background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(toneColor)
        }
        topPillText.setTextColor(toneColor)
        topPillText.text = causeLabel
        causePill.text = causeLabel
        causePill.setTextColor(toneColor)
        causePill.background = roundedBox(
            BlockLook.withAlpha(toneColor, 36),
            BlockLook.withAlpha(toneColor, 72),
            999f,
        )
        val stripeBg = GradientDrawable().apply {
            setColor(BlockLook.withAlpha(toneColor, 220))
            cornerRadius = density * 999f
        }
        messageBar.background = stripeBg
        futureBar.background = stripeBg.constantState?.newDrawable()?.mutate() ?: stripeBg
    }

    private fun resolveAppLabel(packageName: String): String {
        if (packageName.isBlank()) return ""
        appLabelCache[packageName]?.let { return it }
        val resolved = try {
            val info = service.packageManager.getApplicationInfo(packageName, 0)
            service.packageManager.getApplicationLabel(info).toString().trim()
        } catch (_: Exception) {
            ""
        }.ifBlank {
            packageName.substringAfterLast('.').replaceFirstChar { it.uppercase() }
        }
        appLabelCache[packageName] = resolved
        return resolved
    }

    private fun adaptRegion(region: PaneRect, recentsCard: Boolean) {
        val minPanelPx = dp(140f)
        val compactThresholdPx = dp(280f)
        val mode = when {
            region.width < minPanelPx || region.height < minPanelPx -> 0
            recentsCard || region.width < compactThresholdPx || region.height < compactThresholdPx -> 1
            else -> 2
        }
        if (mode == lastPanelMode) return
        lastPanelMode = mode
        if (mode == 0) {
            contentShell.visibility = View.GONE
            return
        }
        contentShell.visibility = View.VISIBLE
        val compact = mode == 1
        topBar.visibility = if (compact) View.GONE else View.VISIBLE
        whisper.visibility = if (compact) View.GONE else View.VISIBLE
        emblemOuter.visibility = if (compact) View.GONE else View.VISIBLE
        val hMargin = dp(if (compact) 10f else 20f)
        cardColumn.setPadding(hMargin, dp(if (compact) 10f else 12f), hMargin, dp(if (compact) 10f else 28f))
        val pad = dp(if (compact) 14f else 22f)
        panel.setPadding(pad, dp(if (compact) 14f else 24f), pad, dp(if (compact) 12f else 20f))
    }

    /**
     * Reads the heartbeat store the block gate reads, `browser-registrations.pb`, so
     * this card and Settings → Browsers and Links never disagree about one browser.
     */
    private fun applyGuide(slot: CoverSlot) {
        val now = System.currentTimeMillis()
        val capable = browserSupportsExtension(service, slot.packageName)
        val missing = browserExtensionMissing(service, slot.packageName, now)
        val needsPrivate = browserPrivateBrowsingMissing(service, slot.packageName, now)
        guideMissing = missing
        val unsupportedBrowserBlock = !capable && slot.copy.flowId == "browser-extension"
        val showGuide = (capable && (missing || needsPrivate)) || unsupportedBrowserBlock
        val bundled = hasBundledExtension(service)
        guide.visibility = if (showGuide) View.VISIBLE else View.GONE
        if (unsupportedBrowserBlock) {
            guideTitle.text = "Extensions are not supported in this browser"
            guideSteps.text =
                "Use Firefox (or another browser with extension support on Android), or turn off \"Block browsers without the extension\" in Lock-In → Settings → Browsers and links."
            guideExport.visibility = View.GONE
            guideInstall.visibility = View.GONE
            guideNotBundled.visibility = View.GONE
            guideOpenNewTab.visibility = View.GONE
            guideCheck.visibility = View.GONE
            return
        }
        if (needsPrivate && !missing) {
            guideTitle.text = "Allow in private windows"
            guideSteps.text =
                "Open Firefox Add-ons, tap Lock-In, and turn on \"Run in private windows\"."
            guideExport.visibility = View.GONE
            guideInstall.visibility = View.GONE
            guideNotBundled.visibility = View.GONE
        } else {
            guideTitle.text = "Install the Lock-In extension"
            guideSteps.text = guideText(guideExported)
            guideExport.visibility = if (missing && bundled) View.VISIBLE else View.GONE
            guideInstall.visibility = if (missing && bundled) View.VISIBLE else View.GONE
            guideNotBundled.visibility = if (missing && !bundled) View.VISIBLE else View.GONE
        }
        guideOpenNewTab.visibility = if (showGuide) View.VISIBLE else View.GONE
        guideCheck.visibility = if (showGuide) View.VISIBLE else View.GONE
    }

    /** Copies the bundled .xpi to Downloads and swaps step 3 to point at it. */
    private fun exportToDownloads() {
        val result = exportBundledExtension(service)
        Toast.makeText(service, result.message, Toast.LENGTH_LONG).show()
        if (result.exported) {
            guideExported = true
            guideSteps.text = guideText(true)
        }
    }

    /** The three steps, with step 3 pointing at Downloads once the file is there. */
    private fun guideText(exported: Boolean): String {
        if (!exported) return firefoxGuideSteps.joinToString("\n")
        val steps = firefoxGuideSteps.toMutableList()
        steps[steps.lastIndex] = "3. Pick the file from Downloads."
        return steps.joinToString("\n")
    }

    /** False when the overlay token is not ready yet. */
    fun attach(next: PaneRect): Boolean {
        val placed = coverFrame(next)
        val recentsCard = slot?.copy?.origin == "RecentsCard"
        val touchThrough = recentsCard || passThrough
        val focusable = !touchThrough && isFullScreenFrame(placed)
        adaptRegion(placed, recentsCard)
        bounds = placed
        if (hosted) {
            moveInParent(placed, recentsCard)
            return true
        }
        if (windowed) {
            moveWindow(placed, touchThrough, focusable)
            return true
        }
        return try {
            windowManager.addView(root, windowParams(placed, touchThrough, focusable))
            windowed = true
            attachedBounds = placed
            lastTouchThrough = touchThrough
            lastFocusable = focusable
            true
        } catch (error: WindowManager.BadTokenException) {
            Log.w(TAG, "overlay token not ready", error)
            false
        } catch (error: RuntimeException) {
            Log.w(TAG, "overlay refused", error)
            false
        }
    }

    fun reparent(host: FrameLayout, next: PaneRect) {
        val placed = coverFrame(next)
        val recentsCard = slot?.copy?.origin == "RecentsCard"
        adaptRegion(placed, recentsCard)
        bounds = placed
        if (windowed) {
            try {
                windowManager.removeView(root)
            } catch (_: RuntimeException) {
                // The window was already gone. The host still needs the surface.
            }
            windowed = false
        }
        val prev = attachedBounds
        if (root.parent === host) {
            if (recentsCard) {
                // Fast GPU translation path for Recents cards: zero WMS IPCs and zero relayout
                // unless width/height actually changed (e.g. edge clipping).
                if (prev == null || prev.width != placed.width || prev.height != placed.height) {
                    root.layoutParams = FrameLayout.LayoutParams(
                        placed.width.coerceAtLeast(1),
                        placed.height.coerceAtLeast(1),
                    )
                }
                root.translationX = placed.left.toFloat()
                root.translationY = placed.top.toFloat()
            } else {
                root.translationX = 0f
                root.translationY = 0f
                if (prev != placed || lastTouchThrough != false) {
                    root.layoutParams = parentParams(placed)
                }
            }
        } else {
            (root.parent as? ViewGroup)?.removeView(root)
            if (recentsCard) {
                root.translationX = placed.left.toFloat()
                root.translationY = placed.top.toFloat()
                host.addView(
                    root,
                    FrameLayout.LayoutParams(
                        placed.width.coerceAtLeast(1),
                        placed.height.coerceAtLeast(1),
                    ),
                )
            } else {
                root.translationX = 0f
                root.translationY = 0f
                host.addView(root, parentParams(placed))
            }
        }
        attachedBounds = placed
        lastTouchThrough = recentsCard
        lastFocusable = null
        hosted = true
    }

    fun hide() {
        main.removeCallbacks(countdownTick)
        countdownEndsAtMs = 0L
        painter.stop()
        boundCopy = null
        boundPackage = ""
        boundFloating = false
        passThrough = false
        root.visibility = View.GONE
        root.contentDescription = null
    }

    fun drop() {
        hide()
        if (windowed) {
            try {
                windowManager.removeView(root)
            } catch (_: RuntimeException) {
                // Already detached.
            }
            windowed = false
        }
        if (hosted) {
            (root.parent as? ViewGroup)?.removeView(root)
            hosted = false
        }
        attachedBounds = null
        lastTouchThrough = null
        lastFocusable = null
        painter.stop()
    }

    private fun moveWindow(next: PaneRect, touchThrough: Boolean, focusable: Boolean) {
        if (attachedBounds == next && lastTouchThrough == touchThrough && lastFocusable == focusable) return
        try {
            windowManager.updateViewLayout(root, windowParams(next, touchThrough, focusable))
            attachedBounds = next
            lastTouchThrough = touchThrough
            lastFocusable = focusable
        } catch (_: RuntimeException) {
            windowed = false
            attachedBounds = null
            lastFocusable = null
            attach(next)
        }
    }

    private fun moveInParent(next: PaneRect, recentsCard: Boolean) {
        if (!recentsCard) {
            root.translationX = 0f
            root.translationY = 0f
        }
        if (attachedBounds == next && lastTouchThrough == recentsCard) return
        root.layoutParams = parentParams(next)
        attachedBounds = next
        lastTouchThrough = recentsCard
    }

    private fun isFullScreenFrame(rect: PaneRect): Boolean {
        val metrics = windowManager.currentWindowMetrics.bounds
        return metrics.width() > 0 && metrics.height() > 0 &&
            rect.width >= metrics.width() && rect.height >= metrics.height()
    }

    private fun windowParams(next: PaneRect, touchThrough: Boolean, focusable: Boolean): WindowManager.LayoutParams {
        val touchFlags = when {
            touchThrough ->
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
            !focusable ->
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                    WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
            else ->
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
        }
        return WindowManager.LayoutParams(
            next.width.coerceAtLeast(1),
            next.height.coerceAtLeast(1),
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            touchFlags or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            x = next.left
            y = next.top
            // Default fit insets shrink this window inside the bars. Discord draws past them.
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        }
    }

    private fun coverFrame(next: PaneRect): PaneRect {
        if (slot?.copy?.origin == "RecentsCard") return next
        val metrics = windowManager.currentWindowMetrics.bounds
        val screen = PaneRect(metrics.left, metrics.top, metrics.right, metrics.bottom)
        if (screen.width <= 0 || screen.height <= 0) return next
        // BlockOverlay expands a lone foreground app to the display before this runs.
        // Snap that rect to the window metrics. A split or PiP rect stays as given.
        if (next.width >= screen.width && next.height >= screen.height) return screen
        return next
    }

    private fun parentParams(next: PaneRect): FrameLayout.LayoutParams =
        FrameLayout.LayoutParams(next.width.coerceAtLeast(1), next.height.coerceAtLeast(1)).apply {
            leftMargin = next.left
            topMargin = next.top
        }

    private fun insetParams(topDp: Float): LinearLayout.LayoutParams =
        LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(topDp) }

    private fun roundedBox(fill: Int, stroke: Int, radiusDp: Float): GradientDrawable =
        GradientDrawable().apply {
            setColor(fill)
            cornerRadius = density * radiusDp
            if (stroke != 0) {
                setStroke(dp(1f).coerceAtLeast(1), stroke)
            }
        }

    private fun accentNoteBox(label: String, body: TextView, bar: View): LinearLayout {
        bar.layoutParams = LinearLayout.LayoutParams(dp(3f), LinearLayout.LayoutParams.MATCH_PARENT).apply {
            marginEnd = dp(11f)
            topMargin = dp(2f)
            bottomMargin = dp(2f)
        }
        val title = TextView(service).apply {
            text = label
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 10.5f)
            setTextColor(BlockLook.FAINT)
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
            letterSpacing = 0.09f
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(3f) }
        }
        val textColumn = LinearLayout(service).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            addView(title)
            addView(body)
        }
        return LinearLayout(service).apply {
            orientation = LinearLayout.HORIZONTAL
            background = roundedBox(BlockLook.INSET, BlockLook.LINE, 14f)
            setPadding(dp(10f), dp(11f), dp(14f), dp(11f))
            visibility = View.GONE
            layoutParams = insetParams(topDp = 12f)
            addView(bar)
            addView(textColumn)
        }
    }

    private fun buttonBackground(primary: Boolean): StateListDrawable {
        val normal = if (primary) {
            roundedBox(BlockLook.ACCENT, 0, 14f)
        } else {
            roundedBox(BlockLook.SURFACE_HIGH, BlockLook.LINE_STRONG, 14f)
        }
        val pressed = if (primary) {
            roundedBox(BlockLook.ACCENT_PRESSED, 0, 14f)
        } else {
            roundedBox(BlockLook.SURFACE_HIGH_PRESSED, BlockLook.LINE_STRONG, 14f)
        }
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), pressed)
            addState(IntArray(0), normal)
        }
    }

    private fun action(label: String, primary: Boolean, click: (CoverSlot) -> Unit): Button {
        return Button(service).apply {
            text = label
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
            setTextColor(if (primary) BlockLook.ON_ACCENT else BlockLook.BODY)
            background = buttonBackground(primary)
            stateListAnimator = null
            minHeight = dp(48f)
            minimumHeight = dp(48f)
            setPadding(dp(18f), dp(12f), dp(18f), dp(12f))
            visibility = View.GONE
            setOnClickListener {
                val current = slot ?: return@setOnClickListener
                onTarget(current.packageName, current.activityClass)
                click(current)
            }
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ).apply { topMargin = dp(10f) }
        }
    }

    private companion object {
        const val TAG = "LockinEnforcer"
    }
}
