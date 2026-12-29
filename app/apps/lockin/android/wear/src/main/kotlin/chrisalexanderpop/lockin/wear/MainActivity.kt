package chrisalexanderpop.lockin.wear

import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.wear.compose.material.Button
import androidx.wear.compose.material.ButtonDefaults
import androidx.wear.compose.material.MaterialTheme
import androidx.wear.compose.material.Scaffold
import androidx.wear.compose.material.Text
import androidx.wear.compose.material.TimeText

/** Round-screen permission step. Live samples run after heart rate is allowed. */
class MainActivity : ComponentActivity() {
    private var allowed by mutableStateOf(false)

    private val ask = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        refresh()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        allowed = WearHr.permitted(this)
        if (allowed) WearHr.start(this)
        setContent {
            WearHome(
                allowed = allowed,
                bpm = WearHr.bpm,
                status = WearHr.status,
                onAllow = { requestAccess() },
            )
        }
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    private fun refresh() {
        allowed = WearHr.permitted(this)
        if (allowed) WearHr.start(this)
    }

    private fun bluetoothPermission(): List<String> {
        return if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.S) {
            listOf(android.Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            emptyList()
        }
    }

    private fun requestAccess() {
        val missing = (WearHr.runtimePermissions(this).toList() + bluetoothPermission())
            .filter { name -> checkSelfPermission(name) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) {
            WearHr.start(this)
            refresh()
        } else {
            ask.launch(missing.toTypedArray())
        }
    }
}

private val Background = Color(0xFF111214)
private val Accent = Color(0xFFE8C4A2)
private val AccentInk = Color(0xFF2B1F15)
private val Ink = Color(0xFFF2EEE8)
private val Muted = Color(0xFFA29D96)

@Composable
private fun WearHome(
    allowed: Boolean,
    bpm: Int?,
    status: String,
    onAllow: () -> Unit,
) {
    MaterialTheme {
        Scaffold(timeText = { TimeText() }) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Background)
                    .padding(horizontal = 22.dp, vertical = 28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Image(
                    painter = painterResource(R.drawable.ic_mark),
                    contentDescription = null,
                    modifier = Modifier.size(36.dp),
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = "Lock-In",
                    color = Ink,
                    style = MaterialTheme.typography.title3,
                )
                Spacer(Modifier.height(4.dp))
                if (allowed && bpm != null) {
                    Text(
                        text = bpm.toString(),
                        color = Accent,
                        style = MaterialTheme.typography.display2,
                    )
                }
                Text(
                    text = if (allowed) status else "Heart rate is off",
                    color = if (allowed) Accent else Muted,
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.body2,
                )
                Spacer(Modifier.height(10.dp))
                if (allowed) {
                    Text(
                        text = "For your heart-rate rule",
                        color = Muted,
                        textAlign = TextAlign.Center,
                        style = MaterialTheme.typography.caption2,
                    )
                } else {
                    Button(
                        onClick = onAllow,
                        colors = ButtonDefaults.primaryButtonColors(
                            backgroundColor = Accent,
                            contentColor = AccentInk,
                        ),
                    ) {
                        Text("Allow")
                    }
                }
            }
        }
    }
}
