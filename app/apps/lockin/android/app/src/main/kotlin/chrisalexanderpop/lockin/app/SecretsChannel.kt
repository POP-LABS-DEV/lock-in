package chrisalexanderpop.lockin.app

import android.os.Handler
import android.os.Looper
import chrisalexanderpop.lockin.app.vpn.KeystoreAead
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors

private const val SECRETS_CHANNEL = "chrisalexanderpop.lockin.app/secrets"

private val secretsExecutor = Executors.newSingleThreadExecutor { runnable ->
    Thread(runnable, "lockin-secrets").apply { isDaemon = true }
}

/**
 * Seals and opens the account key with the Android Keystore.
 *
 * The handler stays on the cached engine for the life of the process. Background
 * sync starts before an Activity exists, and leaving the app must not drop it.
 */
internal fun attachSecretsChannel(engine: FlutterEngine) {
    val main = Handler(Looper.getMainLooper())
    MethodChannel(engine.dartExecutor.binaryMessenger, SECRETS_CHANNEL)
        .setMethodCallHandler { call, result ->
            val bytes = call.arguments as? ByteArray
            if (bytes == null) {
                result.error("BAD_ARGS", "bytes required", null)
                return@setMethodCallHandler
            }
            secretsExecutor.execute {
                try {
                    val out = when (call.method) {
                        "seal" -> KeystoreAead.seal(bytes)
                        "open" -> KeystoreAead.open(bytes)
                        else -> {
                            main.post { result.notImplemented() }
                            return@execute
                        }
                    }
                    main.post { result.success(out) }
                } catch (err: Exception) {
                    main.post { result.error("SECRETS", err.message, null) }
                }
            }
        }
}
