package dev.lockin.enforcer

import android.content.Context

/** The app arms the removal watch after a request. The request itself does not clear the owner. */
fun interface DecommissionArm {
    fun arm(context: Context)
}

object DecommissionHooks {
    var arm: DecommissionArm? = null
}
