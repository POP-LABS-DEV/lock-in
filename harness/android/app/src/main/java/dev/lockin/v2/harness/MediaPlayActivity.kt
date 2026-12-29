package dev.lockin.v2.harness

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.PorterDuff
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.ViewGroup
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.ImageView
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Plays one guest file when DocumentsUI does not.
 * Stills, animated images, and video are drawn into an ImageView.
 * A surface is not in the emulator screenshot. The path is not written to the log.
 */
class MediaPlayActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private val stopped = AtomicBoolean(false)
    private var picture: ImageView? = null
    private var animated: AnimatedImageDrawable? = null
    private var announced = false

    private val giveUp = Runnable {
        if (stopped.get() || announced) return@Runnable
        Log.i(TAG, "LOCKIN_MEDIA event=error")
        finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val path = intent.getStringExtra(EXTRA_PATH)
        if (path.isNullOrEmpty()) {
            finish()
            return
        }
        val scroller = FrameLayout(this)
        // Pure black is the secure-window signal, so an empty frame must not be black.
        scroller.setBackgroundColor(Color.DKGRAY)
        val statusId = resources.getIdentifier("status_bar_height", "dimen", "android")
        val top = if (statusId > 0) resources.getDimensionPixelSize(statusId) else 0
        scroller.setPadding(0, top, 0, 0)
        setContentView(scroller)
        if (intent.getStringExtra(EXTRA_KIND) == KIND_VIDEO) {
            startVideo(scroller, path)
        } else {
            startImage(scroller, path)
        }
    }

    override fun onDestroy() {
        stopped.set(true)
        animated?.stop()
        handler.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    private fun startImage(scroller: FrameLayout, path: String) {
        Log.i(TAG, "LOCKIN_MEDIA event=decoding kind=image")
        handler.postDelayed(giveUp, GIVE_UP_MS)
        Thread({
            val drawable = decodeDrawable(path) ?: return@Thread
            if (drawable is AnimatedImageDrawable) {
                handler.post {
                    if (!stopped.get()) playAnimation(scroller, drawable)
                }
                return@Thread
            }
            val bitmap = render(drawable)
            if (bitmap == null || !ShownFrame.isContent(pixels(bitmap))) {
                bitmap?.recycle()
                handler.post { if (!stopped.get()) fail() }
                return@Thread
            }
            handler.post {
                if (stopped.get()) return@post
                mount(scroller, bitmap, asPlayer = false)
                bitmap.recycle()
                if (picture != null) markShown() else fail()
            }
        }, "lockin-frame").start()
    }

    private fun startVideo(scroller: FrameLayout, path: String) {
        Log.i(TAG, "LOCKIN_MEDIA event=started")
        Thread({
            try {
                val posted = FilmPlayback(stopped) { frame ->
                    val mounted = awaitMount(scroller, frame, asPlayer = true)
                    if (mounted) markShown("video")
                    mounted
                }.play(path)
                finishPlayback(posted)
            } catch (error: Exception) {
                logFailure(path, error)
                handler.post { if (!stopped.get()) finish() }
            }
        }, "lockin-frame").start()
    }

    private fun playAnimation(scroller: FrameLayout, drawable: AnimatedImageDrawable) {
        val width = drawable.intrinsicWidth
        val height = drawable.intrinsicHeight
        if (width <= 0 || height <= 0) {
            fail()
            return
        }
        drawable.repeatCount = AnimatedImageDrawable.REPEAT_INFINITE
        drawable.setBounds(0, 0, width, height)
        val view = PlayerView(this)
        view.scaleType = ImageView.ScaleType.FIT_CENTER
        view.setImageDrawable(drawable)
        val params = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.MATCH_PARENT,
        )
        params.gravity = Gravity.CENTER
        scroller.addView(view, params)
        picture = view
        animated = drawable
        try {
            drawable.start()
        } catch (error: Exception) {
            if (!announced) {
                Log.i(TAG, "LOCKIN_MEDIA event=error reason=${error.javaClass.simpleName}")
                handler.removeCallbacks(giveUp)
                finish()
            }
            return
        }
        awaitContent(drawable, width, height)
    }

    /** The view keeps animating. This only waits until a real frame is up. */
    private fun awaitContent(drawable: AnimatedImageDrawable, width: Int, height: Int) {
        val working = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(working)
        val started = android.os.SystemClock.uptimeMillis()
        val tick = object : Runnable {
            override fun run() {
                if (stopped.get() || announced) {
                    working.recycle()
                    return
                }
                if (android.os.SystemClock.uptimeMillis() - started > GIVE_UP_MS) {
                    working.recycle()
                    fail()
                    return
                }
                canvas.drawColor(Color.TRANSPARENT, PorterDuff.Mode.CLEAR)
                drawable.setBounds(0, 0, width, height)
                drawable.draw(canvas)
                if (ShownFrame.isContent(pixels(working))) {
                    working.recycle()
                    markShown()
                    return
                }
                handler.postDelayed(this, 200)
            }
        }
        handler.post(tick)
    }

    private fun awaitMount(scroller: FrameLayout, source: Bitmap, asPlayer: Boolean): Boolean {
        if (stopped.get()) return false
        val done = CountDownLatch(1)
        val ok = AtomicBoolean(false)
        handler.post {
            try {
                if (!stopped.get()) {
                    mount(scroller, source, asPlayer)
                    ok.set(picture != null)
                }
            } finally {
                done.countDown()
            }
        }
        if (!done.await(2, TimeUnit.SECONDS)) return false
        return ok.get() && !stopped.get()
    }

    private fun mount(scroller: FrameLayout, source: Bitmap, asPlayer: Boolean) {
        val copy = source.copy(Bitmap.Config.ARGB_8888, false) ?: return
        val view = picture
        if (view == null) {
            val created: ImageView = if (asPlayer) PlayerView(this) else ImageView(this)
            created.scaleType = ImageView.ScaleType.FIT_CENTER
            created.setImageBitmap(copy)
            val params = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
            params.gravity = Gravity.CENTER
            scroller.addView(created, params)
            picture = created
            return
        }
        view.setImageBitmap(copy)
    }

    private fun markShown(kind: String = "image") {
        if (announced) return
        announced = true
        handler.removeCallbacks(giveUp)
        Log.i(TAG, "LOCKIN_MEDIA event=shown kind=$kind")
    }

    private fun finishPlayback(posted: Boolean) {
        handler.post {
            if (stopped.get()) return@post
            if (posted) {
                Log.i(TAG, "LOCKIN_MEDIA event=ended")
            } else {
                Log.i(TAG, "LOCKIN_MEDIA event=error")
            }
            finish()
        }
    }

    private fun fail() {
        handler.removeCallbacks(giveUp)
        Log.i(TAG, "LOCKIN_MEDIA event=error")
        finish()
    }

    private fun decodeDrawable(path: String): Drawable? {
        return try {
            val source = ImageDecoder.createSource(File(path))
            ImageDecoder.decodeDrawable(source) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val (width, height) = ShownFrame.fitted(info.size.width, info.size.height)
                if (width > 0 && height > 0 && (width != info.size.width || height != info.size.height)) {
                    decoder.setTargetSize(width, height)
                }
            }
        } catch (error: Exception) {
            logFailure(path, error)
            handler.post {
                if (!stopped.get()) {
                    handler.removeCallbacks(giveUp)
                    finish()
                }
            }
            null
        }
    }

    private fun render(drawable: Drawable): Bitmap? {
        val width = drawable.intrinsicWidth
        val height = drawable.intrinsicHeight
        if (width <= 0 || height <= 0) return null
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        drawable.setBounds(0, 0, width, height)
        drawable.draw(canvas)
        return bitmap
    }

    private fun pixels(bitmap: Bitmap): IntArray {
        val out = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(out, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        return out
    }

    private fun logFailure(path: String, error: Exception) {
        val length = runCatching { File(path).length() }.getOrDefault(-1L)
        Log.i(TAG, "LOCKIN_MEDIA event=error bytes=$length reason=${error.javaClass.simpleName}")
    }

    private companion object {
        const val TAG = "LockinMedia"
        const val EXTRA_PATH = "path"
        const val EXTRA_KIND = "kind"
        const val KIND_VIDEO = "video"
        const val GIVE_UP_MS = 20_000L
    }
}
