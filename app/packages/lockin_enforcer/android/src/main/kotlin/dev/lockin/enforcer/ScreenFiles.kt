package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import uniffi.lockin_ffi.screenInstallModel

/**
 * Catalog and weights live in device-protected storage. Only the catalog ships in the APK.
 * The harness writes a fixture catalog. Production installs through [ScreenModels].
 */
internal object ScreenFiles {
    const val INT8 = "adult.int8.onnx"
    const val FP32 = "adult.fp32.onnx"

    fun root(context: Context): File =
        File(context.createDeviceProtectedStorageContext().filesDir, "screen")

    fun catalog(context: Context): File = File(root(context), "models.toml")

    fun weights(context: Context): File = File(root(context), "weights")

    fun fixture(context: Context): File = File(root(context), "fixture.toml")

    fun prepare(
        context: Context,
        mode: String,
        variant: String,
        adult: String,
        clip: String,
        text: String,
    ) {
        val weights = weights(context)
        weights.mkdirs()
        val int8 = "lockin-fixture-int8".toByteArray()
        val fp32 = "lockin-fixture-fp32".toByteArray()
        val int8File = File(weights, INT8)
        val fp32File = File(weights, FP32)
        int8File.writeBytes(int8)
        fp32File.writeBytes(fp32)
        val selected = if (variant == "fp32") "fp32" else "int8"
        catalog(context).writeText(catalogText(selected, sha256(int8), sha256(fp32)))
        val fixture = fixture(context)
        when (mode) {
            "missing" -> {
                int8File.delete()
                fp32File.delete()
                fixture.delete()
            }
            "tamper" -> {
                val flipped = int8.copyOf()
                flipped[0] = flipped[0].inc()
                int8File.writeBytes(flipped)
                fixture.delete()
            }
            else -> fixture.writeText(fixtureText(adult, clip, text))
        }
    }

    private fun catalogText(variant: String, int8: String, fp32: String): String = """
        variant = "$variant"

        [[model]]
        id = "adult"

        [[model.variants]]
        name = "int8"
        file = "$INT8"
        sha256 = "$int8"
        url = "file:$INT8"

        [[model.variants]]
        name = "fp32"
        file = "$FP32"
        sha256 = "$fp32"
        url = "file:$FP32"
    """.trimIndent() + "\n"

    private fun fixtureText(adult: String, clip: String, text: String): String =
        "adult = ${score(adult)}\nclip = ${score(clip)}\ntext = ${score(text)}\n"

    private fun score(raw: String): String {
        val text = raw.trim()
        return if (text.matches(SCORE)) text else "0.10"
    }

    private fun sha256(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        return digest.joinToString("") { byte -> "%02x".format(byte) }
    }

    private val SCORE = Regex("""0(\.\d{1,4})?|1(\.0{1,4})?""")
}

/**
 * Downloads one weight file, or writes [body] when the caller already has it.
 * Rust checks the sha256 and refuses a mismatch without replacing a good file.
 * HTTPS is fetched here. `file:` is read by Rust. Weights are not shipped in the APK.
 */
fun installScreenModel(
    context: Context,
    sourceUrl: String,
    body: ByteArray,
    sha256: ByteArray,
    fileName: String,
    root: File = ScreenFiles.weights(context),
): Boolean {
    if (!weightRelativeOk(fileName)) return false
    val dest = File(root, fileName)
    dest.parentFile?.mkdirs()
    val bytes = when {
        body.isNotEmpty() -> body
        sourceUrl.startsWith("https://") -> fetch(sourceUrl)
        else -> ByteArray(0)
    }
    if (bytes.size > MAX_WEIGHT) return false
    val status = screenInstallModel(sourceUrl, bytes, sha256, dest.absolutePath)
    return !status.watchDown
}

/** Write only to a private temporary file. [WeightStore] verifies it before publication. */
internal fun pullWeight(
    url: String,
    temp: File,
    open: (URL) -> HttpURLConnection = { link -> link.openConnection() as HttpURLConnection },
    onBytes: (Long, Long) -> Unit = { _, _ -> },
): Boolean {
    if (!url.startsWith("https://") || !temp.isFile || temp.length() != 0L) return false
    return try {
        streamHttps(url, temp, open, onBytes) && temp.length() > 0L
    } catch (error: IOException) {
        logWeightWarning("Weight download failed: ${error.javaClass.simpleName}")
        false
    }
}

internal fun copyCapped(
    input: InputStream,
    output: OutputStream,
    maxBytes: Long,
    onBytes: (Long, Long) -> Unit = { _, _ -> },
    expected: Long = -1,
): Boolean {
    val buf = ByteArray(64 * 1024)
    var total = 0L
    var reported = 0L
    while (true) {
        val n = input.read(buf)
        if (n < 0) {
            onBytes(total, expected)
            return true
        }
        if (total + n > maxBytes || (expected >= 0L && total + n > expected)) return false
        output.write(buf, 0, n)
        total += n
        if (total - reported >= 512 * 1024) {
            reported = total
            onBytes(total, expected)
        }
    }
}

/**
 * Opens an HTTPS connection on the active default route.
 *
 * When Lock-In's non-bypassable VPN is active, binding sockets directly to an
 * underlying physical network fails with EPERM; using the default route works
 * both with the VPN on and with the VPN off.
 */
internal fun weightConnection(@Suppress("UNUSED_PARAMETER") context: Context, url: URL): HttpURLConnection =
    url.openConnection() as HttpURLConnection

internal fun fetch(sourceUrl: String): ByteArray {
    val held = File.createTempFile("lockin-weight-", ".part")
    return try {
        if (!pullWeight(sourceUrl, held) || held.length() > MAX_WEIGHT) ByteArray(0)
        else held.readBytes()
    } finally {
        held.delete()
    }
}

private fun streamHttps(
    start: String,
    dest: File,
    open: (URL) -> HttpURLConnection,
    onBytes: (Long, Long) -> Unit,
): Boolean {
    var url = URL(start)
    var hops = 0
    while (true) {
        val connection = open(url)
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 20_000
        connection.readTimeout = 180_000
        connection.setRequestProperty("Accept-Encoding", "identity")
        connection.setRequestProperty("User-Agent", "Lock-In")
        try {
            val code = connection.responseCode
            if (code in 300..399) {
                if (hops >= REDIRECT_LIMIT) {
                    logWeightWarning("streamHttps redirect limit exceeded url=$url")
                    return false
                }
                val location = connection.getHeaderField("Location") ?: run {
                    logWeightWarning("streamHttps missing redirect Location code=$code url=$url")
                    return false
                }
                val next = URL(url, location)
                if (next.protocol != "https") {
                    logWeightWarning("streamHttps non-https redirect protocol=${next.protocol}")
                    return false
                }
                hops += 1
                url = next
                continue
            }
            if (code !in 200..299) {
                logWeightWarning("streamHttps http status=$code url=$url")
                return false
            }
            val length = connection.contentLengthLong
            if (length > MAX_DOWNLOAD) {
                logWeightWarning("streamHttps content length=$length exceeds max=$MAX_DOWNLOAD")
                return false
            }
            val copied = dest.outputStream().use { output ->
                connection.inputStream.use { input ->
                    copyCapped(input, output, MAX_DOWNLOAD, onBytes, length)
                }
            }
            if (!copied || (length >= 0 && dest.length() != length)) {
                logWeightWarning(
                    "streamHttps incomplete copied=$copied actual=${dest.length()} expected=$length url=$url",
                )
                dest.delete()
                return false
            }
            return true
        } finally {
            connection.disconnect()
        }
    }
}

private fun logWeightWarning(message: String) {
    try {
        Log.w(WEIGHT_LOG_TAG, message)
    } catch (_: RuntimeException) {
    }
}

private const val WEIGHT_LOG_TAG = "LockinWeights"

/** In-memory installs stay small. The adult download uses [pullWeight] and [MAX_DOWNLOAD]. */
internal const val MAX_WEIGHT = 64 * 1024 * 1024

/** fp32 Falcons is about 328MB. The cap is on disk, not the 256MB Java heap. */
internal const val MAX_DOWNLOAD = 768L * 1024 * 1024

private const val REDIRECT_LIMIT = 5

/** One directory segment is allowed. `..`, a leading slash, and backslashes are not. */
internal fun weightRelativeOk(fileName: String): Boolean {
    if (fileName.isEmpty() || fileName.startsWith('/') || fileName.startsWith('\\')) return false
    if (fileName.contains('\\') || fileName.contains("..")) return false
    val parts = fileName.split('/')
    if (parts.size > 2 || parts.any { it.isEmpty() || it == "." }) return false
    return true
}

/** Harness broadcast. Writes the fixture catalog the screen session opens. */
fun prepareScreenFixture(
    context: Context,
    mode: String,
    variant: String,
    adult: String,
    clip: String,
    text: String,
) {
    ScreenFiles.prepare(context, mode, variant, adult, clip, text)
}
