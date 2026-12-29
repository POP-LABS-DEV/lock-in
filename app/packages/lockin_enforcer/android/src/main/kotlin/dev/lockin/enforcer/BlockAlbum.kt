package dev.lockin.enforcer

import android.graphics.Bitmap
import android.os.Handler
import kotlin.random.Random

/**
 * Picks the next album index at random, skipping [current] and up to the last
 * three shown. When that empties the pool (tiny albums), anything except
 * [current] is fair game.
 */
internal fun nextAlbumIndex(
    count: Int,
    current: Int,
    recent: List<Int>,
    roll: (until: Int) -> Int,
): Int {
    if (count <= 1) return 0
    val avoid = recent.takeLast(3).toSet()
    var pool = (0 until count).filter { it != current && it !in avoid }
    if (pool.isEmpty()) pool = (0 until count).filter { it != current }
    if (pool.isEmpty()) return current
    return pool[roll(pool.size)]
}

/**
 * Walks a photo set on the main handler. A new [play] with the same ids keeps the frame.
 * [stop] drops an in-flight decode. Advances pick at random, avoiding the last three shown.
 */
internal class BlockAlbum(
    private val main: Handler,
    private val decode: (String) -> Bitmap?,
    private val onFrame: (Bitmap) -> Unit,
    private val onCleared: () -> Unit,
    private val random: Random = Random.Default,
) {
    private var generation = 0
    private var ids: List<String> = emptyList()
    private var index = 0
    private var everyMs = 0L
    private val recent = ArrayDeque<Int>()
    private val advance = Runnable {
        if (ids.size < 2) return@Runnable
        val next = nextAlbumIndex(ids.size, index, recent.toList()) { until ->
            random.nextInt(until)
        }
        recent.addLast(index)
        while (recent.size > 3) recent.removeFirst()
        index = next
        decodeAt(index)
    }

    fun play(nextIds: List<String>, nextEveryMs: Long) {
        if (nextIds == ids && nextEveryMs == everyMs) return
        stop()
        ids = nextIds
        everyMs = nextEveryMs
        recent.clear()
        onCleared()
        if (nextIds.isEmpty()) return
        index = if (nextIds.size == 1) 0 else random.nextInt(nextIds.size)
        decodeAt(index)
    }

    fun stop() {
        generation += 1
        ids = emptyList()
        everyMs = 0L
        recent.clear()
        main.removeCallbacks(advance)
    }

    private fun decodeAt(at: Int) {
        val token = generation
        val id = ids.getOrNull(at) ?: return
        Thread({
            val decoded = decode(id)
            main.post {
                if (token != generation) {
                    decoded?.recycle()
                    return@post
                }
                if (decoded != null) onFrame(decoded)
                if (token == generation && everyMs > 0L && ids.size > 1) {
                    main.postDelayed(advance, everyMs)
                }
            }
        }, "lockin-block-look").apply { isDaemon = true }.start()
    }
}
