package dev.lockin.v2.harness.fixture

import android.app.Activity
import android.os.Bundle
import android.widget.TextView

/** The activity class the activity-class scenario blocks. */
class BlockedActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(TextView(this).apply { text = "blocked activity" })
    }
}
