package dev.lockin.v2.harness

import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Decodes a film into bitmaps the screenshot can see.
 * Frames run until the file ends. There is no short cap.
 */
internal class FilmPlayback(
    private val stopped: AtomicBoolean,
    private val show: (Bitmap) -> Boolean,
) {
    fun play(path: String): Boolean {
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(path)
            val duration = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull() ?: 0L
            val (width, height) = fittedSize(retriever)
            if (duration > 0L) {
                playFor(retriever, duration, width, height)
            } else {
                playUntilFramesStop(retriever, width, height)
            }
            return posted
        } catch (error: Exception) {
            if (!posted) throw error
            return true
        } finally {
            runCatching { retriever.release() }
        }
    }

    private var posted = false

    private fun playFor(
        retriever: MediaMetadataRetriever,
        durationMs: Long,
        width: Int,
        height: Int,
    ) {
        val first = firstContentTime(retriever, durationMs, width, height)
        val times = ShownFrame.sampleTimes(durationMs, ShownFrame.INTERVAL_MS, first)
        for (index in times.indices) {
            if (stopped.get()) return
            val time = times[index]
            val frame = frameAt(retriever, time, width, height)
            val gap = if (index + 1 < times.size) times[index + 1] - time else durationMs - time
            if (frame != null) showContent(frame)
            if (gap > 0 && !sleep(gap)) return
        }
    }

    /** No duration in the file. Step until a timestamp has no frame. */
    private fun playUntilFramesStop(
        retriever: MediaMetadataRetriever,
        width: Int,
        height: Int,
    ) {
        var time = 0L
        while (!stopped.get()) {
            val frame = frameAt(retriever, time, width, height) ?: return
            if (showContent(frame)) {
                if (!sleep(ShownFrame.INTERVAL_MS)) return
                time += ShownFrame.INTERVAL_MS
                continue
            }
            if (!posted && time + ShownFrame.LEAD_STEP_MS < ShownFrame.INTERVAL_MS) {
                time += ShownFrame.LEAD_STEP_MS
                continue
            }
            if (!sleep(ShownFrame.INTERVAL_MS)) return
            time += ShownFrame.INTERVAL_MS
        }
    }

    private fun showContent(frame: Bitmap): Boolean {
        try {
            if (!ShownFrame.isContent(pixels(frame))) return false
            if (!show(frame)) return false
            posted = true
            return true
        } finally {
            frame.recycle()
        }
    }

    private fun firstContentTime(
        retriever: MediaMetadataRetriever,
        durationMs: Long,
        width: Int,
        height: Int,
    ): Long {
        var time = 0L
        val limit = minOf(durationMs, ShownFrame.INTERVAL_MS)
        while (time < limit && !stopped.get()) {
            val frame = frameAt(retriever, time, width, height) ?: return 0L
            val content = try {
                ShownFrame.isContent(pixels(frame))
            } finally {
                frame.recycle()
            }
            if (content) return time
            time += ShownFrame.LEAD_STEP_MS
        }
        return 0L
    }

    private fun fittedSize(retriever: MediaMetadataRetriever): Pair<Int, Int> {
        val width = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
            ?.toIntOrNull() ?: 0
        val height = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
            ?.toIntOrNull() ?: 0
        val fitted = ShownFrame.fitted(width, height)
        if (fitted.first == 0 || fitted.second == 0) return 0 to 0
        return fitted
    }

    private fun frameAt(
        retriever: MediaMetadataRetriever,
        timeMs: Long,
        width: Int,
        height: Int,
    ): Bitmap? {
        val timeUs = timeMs * 1_000L
        val raw = if (width > 0 && height > 0) {
            retriever.getScaledFrameAtTime(
                timeUs,
                MediaMetadataRetriever.OPTION_CLOSEST,
                width,
                height,
            ) ?: retriever.getFrameAtTime(timeUs, MediaMetadataRetriever.OPTION_CLOSEST)
        } else {
            retriever.getFrameAtTime(timeUs, MediaMetadataRetriever.OPTION_CLOSEST)
        } ?: return null
        return argb(raw)
    }

    private fun argb(raw: Bitmap): Bitmap {
        val (width, height) = ShownFrame.fitted(raw.width, raw.height)
        val scaled = if (width == raw.width && height == raw.height) {
            raw
        } else {
            Bitmap.createScaledBitmap(raw, width, height, true)
        }
        val out = if (scaled.config == Bitmap.Config.ARGB_8888) {
            scaled
        } else {
            scaled.copy(Bitmap.Config.ARGB_8888, false) ?: scaled
        }
        if (scaled !== raw && scaled !== out) scaled.recycle()
        if (out !== raw) raw.recycle()
        return out
    }

    private fun pixels(bitmap: Bitmap): IntArray {
        val out = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(out, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        return out
    }

    private fun sleep(ms: Long): Boolean {
        if (stopped.get()) return false
        if (ms <= 0L) return true
        try {
            Thread.sleep(ms)
        } catch (_: InterruptedException) {
            return false
        }
        return !stopped.get()
    }
}
