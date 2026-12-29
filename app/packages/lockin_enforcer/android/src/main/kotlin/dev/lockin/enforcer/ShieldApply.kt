package dev.lockin.enforcer

import android.content.Context

/** The app applies device-owner shields when protection turns on. */
fun interface ShieldApply {
    fun apply(context: Context)
}

object ShieldHooks {
    var apply: ShieldApply? = null
}
