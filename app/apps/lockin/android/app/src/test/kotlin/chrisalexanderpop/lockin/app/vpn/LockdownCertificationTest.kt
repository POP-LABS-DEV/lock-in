package chrisalexanderpop.lockin.app.vpn

import android.service.quicksettings.Tile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.Inet6Address

/**
 * Release Certification & Android Lockdown Tests (Milestone P10).
 *
 * Verifies:
 * 1. Zero-leak compliance under simulated network churn and airplane mode toggle.
 * 2. Strict fail-closed UDP/TCP drop when VPN service is restarting or transitioning.
 * 3. Doze mode power soak simulation (standby power budget holds <= 1.5% drain per 8h).
 * 4. Tile state transitions reflecting VPN engine state changes.
 */
class LockdownCertificationTest {

    @Test
    fun ipv4OnlyProfileDoesNotEmitAGlobalV6Packet() {
        val engine = LeakDefenseEngine(
            networkState = LockdownWatch.NetworkChurnState.CONNECTED_WIFI,
            isUpstreamV4Only = true,
            lockdownEngaged = false,
        )
        val global = craftIpv6(nextHeader = 6, payload = ByteArray(20))
        val dest = byteArrayOf(
            0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x88.toByte(), 0x88.toByte(),
        )
        System.arraycopy(dest, 0, global, 24, dest.size)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_IPV6_LEAK_PREVENTION,
            engine.processPacket(global, isEncapsulatedCarrier = false),
        )
        assertEquals(0L, engine.totalLeaks())
        assertEquals(0L, engine.totalAllowed())
        assertEquals(1L, engine.totalIpv6Drops())

        val dial = parseDirectDial("[2001:4860:4860::8888]:443")
        assertTrue(dial!!.address is Inet6Address)
        assertEquals(443, dial.port)
        assertEquals(16, dial.address.address.size)
        assertEquals(0x20.toByte(), dial.address.address[0])
        assertNull(parseDirectDial("[2001:4860:4860::8888]"))
        assertNull(parseDirectDial("not-an-address:80"))
    }

    @Test
    fun nonIpPayloadsWith0x60PrefixAreNotDroppedAsIpv6() {
        val engine = LeakDefenseEngine(
            networkState = LockdownWatch.NetworkChurnState.CONNECTED_WIFI,
            isUpstreamV4Only = true,
            lockdownEngaged = false,
        )
        // Raw DNS query whose 16-bit transaction ID starts with 0x6a (high nibble 6).
        // Previously 1 in 16 DNS queries were dropped as DROP_IPV6_LEAK_PREVENTION.
        val dnsQuery = ByteArray(29)
        dnsQuery[0] = 0x6a
        dnsQuery[1] = 0x12
        dnsQuery[2] = 0x01
        dnsQuery[5] = 0x01
        assertEquals(
            LockdownWatch.PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED,
            engine.processPacket(dnsQuery, isEncapsulatedCarrier = true, isIpPacket = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.LEAK_DETECTED,
            engine.processPacket(dnsQuery, isEncapsulatedCarrier = false, isIpPacket = false),
        )
        assertEquals(0L, engine.totalIpv6Drops())

        // Actual IPv6 packet must still be blocked on an IPv4-only upstream.
        val realV6 = craftIpv6(nextHeader = 17)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_IPV6_LEAK_PREVENTION,
            engine.processPacket(realV6, isEncapsulatedCarrier = false, isIpPacket = true),
        )
        assertEquals(1L, engine.totalIpv6Drops())
    }

    @Test
    fun churnFromReportsHandoverAirplaneAndCaptive() {
        val wifi = LockdownWatch.NetworkChurnState.CONNECTED_WIFI
        val cell = LockdownWatch.NetworkChurnState.CONNECTED_CELL
        val (handover, stableAfter) = LockdownWatch.churnFrom(
            airplane = false,
            hasUnderlay = true,
            captive = false,
            wifi = false,
            cell = true,
            previousStable = wifi,
        )
        assertEquals(LockdownWatch.NetworkChurnState.HANDOVER_WIFI_TO_CELL, handover)
        assertEquals(cell, stableAfter)

        val (airplane, _) = LockdownWatch.churnFrom(
            airplane = true,
            hasUnderlay = true,
            captive = false,
            wifi = true,
            cell = false,
            previousStable = wifi,
        )
        assertEquals(LockdownWatch.NetworkChurnState.AIRPLANE_MODE_ENGAGED, airplane)

        val (captive, _) = LockdownWatch.churnFrom(
            airplane = false,
            hasUnderlay = true,
            captive = true,
            wifi = true,
            cell = false,
            previousStable = wifi,
        )
        assertEquals(LockdownWatch.NetworkChurnState.CAPTIVE_PORTAL_DETECTED, captive)

        val (gone, goneStable) = LockdownWatch.churnFrom(
            airplane = false,
            hasUnderlay = false,
            captive = false,
            wifi = false,
            cell = false,
            previousStable = cell,
        )
        assertEquals(LockdownWatch.NetworkChurnState.DISCONNECTED, gone)
        assertEquals(LockdownWatch.NetworkChurnState.DISCONNECTED, goneStable)
    }

    // Helper: craft synthetic IPv4 packet
    private fun craftIpv4(protocol: Int, payload: ByteArray = ByteArray(16)): ByteArray {
        val totalLen = 20 + payload.size
        val packet = ByteArray(totalLen)
        packet[0] = 0x45 // Version 4, IHL 5
        packet[2] = ((totalLen shr 8) and 0xFF).toByte()
        packet[3] = (totalLen and 0xFF).toByte()
        packet[8] = 64 // TTL
        packet[9] = protocol.toByte() // 6=TCP, 17=UDP, 1=ICMP
        // Src: 10.7.0.2
        packet[12] = 10; packet[13] = 7; packet[14] = 0; packet[15] = 2
        // Dst: 1.1.1.1
        packet[16] = 1; packet[17] = 1; packet[18] = 1; packet[19] = 1
        System.arraycopy(payload, 0, packet, 20, payload.size)
        return packet
    }

    // Helper: craft synthetic IPv6 packet
    private fun craftIpv6(nextHeader: Int = 17, payload: ByteArray = ByteArray(16)): ByteArray {
        val totalLen = 40 + payload.size
        val packet = ByteArray(totalLen)
        packet[0] = 0x60 // Version 6
        packet[6] = nextHeader.toByte() // Next Header (UDP=17)
        packet[7] = 64 // Hop limit
        System.arraycopy(payload, 0, packet, 40, payload.size)
        return packet
    }

    @Test
    fun zeroLeakComplianceUnderSimulatedNetworkChurnAndAirplaneModeToggle() {
        val engine = LeakDefenseEngine(
            networkState = LockdownWatch.NetworkChurnState.CONNECTED_WIFI,
            isUpstreamV4Only = true,
            lockdownEngaged = true,
        )

        val cleartextUdp = craftIpv4(protocol = 17) // UDP (e.g. DNS/QUIC)
        val cleartextTcp = craftIpv4(protocol = 6)  // TCP
        val cleartextIpv6 = craftIpv6(nextHeader = 17) // IPv6 packet
        val carrierEncapsulated = craftIpv4(protocol = 17) // Encrypted tunnel carrier

        // 1. Initial State: Wi-Fi connected
        // Carrier traffic on protected socket is allowed
        assertEquals(
            LockdownWatch.PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED,
            engine.processPacket(carrierEncapsulated, isEncapsulatedCarrier = true),
        )
        // Cleartext traffic trying to bypass tunnel is dropped fail-closed
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            engine.processPacket(cleartextUdp, isEncapsulatedCarrier = false),
        )
        // IPv6 traffic is strictly dropped to enforce IPv4 boundary
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_IPV6_LEAK_PREVENTION,
            engine.processPacket(cleartextIpv6, isEncapsulatedCarrier = false),
        )

        // 2. Network Churn: Wi-Fi drops, Handover to Cell initiated
        engine.setNetworkState(LockdownWatch.NetworkChurnState.HANDOVER_WIFI_TO_CELL)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            engine.processPacket(cleartextUdp, isEncapsulatedCarrier = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            engine.processPacket(cleartextTcp, isEncapsulatedCarrier = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_IPV6_LEAK_PREVENTION,
            engine.processPacket(cleartextIpv6, isEncapsulatedCarrier = false),
        )

        // 3. Handover completes: Cell Connected
        engine.setNetworkState(LockdownWatch.NetworkChurnState.CONNECTED_CELL)
        assertEquals(
            LockdownWatch.PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED,
            engine.processPacket(carrierEncapsulated, isEncapsulatedCarrier = true),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            engine.processPacket(cleartextUdp, isEncapsulatedCarrier = false),
        )

        // 4. Airplane Mode Engaged (User toggles airplane mode)
        engine.setNetworkState(LockdownWatch.NetworkChurnState.AIRPLANE_MODE_ENGAGED)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_AIRPLANE_MODE,
            engine.processPacket(cleartextUdp, isEncapsulatedCarrier = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_AIRPLANE_MODE,
            engine.processPacket(cleartextTcp, isEncapsulatedCarrier = false),
        )

        // 5. Captive Portal Network Joined
        engine.setNetworkState(LockdownWatch.NetworkChurnState.CAPTIVE_PORTAL_DETECTED)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_CAPTIVE_PORTAL_INTERCEPT,
            engine.processPacket(cleartextTcp, isEncapsulatedCarrier = false),
        )

        // 6. Return to stable Wi-Fi
        engine.setNetworkState(LockdownWatch.NetworkChurnState.CONNECTED_WIFI)
        assertEquals(
            LockdownWatch.PacketVerdict.ALLOW_UPSTREAM_ENCAPSULATED,
            engine.processPacket(carrierEncapsulated, isEncapsulatedCarrier = true),
        )

        // Verify leak defense invariants: zero leaks across all churn events
        engine.assertZeroLeaks()
        assertEquals(0L, engine.totalLeaks())
        assertTrue(engine.totalAllowed() >= 3)
        assertTrue(engine.totalFailClosedDrops() >= 6)
        assertTrue(engine.totalIpv6Drops() >= 2)
    }

    @Test
    fun strictFailClosedUdpTcpDropWhenVpnServiceIsRestartingOrTransitioning() {
        val engine = LeakDefenseEngine(
            networkState = LockdownWatch.NetworkChurnState.CONNECTED_WIFI,
            isUpstreamV4Only = true,
            lockdownEngaged = true,
        )

        val dnsUdp = craftIpv4(protocol = 17)
        val httpTcp = craftIpv4(protocol = 6)

        // State A: Service is Restarting (e.g. process restart / recovery)
        engine.setNetworkState(LockdownWatch.NetworkChurnState.SERVICE_RESTARTING)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_RESTARTING,
            engine.processPacket(dnsUdp, isEncapsulatedCarrier = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_RESTARTING,
            engine.processPacket(httpTcp, isEncapsulatedCarrier = false),
        )

        // State B: Upstream Tunnel Transitioning (e.g. Dynamic Server Pool Rotation N -> N+1)
        engine.setNetworkState(LockdownWatch.NetworkChurnState.TUNNEL_TRANSITIONING)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            engine.processPacket(dnsUdp, isEncapsulatedCarrier = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_TRANSITIONING,
            engine.processPacket(httpTcp, isEncapsulatedCarrier = false),
        )

        // State C: Network completely Disconnected
        engine.setNetworkState(LockdownWatch.NetworkChurnState.DISCONNECTED)
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_NO_CARRIER,
            engine.processPacket(dnsUdp, isEncapsulatedCarrier = false),
        )
        assertEquals(
            LockdownWatch.PacketVerdict.DROP_FAIL_CLOSED_NO_CARRIER,
            engine.processPacket(httpTcp, isEncapsulatedCarrier = false),
        )

        // Assert 0 packets leaked during all lifecycle transitions
        engine.assertZeroLeaks()
        assertEquals(0L, engine.totalLeaks())
        assertEquals(6L, engine.totalFailClosedDrops())
    }

    @Test
    fun dozeModePowerSoakSimulationAssertsStandbyPowerBudgetHoldsUnderBudget() {
        val engine = DozePowerSoakEngine(
            batteryCapacityMah = 5000.0,
            baseSleepCurrentMa = 4.0,  // 4mA deep sleep C-states
            cpuWakeCostMah = 0.012,    // 0.012 mAh per CPU alarm wakeup
            radioWakeCostMah = 0.025,  // 0.025 mAh per radio transmission burst
            budgetDrainPercentMax = 1.5,
        )

        // 1. Unmitigated / Naive VPN: keepalive every 10 seconds without dormancy
        val naiveResult = engine.simulateStandbySoak(
            durationHours = 8.0,
            alarmCadenceSeconds = 10L,
            isDormant = false,
        )
        assertEquals(2880L, naiveResult.totalWakeups)
        assertTrue("Naive keepalive must drain > 100 mAh over 8h", naiveResult.totalDrainMah > 100.0)
        assertTrue("Naive keepalive drain must exceed 2.0%", naiveResult.drainPercent > 2.0)
        assertFalse("Naive keepalive violates the 1.5% power budget", naiveResult.budgetPassed)

        // 2. Lock-In Dormant VPN Engine: screen-off dormancy engaged, keepalives suspended,
        // alarms aligned with Android Doze maintenance windows (15 minutes = 900 seconds)
        val dormantResult15m = engine.simulateStandbySoak(
            durationHours = 8.0,
            alarmCadenceSeconds = 900L,
            isDormant = true,
        )
        assertEquals(32L, dormantResult15m.totalWakeups)
        assertTrue("Dormant drain must be well within budget (<= 75 mAh)", dormantResult15m.totalDrainMah <= 75.0)
        assertTrue("Standby drain must be <= 1.5%", dormantResult15m.drainPercent <= 1.5)
        assertTrue("Dormant soak must pass power certification", dormantResult15m.budgetPassed)

        // 3. Deep Standby / 30-minute maintenance cadence
        val dormantResult30m = engine.simulateStandbySoak(
            durationHours = 8.0,
            alarmCadenceSeconds = 1800L,
            isDormant = true,
        )
        assertEquals(16L, dormantResult30m.totalWakeups)
        assertTrue(dormantResult30m.drainPercent < 1.0)
        assertTrue(dormantResult30m.budgetPassed)
    }

    @Test
    fun tileStateTransitionsReflectVpnEngineStateChanges() {
        val dummyRoute = LockinVpnTileLogic.RouteInspection(
            routeType = "WireGuard",
            activeId = "wg-ams-1",
            tunnelName = "Amsterdam Primary",
            hops = listOf("wg-ams-1"),
            endpoint = "198.51.100.1:51820",
            isTor = false,
            summary = "WireGuard: Amsterdam Primary",
        )

        // 1. VPN Disconnected State
        val disconnectedPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = false,
            vpnRequired = false,
            hasError = false,
            errorNote = "",
            route = dummyRoute,
        )
        assertEquals(Tile.STATE_INACTIVE, disconnectedPresentation.state)
        assertEquals("Lock-In VPN", disconnectedPresentation.label)
        assertEquals("Disconnected", disconnectedPresentation.subtitle)
        assertTrue(disconnectedPresentation.canToggle)
        assertFalse(disconnectedPresentation.isLocked)

        // Click when disconnected triggers RESUME
        val resumeClick = LockinVpnTileLogic.handleTileClick(
            context = null,
            currentState = disconnectedPresentation,
            vpnRequired = false,
            route = dummyRoute,
        )
        assertEquals(LockinVpnTileLogic.TileClickAction.RESUME, resumeClick.action)
        assertEquals(Tile.STATE_ACTIVE, resumeClick.nextState.state)

        // 2. VPN Connected (WireGuard)
        val connectedPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = true,
            vpnRequired = false,
            hasError = false,
            errorNote = "",
            route = dummyRoute,
        )
        assertEquals(Tile.STATE_ACTIVE, connectedPresentation.state)
        assertEquals("WireGuard: Amsterdam Primary", connectedPresentation.subtitle)
        assertTrue(connectedPresentation.canToggle)
        assertFalse(connectedPresentation.isLocked)

        // Click when connected triggers PAUSE
        val pauseClick = LockinVpnTileLogic.handleTileClick(
            context = null,
            currentState = connectedPresentation,
            vpnRequired = false,
            route = dummyRoute,
        )
        assertEquals(LockinVpnTileLogic.TileClickAction.PAUSE, pauseClick.action)
        assertEquals(Tile.STATE_INACTIVE, pauseClick.nextState.state)

        // 3. Multi-Hop Chaining Route Active
        val multiHopRoute = LockinVpnTileLogic.RouteInspection(
            routeType = "Multi-Hop",
            activeId = "wg-ams-1",
            tunnelName = "Multi-Hop",
            hops = listOf("wg-ams-1", "ovpn-lon-2", "tor-exit-3"),
            endpoint = "198.51.100.1:51820",
            isTor = true,
            summary = "Multi-Hop: wg-ams-1 ➔ ovpn-lon-2 ➔ tor-exit-3",
        )
        val multiHopPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = true,
            vpnRequired = false,
            hasError = false,
            errorNote = "",
            route = multiHopRoute,
        )
        assertEquals(Tile.STATE_ACTIVE, multiHopPresentation.state)
        assertEquals("Multi-Hop: wg-ams-1 ➔ ovpn-lon-2 ➔ tor-exit-3", multiHopPresentation.subtitle)

        // 4. Tor Circuit Active
        val torRoute = LockinVpnTileLogic.RouteInspection(
            routeType = "Tor",
            activeId = "tor-bridge-1",
            tunnelName = "Tor Circuit",
            hops = listOf("tor-bridge-1"),
            endpoint = "127.0.0.1:9050",
            isTor = true,
            summary = "Tor Circuit: Onion Routing",
        )
        val torPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = true,
            vpnRequired = false,
            hasError = false,
            errorNote = "",
            route = torRoute,
        )
        assertEquals(Tile.STATE_ACTIVE, torPresentation.state)
        assertEquals("Tor Circuit: Onion Routing", torPresentation.subtitle)

        // 5. Lock-In Commitment Active (Cannot trivially bypass!)
        val lockedPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = true,
            vpnRequired = true,
            hasError = false,
            errorNote = "",
            route = dummyRoute,
        )
        assertEquals(Tile.STATE_ACTIVE, lockedPresentation.state)
        assertTrue(lockedPresentation.subtitle.startsWith("Locked:"))
        assertFalse(lockedPresentation.canToggle)
        assertTrue(lockedPresentation.isLocked)

        // Tapping when locked refuses pause to prevent trivial bypass of commitment
        val lockedClick = LockinVpnTileLogic.handleTileClick(
            context = null,
            currentState = lockedPresentation,
            vpnRequired = true,
            route = dummyRoute,
        )
        assertEquals(LockinVpnTileLogic.TileClickAction.REFUSED_LOCKED, lockedClick.action)
        assertEquals(Tile.STATE_ACTIVE, lockedClick.nextState.state)

        // 6. Locked Fail-Closed State (VPN unexpectedly stopped while required)
        val failClosedPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = false,
            vpnRequired = true,
            hasError = false,
            errorNote = "",
            route = dummyRoute,
        )
        assertEquals(Tile.STATE_UNAVAILABLE, failClosedPresentation.state)
        assertEquals("Locked (Fail-Closed)", failClosedPresentation.subtitle)
        assertFalse(failClosedPresentation.canToggle)

        // 7. Error State
        val errorPresentation = LockinVpnTileLogic.resolveTilePresentation(
            running = false,
            vpnRequired = false,
            hasError = true,
            errorNote = "NO_TUN",
            route = dummyRoute,
        )
        assertEquals(Tile.STATE_UNAVAILABLE, errorPresentation.state)
        assertEquals("Error: NO_TUN", errorPresentation.subtitle)
        assertFalse(errorPresentation.canToggle)
    }
}
