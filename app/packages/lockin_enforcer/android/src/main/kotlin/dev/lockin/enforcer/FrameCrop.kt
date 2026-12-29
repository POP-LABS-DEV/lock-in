package dev.lockin.enforcer

/**
 * Cuts a display screenshot down to one window.
 * [bounds] are screen pixels. The shot may be a different size, so the rect is scaled.
 * A full-screen window, or a missing rect, returns null and the caller keeps the shot.
 */
internal object FrameCrop {
    fun crop(
        rgba: ByteArray,
        frameWidth: Int,
        frameHeight: Int,
        bounds: PaneRect?,
        screenWidth: Int,
        screenHeight: Int,
    ): FrameBuffer.Rgba? {
        if (bounds == null || screenWidth <= 0 || screenHeight <= 0) return null
        if (frameWidth <= 0 || frameHeight <= 0) return null
        if (rgba.size < frameWidth * frameHeight * 4) return null
        val left = scale(bounds.left, frameWidth, screenWidth).coerceIn(0, frameWidth)
        val top = scale(bounds.top, frameHeight, screenHeight).coerceIn(0, frameHeight)
        val right = scale(bounds.right, frameWidth, screenWidth).coerceIn(left, frameWidth)
        val bottom = scale(bounds.bottom, frameHeight, screenHeight).coerceIn(top, frameHeight)
        val width = right - left
        val height = bottom - top
        if (width <= 0 || height <= 0) return null
        if (width == frameWidth && height == frameHeight) return null
        val out = ByteArray(width * height * 4)
        var row = 0
        while (row < height) {
            val src = ((top + row) * frameWidth + left) * 4
            val dst = row * width * 4
            System.arraycopy(rgba, src, out, dst, width * 4)
            row += 1
        }
        return FrameBuffer.Rgba(out, width, height)
    }

    private fun scale(screenPx: Int, frame: Int, screen: Int): Int =
        (screenPx.toLong() * frame / screen).toInt()
}
