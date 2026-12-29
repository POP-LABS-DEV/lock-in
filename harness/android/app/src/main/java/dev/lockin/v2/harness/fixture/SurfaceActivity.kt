package dev.lockin.v2.harness.fixture

import android.app.Activity
import android.os.Bundle
import dev.lockin.v2.harness.R

/** A window whose view id is the tier-1 surface the scenario blocks. */
class SurfaceActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.surface_fixture)
    }
}
