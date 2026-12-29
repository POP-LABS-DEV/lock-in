package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import java.io.File
import kotlin.math.asin
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Offline pack: one edge per line `lat1,lon1,lat2,lon2,limit_kmh`.
 * Live cache: in-memory cell key → limit. Fail open when unknown.
 */
internal class DrivingLimits(private val context: Context) {
    private var edges: List<LimitEdge> = emptyList()
    private var loadedPack: String = ""
    private val liveCache = HashMap<String, Int>()

    fun ensurePack(packId: String) {
        if (packId.isEmpty()) {
            edges = emptyList()
            loadedPack = ""
            return
        }
        if (packId == loadedPack) return
        val dir = File(deviceFiles(context), "driving-limits")
        val file = File(dir, "$packId.idx")
        if (!file.isFile) {
            runCatching {
                dir.mkdirs()
                context.assets.open("driving-limits/$packId.idx").use { input ->
                    file.outputStream().use { output -> input.copyTo(output) }
                }
            }.onFailure { Log.i(TAG, "no asset pack $packId") }
        }
        edges = if (file.isFile) {
            runCatching { parsePack(file.readText()) }.getOrElse {
                Log.w(TAG, "pack $packId unreadable", it)
                emptyList()
            }
        } else {
            emptyList()
        }
        loadedPack = packId
        Log.i(TAG, "pack $packId edges=${edges.size}")
    }

    fun offlineLimit(lat: Double, lon: Double, bearingDeg: Float?): Int? {
        if (edges.isEmpty()) return null
        var best: LimitEdge? = null
        var bestDist = Double.MAX_VALUE
        for (edge in edges) {
            val d = distanceToSegmentM(lat, lon, edge)
            if (d < bestDist) {
                bestDist = d
                best = edge
            }
        }
        val edge = best ?: return null
        if (bestDist > SNAP_M) return null
        if (bearingDeg != null && edge.hasBearing) {
            val delta = bearingDelta(bearingDeg, edge.bearingDeg)
            if (delta > 90f) return null
        }
        return edge.limitKmh
    }

    fun rememberLive(lat: Double, lon: Double, limitKmh: Int) {
        if (limitKmh <= 0) return
        liveCache[cellKey(lat, lon)] = limitKmh
    }

    fun liveCached(lat: Double, lon: Double): Int? = liveCache[cellKey(lat, lon)]

    fun clearLive() {
        liveCache.clear()
    }

    companion object {
        private const val TAG = "LockinDrivingLimits"
        private const val SNAP_M = 40.0

        internal fun parsePack(text: String): List<LimitEdge> {
            val out = ArrayList<LimitEdge>()
            for (raw in text.lineSequence()) {
                val line = raw.trim()
                if (line.isEmpty() || line.startsWith("#")) continue
                val parts = line.split(',')
                if (parts.size < 5) continue
                val lat1 = parts[0].toDoubleOrNull() ?: continue
                val lon1 = parts[1].toDoubleOrNull() ?: continue
                val lat2 = parts[2].toDoubleOrNull() ?: continue
                val lon2 = parts[3].toDoubleOrNull() ?: continue
                val limit = parts[4].toIntOrNull() ?: continue
                if (limit <= 0) continue
                out += LimitEdge(lat1, lon1, lat2, lon2, limit)
            }
            return out
        }

        internal fun cellKey(lat: Double, lon: Double): String {
            val rLat = (lat * 200).toInt() / 200.0
            val rLon = (lon * 200).toInt() / 200.0
            return "$rLat,$rLon"
        }

        private fun bearingDelta(a: Float, b: Float): Float {
            var d = kotlin.math.abs(a - b) % 360f
            if (d > 180f) d = 360f - d
            return d
        }

        private fun distanceToSegmentM(lat: Double, lon: Double, edge: LimitEdge): Double {
            val ab = haversineM(edge.lat1, edge.lon1, edge.lat2, edge.lon2)
            if (ab < 1.0) return haversineM(lat, lon, edge.lat1, edge.lon1)
            val ap = haversineM(edge.lat1, edge.lon1, lat, lon)
            val bp = haversineM(edge.lat2, edge.lon2, lat, lon)
            // Rough projection: clamp to endpoints via triangle.
            val t = ((ap * ap + ab * ab - bp * bp) / (2 * ab * ab)).coerceIn(0.0, 1.0)
            val latP = edge.lat1 + (edge.lat2 - edge.lat1) * t
            val lonP = edge.lon1 + (edge.lon2 - edge.lon1) * t
            return haversineM(lat, lon, latP, lonP)
        }

        private fun haversineM(lat1: Double, lon1: Double, lat2: Double, lon2: Double): Double {
            val r = 6_371_000.0
            val p1 = Math.toRadians(lat1)
            val p2 = Math.toRadians(lat2)
            val dLat = Math.toRadians(lat2 - lat1)
            val dLon = Math.toRadians(lon2 - lon1)
            val a = sin(dLat / 2) * sin(dLat / 2) +
                cos(p1) * cos(p2) * sin(dLon / 2) * sin(dLon / 2)
            return 2 * r * asin(min(1.0, sqrt(a)))
        }
    }
}

internal data class LimitEdge(
    val lat1: Double,
    val lon1: Double,
    val lat2: Double,
    val lon2: Double,
    val limitKmh: Int,
) {
    val bearingDeg: Float
        get() {
            val dLon = Math.toRadians(lon2 - lon1)
            val y = sin(dLon) * cos(Math.toRadians(lat2))
            val x = cos(Math.toRadians(lat1)) * sin(Math.toRadians(lat2)) -
                sin(Math.toRadians(lat1)) * cos(Math.toRadians(lat2)) * cos(dLon)
            var brng = Math.toDegrees(kotlin.math.atan2(y, x)).toFloat()
            if (brng < 0) brng += 360f
            return brng
        }

    val hasBearing: Boolean
        get() = haversineLen() >= 5.0

    private fun haversineLen(): Double {
        val r = 6_371_000.0
        val p1 = Math.toRadians(lat1)
        val p2 = Math.toRadians(lat2)
        val dLat = Math.toRadians(lat2 - lat1)
        val dLon = Math.toRadians(lon2 - lon1)
        val a = sin(dLat / 2) * sin(dLat / 2) +
            cos(p1) * cos(p2) * sin(dLon / 2) * sin(dLon / 2)
        return 2 * r * asin(min(1.0, sqrt(a)))
    }
}
