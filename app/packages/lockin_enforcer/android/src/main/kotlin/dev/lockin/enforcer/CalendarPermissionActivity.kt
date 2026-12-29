package dev.lockin.enforcer

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat

/** Asks for calendar read and write, then refreshes the Actuals log. */
class CalendarPermissionActivity : ComponentActivity() {
    private val request = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        CalendarWatch.refresh(this)
        finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val needed = arrayOf(
            Manifest.permission.READ_CALENDAR,
            Manifest.permission.WRITE_CALENDAR,
        )
        val missing = needed.filter { permission ->
            ContextCompat.checkSelfPermission(this, permission) != PackageManager.PERMISSION_GRANTED
        }
        if (missing.isEmpty()) {
            CalendarWatch.refresh(this)
            finish()
            return
        }
        request.launch(missing.toTypedArray())
    }
}
