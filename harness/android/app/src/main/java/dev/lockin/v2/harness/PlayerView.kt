package dev.lockin.v2.harness

import android.content.Context
import android.view.View
import android.widget.ImageView

/**
 * The enforcer keeps sampling while a PlayerView is on screen.
 * This is an ImageView, so the bitmap is in the screenshot.
 * A plain image with no description is left out of the accessibility tree.
 */
class PlayerView(context: Context) : ImageView(context) {
    init {
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        contentDescription = "playing"
    }

    // ImageView reports its own class, which hides this view from the sampler.
    override fun getAccessibilityClassName(): CharSequence = javaClass.name
}
