package dev.lockin.enforcer

/** Live checks the sensor watch reads, and the health-screen callbacks. */
object SensorHooks {
    @Volatile
    var vpnRunning: () -> Boolean = { false }

    @Volatile
    var onSensor: ((ByteArray) -> Unit)? = null

    @Volatile
    var onTamper: ((ByteArray) -> Unit)? = null
}
