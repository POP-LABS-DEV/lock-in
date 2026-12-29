package dev.lockin.enforcer

import android.content.Context
import uniffi.lockin_ffi.cancelStoredDecommission as rustCancelStoredDecommission
import uniffi.lockin_ffi.decommissionEligibleAt as rustDecommissionEligibleAt
import uniffi.lockin_ffi.decommissionVerdict as rustDecommissionVerdict

fun decommissionVerdict(context: Context, nowUnixMs: Long): String =
    rustDecommissionVerdict(deviceFiles(context).absolutePath, nowUnixMs)

fun decommissionEligibleAt(context: Context): Long =
    rustDecommissionEligibleAt(deviceFiles(context).absolutePath)

fun clearStoredDecommission(context: Context) {
    rustCancelStoredDecommission(deviceFiles(context).absolutePath)
}
