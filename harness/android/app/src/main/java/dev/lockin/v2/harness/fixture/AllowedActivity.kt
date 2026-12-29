package dev.lockin.v2.harness.fixture

import android.app.Activity
import android.os.Bundle
import android.widget.TextView

/** A window the activity-class scenario expects to stay open. */
class AllowedActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(TextView(this).apply { text = "allowed activity" })
    }
}
