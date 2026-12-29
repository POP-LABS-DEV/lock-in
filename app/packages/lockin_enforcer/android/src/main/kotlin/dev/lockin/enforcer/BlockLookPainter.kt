package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.graphics.Bitmap
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.text.format.DateFormat
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.TextView
import dev.lockin.proto.settings.v1.BlockScreenAppearance
import dev.lockin.proto.sync.v1.PolicyBundle
import java.util.Date

/**
 * Paints one cover: fill, photo cycle, and the optional clock, message, stats, and source lines.
 * The face still owns the sentence, the intention, and the buttons.
 */
internal class BlockLookPainter(
    private val service: AccessibilityService,
    private val main: Handler,
    private val root: FrameLayout,
    private val image: ImageView,
    private val clock: TextView,
    private val message: TextView,
    private val stats: TextView,
    private val source: TextView,
    private val photoScrim: View? = null,
    private val messageContainer: View? = null,
    private val statsContainer: View? = null,
    private val sourceContainer: View? = null,
) {
    private val album = BlockAlbum(
        main = main,
        decode = { id -> decodeBlockImage(service, id) },
        onFrame = ::swap,
        onCleared = ::clearBitmap,
    )
    private var cachedBundleBytes = ByteArray(0)
    private var cachedParsed: Parsed? = null
    private var cachedSettings = ByteArray(0)
    private var paintedOnce = false
    private var bitmap: Bitmap? = null
    private var clockOn = false
    private var factGen = 0
    private var statsKey = ""
    private val clockTick = object : Runnable {
        override fun run() {
            if (!clockOn || root.visibility != View.VISIBLE) return
            clock.text = DateFormat.getTimeFormat(service).format(Date())
            main.postDelayed(this, 30_000L)
        }
    }

    fun onShow(copy: BlockCopy) {
        val parsed = read()
        val appearance = parsed.appearance
        if (!paintedOnce || !parsed.settings.contentEquals(cachedSettings)) {
            paintedOnce = true
            cachedSettings = parsed.settings
            paint(BlockLook.resolve(appearance))
        }
        bindCopy(copy, appearance, parsed)
        val fill = BlockLook.resolve(appearance)
        if (fill is BlockFill.Image) {
            val photos = BlockLook.album(appearance)
            album.play(photos.ids.ifEmpty { listOf(fill.id) }, photos.everyMs)
        } else {
            album.stop()
        }
    }

    fun stop() {
        clockOn = false
        main.removeCallbacks(clockTick)
        factGen += 1
        statsKey = ""
        album.stop()
        clearBitmap()
        cachedSettings = ByteArray(0)
        paintedOnce = false
    }

    private fun bindCopy(copy: BlockCopy, appearance: BlockScreenAppearance, parsed: Parsed) {
        val written = appearance.message
        message.text = written
        val msgVis = if (written.isBlank()) View.GONE else View.VISIBLE
        message.visibility = msgVis
        messageContainer?.visibility = msgVis
        showClock(appearance.showClock)
        if (appearance.showSource) {
            source.text = BlockFacts.sourceLine(
                parsed.titles,
                copy.flowId,
                copy.contributing,
                copy.origin,
                copy.appId,
            )
            source.visibility = View.VISIBLE
            sourceContainer?.visibility = View.VISIBLE
        } else {
            source.text = ""
            source.visibility = View.GONE
            sourceContainer?.visibility = View.GONE
        }
        bindStats(copy, appearance, parsed.dayStarts)
    }

    private fun bindStats(copy: BlockCopy, appearance: BlockScreenAppearance, dayStarts: Int) {
        if (!appearance.showStats) {
            factGen += 1
            statsKey = ""
            stats.text = ""
            stats.visibility = View.GONE
            statsContainer?.visibility = View.GONE
            return
        }
        val key = "${copy.flowId}|${copy.appId}|$dayStarts"
        if (key == statsKey && stats.text.isNotEmpty()) return
        statsKey = key
        val gen = ++factGen
        val now = trustedNow()
        val offset = SensorWatch.offsetMinutes()
        Thread({
            val line = try {
                val log = ActivityLogFile.read(deviceFiles(service))
                BlockFacts.statsLine(log, copy.flowId, copy.appId, now, offset, dayStarts)
            } catch (_: Exception) {
                ""
            }
            main.post {
                if (gen != factGen) return@post
                stats.text = line
                val vis = if (line.isBlank()) View.GONE else View.VISIBLE
                stats.visibility = vis
                statsContainer?.visibility = vis
            }
        }, "lockin-block-facts").apply { isDaemon = true }.start()
    }

    private fun showClock(on: Boolean) {
        clockOn = on
        main.removeCallbacks(clockTick)
        if (!on) {
            clock.visibility = View.GONE
            return
        }
        clock.visibility = View.VISIBLE
        clock.text = DateFormat.getTimeFormat(service).format(Date())
        main.postDelayed(clockTick, 30_000L)
    }

    private fun paint(fill: BlockFill) {
        when (fill) {
            BlockFill.Default -> {
                album.stop()
                clearBitmap()
                root.setBackgroundColor(BlockLook.FILL)
            }
            is BlockFill.Solid -> {
                album.stop()
                clearBitmap()
                root.setBackgroundColor(BlockLook.opaque(fill.color))
            }
            is BlockFill.Gradient -> {
                album.stop()
                clearBitmap()
                root.background = GradientDrawable(
                    GradientDrawable.Orientation.TOP_BOTTOM,
                    fill.colors.map(BlockLook::opaque).toIntArray(),
                )
            }
            is BlockFill.Image -> root.setBackgroundColor(BlockLook.FILL)
        }
    }

    private fun swap(next: Bitmap) {
        val previous = bitmap
        bitmap = next
        image.setImageBitmap(next)
        image.visibility = View.VISIBLE
        photoScrim?.visibility = View.VISIBLE
        root.setBackgroundColor(BlockLook.FILL)
        if (previous != null && previous !== next && !previous.isRecycled) previous.recycle()
    }

    private fun clearBitmap() {
        val previous = bitmap
        bitmap = null
        image.setImageDrawable(null)
        image.visibility = View.GONE
        photoScrim?.visibility = View.GONE
        if (previous != null && !previous.isRecycled) previous.recycle()
    }

    private fun read(): Parsed {
        return try {
            val bytes = PolicyBundleFile.read(service)
            val existing = cachedParsed
            if (existing != null && (bytes === cachedBundleBytes || bytes.contentEquals(cachedBundleBytes))) {
                return existing
            }
            val bundle = PolicyBundle.parseFrom(bytes)
            val settings = if (bundle.hasSettings()) bundle.settings else null
            val appearance = if (settings != null && settings.hasBlockScreen()) {
                settings.blockScreen
            } else {
                BlockScreenAppearance.getDefaultInstance()
            }
            val titles = bundle.flowsList.associate { flow -> flow.id to flow.title }
            Parsed(
                settings?.toByteArray() ?: ByteArray(0),
                appearance,
                titles,
                settings?.dayStartsMinute ?: 0,
            ).also {
                cachedBundleBytes = bytes
                cachedParsed = it
            }
        } catch (_: Exception) {
            Parsed(ByteArray(0), BlockScreenAppearance.getDefaultInstance(), emptyMap(), 0)
        }
    }

    private fun trustedNow(): Long {
        val trusted = SensorWatch.trustedUnixMs()
        return if (SensorWatch.dateTimeLocked() && trusted != 0L) trusted else System.currentTimeMillis()
    }

    private data class Parsed(
        val settings: ByteArray,
        val appearance: BlockScreenAppearance,
        val titles: Map<String, String>,
        val dayStarts: Int,
    )
}
