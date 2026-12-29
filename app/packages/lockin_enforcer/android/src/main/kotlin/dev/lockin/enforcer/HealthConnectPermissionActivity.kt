package dev.lockin.enforcer

import android.graphics.Color
import android.os.Bundle
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContract
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.PermissionController

/** Asks for Health Connect reads, or explains them when the system opens the rationale. */
class HealthConnectPermissionActivity : ComponentActivity() {
    private val request = registerForActivityResult(permissionContract()) {
        HealthConnectWatch.refresh(this)
        finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val action = intent?.action
        if (action == RATIONALE || action == VIEW_USAGE) {
            note("Lock-In reads calories and workouts from Health Connect to enforce rules you write.")
            return
        }
        val caller = callingPackage
        val self = caller == null || caller == packageName ||
            callingActivity?.packageName == packageName
        if (action != REQUEST || !self) {
            finish()
            return
        }
        if (HealthConnectClient.getSdkStatus(this) != HealthConnectClient.SDK_AVAILABLE) {
            note("Health Connect is not available on this phone.")
            return
        }
        request.launch(HealthConnectWatch.permissions)
    }

    private fun note(text: String) {
        setContentView(
            TextView(this).apply {
                this.text = text
                setPadding(48, 48, 48, 48)
                setTextColor(Color.WHITE)
                setBackgroundColor(Color.BLACK)
                textSize = 18f
            },
        )
    }

    companion object {
        const val RATIONALE = "androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE"
        const val VIEW_USAGE = "android.intent.action.VIEW_PERMISSION_USAGE"
        const val REQUEST = "dev.lockin.enforcer.HEALTH_CONNECT_REQUEST"

        private fun permissionContract(): ActivityResultContract<Set<String>, Set<String>> {
            return PermissionController.createRequestPermissionResultContract()
        }
    }
}
