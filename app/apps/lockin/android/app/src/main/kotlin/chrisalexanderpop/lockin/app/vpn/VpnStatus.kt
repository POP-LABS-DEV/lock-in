package chrisalexanderpop.lockin.app.vpn

/** What [LockinVpnService] last published. Read by the network screen state. */
internal object VpnStatus {
    @Volatile
    var running: Boolean = false

    /** Why the service last stopped or refused. Empty after a clean start or stop. */
    @Volatile
    var note: String = ""
}
