package dev.lockin.v2.harness

import android.os.SystemClock

private const val ACTION = "dev.lockin.v2.harness.PROBE_INSTALL"
private const val TAG = "LockinInstallProbe"

fun resetInstallProbe(): String = broadcast("reset", "", "op=reset")

fun installProbe(appId: String, at: Long, host: String = "", browserLike: Boolean = false): String {
    val like = if (browserLike) "true" else "false"
    val hostArg = if (host.isEmpty()) "" else " --es host $host"
    return broadcast(
        "install",
        "--es app $appId --el at $at$hostArg --ez browser_like $like",
        "decision=",
    )
}

fun helloProbe(appId: String, version: String, at: Long): String =
    broadcast("hello", "--es app $appId --es version $version --el at $at", "decision=")

fun probeField(line: String, key: String): String {
    val token = line.split(' ').lastOrNull { part -> part.startsWith("$key=") } ?: return ""
    return token.substringAfter('=')
}

private fun broadcast(op: String, extras: String, needle: String): String {
    val tail = if (extras.isEmpty()) "" else " $extras"
    val command = "am broadcast -a $ACTION --es op $op$tail -p $TARGET_PACKAGE"
    shell("logcat -c")
    SystemClock.sleep(200)
    shell(command)
    val deadline = SystemClock.elapsedRealtime() + 2_000
    while (true) {
        val shown = shell("logcat -d -s $TAG:I")
        val line = shown.lineSequence().lastOrNull { row ->
            row.contains(TAG) && row.contains(needle)
        }
        if (line != null) return line
        if (SystemClock.elapsedRealtime() >= deadline) return ""
        SystemClock.sleep(200)
    }
}
