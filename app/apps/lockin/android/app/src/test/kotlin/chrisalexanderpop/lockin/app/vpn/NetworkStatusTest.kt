package chrisalexanderpop.lockin.app.vpn

import dev.lockin.proto.network.v1.CaptureState
import dev.lockin.proto.network.v1.NetworkRuntimeState
import dev.lockin.proto.network.v1.OperationPhase
import dev.lockin.proto.network.v1.PeerContact
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class NetworkStatusTest {
    @Test
    fun handshakeWithUnspecifiedRouteIsUnverified() {
        val state = NetworkRuntimeState.newBuilder()
            .setAndroidCapture(CaptureState.CAPTURE_STATE_UP)
            .setPeerContact(PeerContact.PEER_CONTACT_HANDSHAKE)
            .build()
        val title = networkStatusTitle(state.toByteArray())
        assertEquals("Tunnel established, reachability unverified", title)
        assertNotEquals("Tunnel established", title)
        assertNotEquals("Unknown", title)
    }

    @Test
    fun connectingAndLocalReadyWithoutEgressAreNotUnknown() {
        val connecting = NetworkRuntimeState.newBuilder()
            .setAndroidCapture(CaptureState.CAPTURE_STATE_UP)
            .setOperationPhase(OperationPhase.OPERATION_PHASE_CONNECTING)
            .build()
        assertEquals("Connecting", networkStatusTitle(connecting.toByteArray()))

        val starting = NetworkRuntimeState.newBuilder()
            .setAndroidCapture(CaptureState.CAPTURE_STATE_UP)
            .setOperationPhase(OperationPhase.OPERATION_PHASE_LOCAL_READY)
            .build()
        assertEquals("Starting networking", networkStatusTitle(starting.toByteArray()))
    }
}
