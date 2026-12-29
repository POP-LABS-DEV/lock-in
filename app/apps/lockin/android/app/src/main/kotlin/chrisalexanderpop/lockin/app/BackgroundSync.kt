package chrisalexanderpop.lockin.app

import android.content.Context
import android.util.Log
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.FlutterEngineCache
import io.flutter.embedding.engine.dart.DartExecutor

internal const val LOCKIN_ENGINE_ID = "lockin.main"

private const val TAG = "lockin"

/**
 * Starts the Flutter engine for the life of this process.
 *
 * Leaving the app destroys the activity. The VPN service and the accessibility
 * service keep the process up, and this engine keeps the minute sync and the
 * relay watch running inside it.
 */
internal fun warmLockinEngine(context: Context) {
    if (FlutterEngineCache.getInstance().get(LOCKIN_ENGINE_ID) != null) return
    try {
        val engine = FlutterEngine(context)
        attachSecretsChannel(engine)
        engine.dartExecutor.executeDartEntrypoint(
            DartExecutor.DartEntrypoint.createDefault(),
        )
        FlutterEngineCache.getInstance().put(LOCKIN_ENGINE_ID, engine)
    } catch (error: Exception) {
        Log.e(TAG, "background sync engine did not start", error)
    }
}

/** The cached engine id, or null when this process has not started one. */
internal fun lockinEngineId(): String? {
    val cached = FlutterEngineCache.getInstance().get(LOCKIN_ENGINE_ID)
    return if (cached != null) LOCKIN_ENGINE_ID else null
}
