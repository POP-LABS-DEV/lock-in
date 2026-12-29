package chrisalexanderpop.lockin.app

import android.content.Intent
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine

/**
 * Standalone, one-and-done browser chooser for intercepted links.
 *
 * Runs in its own task affinity with `excludeFromRecents` and `noHistory`, boots the
 * `linkMain` Dart entrypoint (no app lock, no navigation into Lock-In), and finishes
 * immediately once the link is handed off or dismissed.
 */
class LinkChooserActivity : FlutterActivity() {
    private var deviceHost: DeviceHost? = null

    override fun getDartEntrypointFunctionName(): String = "linkMain"

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        val host = DeviceHost(this, messenger)
        deviceHost = host
        DeviceApi.setUp(messenger, host)
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        deviceHost?.close()
        deviceHost = null
        DeviceApi.setUp(flutterEngine.dartExecutor.binaryMessenger, null)
        super.cleanUpFlutterEngine(flutterEngine)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        finishAndRemoveTask()
    }
}
