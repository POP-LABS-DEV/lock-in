package dev.lockin.enforcer

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ColorSpace
import android.hardware.HardwareBuffer

/**
 * Copies a screenshot at its native size. The figure detector reads this buffer.
 * [preview] is the long-edge-224 copy saved as a JPEG. It is not the detector input.
 */
internal object FrameBuffer {
    /** Longest edge copied off the GPU. The detector never reads more than this. */
    const val CAPTURE_MAX_EDGE = 640

    data class Rgba(val bytes: ByteArray, val width: Int, val height: Int)

    fun observeSize(width: Int, height: Int): Pair<Int, Int> = width to height

    fun savedSize(width: Int, height: Int): Pair<Int, Int> = FrameScale.outputSize(width, height)

    /** Decodes an extension viewport JPEG into RGBA, optionally downscaling the long edge. */
    fun fromJpeg(jpeg: ByteArray, maxEdgePx: Int = CAPTURE_MAX_EDGE): Rgba? {
        if (jpeg.isEmpty()) return null
        val decoded = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size) ?: return null
        return try {
            val width = decoded.width
            val height = decoded.height
            if (width <= 0 || height <= 0) return null
            val longEdge = maxOf(width, height)
            val bitmap = if (maxEdgePx > 0 && longEdge > maxEdgePx) {
                val scale = maxEdgePx.toFloat() / longEdge.toFloat()
                val outW = (width * scale).toInt().coerceAtLeast(1)
                val outH = (height * scale).toInt().coerceAtLeast(1)
                Bitmap.createScaledBitmap(decoded, outW, outH, true)
            } else {
                decoded
            }
            try {
                val outW = bitmap.width
                val outH = bitmap.height
                val pixels = IntArray(outW * outH)
                bitmap.getPixels(pixels, 0, outW, 0, 0, outW, outH)
                Rgba(FrameScale.rgba(pixels), outW, outH)
            } finally {
                if (bitmap !== decoded) bitmap.recycle()
            }
        } finally {
            decoded.recycle()
        }
    }

    fun copy(buffer: HardwareBuffer, colorSpace: ColorSpace?): Rgba? {
        val space = colorSpace ?: ColorSpace.get(ColorSpace.Named.SRGB)
        val hardware = Bitmap.wrapHardwareBuffer(buffer, space) ?: return null
        // Drawing a hardware bitmap into a software canvas off the UI thread
        // comes back black, which is the same signal as a secure window.
        val software = try {
            hardware.copy(Bitmap.Config.ARGB_8888, false)
        } finally {
            hardware.recycle()
        } ?: return null
        val scaled = downscale(software, CAPTURE_MAX_EDGE)
        return try {
            val width = scaled.width
            val height = scaled.height
            if (width == 0 || height == 0) return null
            val pixels = IntArray(width * height)
            scaled.getPixels(pixels, 0, width, 0, 0, width, height)
            Rgba(FrameScale.rgba(pixels), width, height)
        } finally {
            if (scaled !== software) scaled.recycle()
            software.recycle()
        }
    }

    /** Shrinks the long edge to [maxEdge] before the pixels are read back. */
    private fun downscale(bitmap: Bitmap, maxEdge: Int): Bitmap {
        val longEdge = maxOf(bitmap.width, bitmap.height)
        if (maxEdge <= 0 || longEdge <= maxEdge) return bitmap
        val scale = maxEdge.toFloat() / longEdge.toFloat()
        val outWidth = (bitmap.width * scale).toInt().coerceAtLeast(1)
        val outHeight = (bitmap.height * scale).toInt().coerceAtLeast(1)
        return Bitmap.createScaledBitmap(bitmap, outWidth, outHeight, true)
    }

    /** The JPEG written beside a shot. Same long-edge rule as before this detector. */
    fun preview(rgba: ByteArray, width: Int, height: Int): Rgba? {
        if (width <= 0 || height <= 0 || rgba.size < width * height * 4) return null
        val (outWidth, outHeight) = savedSize(width, height)
        if (outWidth == width && outHeight == height) return Rgba(rgba, width, height)
        val count = width * height
        val pixels = IntArray(count)
        var offset = 0
        for (pixel in 0 until count) {
            val red = rgba[offset].toInt() and 0xff
            val green = rgba[offset + 1].toInt() and 0xff
            val blue = rgba[offset + 2].toInt() and 0xff
            val alpha = rgba[offset + 3].toInt() and 0xff
            pixels[pixel] = (alpha shl 24) or (red shl 16) or (green shl 8) or blue
            offset += 4
        }
        val bitmap = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
        val scaled = Bitmap.createScaledBitmap(bitmap, outWidth, outHeight, true)
        return try {
            if (scaled !== bitmap) bitmap.recycle()
            val out = IntArray(outWidth * outHeight)
            scaled.getPixels(out, 0, outWidth, 0, 0, outWidth, outHeight)
            Rgba(FrameScale.rgba(out), outWidth, outHeight)
        } finally {
            scaled.recycle()
        }
    }
}
