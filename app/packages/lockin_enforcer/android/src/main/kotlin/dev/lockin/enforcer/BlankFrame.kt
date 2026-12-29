package dev.lockin.enforcer

/**
 * A screenshot that is not a picture yet. All zeros is a secure window or a
 * black splash. A field of #444444 is the harness page behind a frame that
 * is not up. A dark picture is not that page, and it is scored.
 */
internal object BlankFrame {
    private const val PAGE = 0x44
    private const val PAGE_SLOP = 12
    private const val BLACK_MAX = 16

    fun isBlank(rgba: ByteArray, width: Int, height: Int): Boolean {
        if (width <= 0 || height <= 0) return true
        val pixels = width.toLong() * height.toLong()
        if (pixels > Int.MAX_VALUE / 4) return true
        if (rgba.size != (pixels * 4).toInt()) return true
        var index = 0
        var colored = false
        var page = 0
        while (index + 2 < rgba.size) {
            val red = rgba[index].toInt() and 0xff
            val green = rgba[index + 1].toInt() and 0xff
            val blue = rgba[index + 2].toInt() and 0xff
            if (red != 0 || green != 0 || blue != 0) colored = true
            if (nearPage(red, green, blue)) page++
            index += 4
        }
        if (!colored) return true
        val total = rgba.size / 4
        return page.toLong() * 10 >= total.toLong() * 9
    }

    /** True when at least [ratio] of pixels are near-black (browser native shot failed). */
    fun mostlyBlack(rgba: ByteArray, width: Int, height: Int, ratio: Double = 0.9): Boolean {
        if (width <= 0 || height <= 0) return true
        val pixels = width.toLong() * height.toLong()
        if (pixels > Int.MAX_VALUE / 4) return true
        if (rgba.size != (pixels * 4).toInt()) return true
        var index = 0
        var black = 0L
        val total = pixels
        while (index + 2 < rgba.size) {
            val red = rgba[index].toInt() and 0xff
            val green = rgba[index + 1].toInt() and 0xff
            val blue = rgba[index + 2].toInt() and 0xff
            if (red <= BLACK_MAX && green <= BLACK_MAX && blue <= BLACK_MAX) black++
            index += 4
        }
        return black.toDouble() >= total.toDouble() * ratio
    }

    /** The harness backdrop is #444444. A pixel near that gray, and only that gray, is the page. */
    private fun nearPage(red: Int, green: Int, blue: Int): Boolean {
        return kotlin.math.abs(red - PAGE) <= PAGE_SLOP &&
            kotlin.math.abs(green - PAGE) <= PAGE_SLOP &&
            kotlin.math.abs(blue - PAGE) <= PAGE_SLOP
    }
}
