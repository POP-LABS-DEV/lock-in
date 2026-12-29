package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.NetworkKind
import dev.lockin.proto.builtin.v1.Place
import dev.lockin.proto.builtin.v1.SavedBluetoothDevice
import dev.lockin.proto.builtin.v1.SavedNetwork
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.policy.v1.GateList
import dev.lockin.proto.policy.v1.SignalGate
import dev.lockin.proto.policy.v1.UsageCounter
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ContextWatchTest {
    @Test
    fun geofenceUsesConservativeAccuracyBuffer() {
        val gym = Place.newBuilder()
            .setId("gym")
            .setName("Gym")
            .setLatitude(43.6532)
            .setLongitude(-79.3832)
            .setRadiusMeters(150)
            .build()

        // Same point with 20m accuracy -> inside (0 + 20 < 150).
        assertTrue(isInsidePlace(gym, 43.6532, -79.3832, 20f))
        // Same point with 160m noisy accuracy -> not inside (0 + 160 >= 150).
        assertFalse(isInsidePlace(gym, 43.6532, -79.3832, 160f))
        // ~1km away -> outside.
        assertFalse(isInsidePlace(gym, 43.6622, -79.3832, 10f))
    }

    @Test
    fun dwellLedgerAccumulatesCapsAndRollsOverAtDayStart() {
        val minute = 60_000L
        // 2026-01-05 06:00 UTC
        val t0 = 1_767_592_800_000L
        var state = PlaceDwellState()
        state = state.recordTick(setOf("gym"), t0, 0, dayStartsMinute = 4 * 60)
        assertEquals(0L, state.minutesFor("gym"))

        // +3 min inside gym
        state = state.recordTick(setOf("gym"), t0 + 3 * minute, 0, dayStartsMinute = 4 * 60)
        assertEquals(3L, state.minutesFor("gym"))

        // +20 min gap is capped at 5 min maxTickMs
        state = state.recordTick(setOf("gym"), t0 + 23 * minute, 0, dayStartsMinute = 4 * 60)
        assertEquals(8L, state.minutesFor("gym"))

        // Encode / decode round-trip
        val restored = PlaceDwellState.decode(state.encode())
        assertEquals(state, restored)

        // Next day at 04:05 UTC (after 04:00 day_starts_minute) -> resets to 0
        val nextDay = t0 + 22 * 60 * minute + 5 * minute
        val rolled = restored.recordTick(setOf("gym"), nextDay, 0, dayStartsMinute = 4 * 60)
        assertEquals(0L, rolled.minutesFor("gym"))
    }

    @Test
    fun networkSignalsCoverWifiUnknownCellularAndOffline() {
        val office = SavedNetwork.newBuilder()
            .setId("wifi:Office")
            .setName("Office")
            .setSsid("Office")
            .setKind(NetworkKind.NETWORK_KIND_WIFI)
            .build()
        val sim1 = SavedNetwork.newBuilder()
            .setId("cellular:2")
            .setName("SIM 1")
            .setKind(NetworkKind.NETWORK_KIND_CELLULAR_SUBSCRIPTION)
            .setSubscriptionId(2)
            .build()

        // Connected to Office Wi-Fi
        val onOffice = networkSignals(
            NetworkSnapshot(isConnected = true, isWifi = true, wifiSsid = "Office"),
            listOf(office, sim1),
            observedWifiSsids = setOf("Home"),
            nowUnixMs = 1000L,
        )
        assertEquals(true, onOffice.find { it.signalId == SIGNAL_NETWORK_CONNECTED && it.key == "wifi:Office" }?.value?.boolValue)
        assertEquals(false, onOffice.find { it.signalId == SIGNAL_UNKNOWN_WIFI }?.value?.boolValue)
        assertEquals(false, onOffice.find { it.signalId == SIGNAL_NETWORK_OFFLINE }?.value?.boolValue)

        // Connected to unknown Cafe Wi-Fi
        val onCafe = networkSignals(
            NetworkSnapshot(isConnected = true, isWifi = true, wifiSsid = "CafeGuest"),
            listOf(office, sim1),
            observedWifiSsids = setOf("Home"),
            nowUnixMs = 1000L,
        )
        assertEquals(false, onCafe.find { it.signalId == SIGNAL_NETWORK_CONNECTED && it.key == "wifi:Office" }?.value?.boolValue)
        assertEquals(true, onCafe.find { it.signalId == SIGNAL_UNKNOWN_WIFI }?.value?.boolValue)

        // On Wi-Fi with unreadable SSID -> omits Wi-Fi signals so when_missing applies
        val unreadable = networkSignals(
            NetworkSnapshot(isConnected = true, isWifi = true, wifiSsid = null),
            listOf(office),
            observedWifiSsids = emptySet(),
            nowUnixMs = 1000L,
        )
        assertNull(unreadable.find { it.signalId == SIGNAL_NETWORK_CONNECTED && it.key == "wifi:Office" })
        assertNull(unreadable.find { it.signalId == SIGNAL_UNKNOWN_WIFI })

        // Cellular SIM 2
        val onCell = networkSignals(
            NetworkSnapshot(isConnected = true, isCellular = true, activeDataSubscriptionId = 2),
            listOf(office, sim1),
            observedWifiSsids = emptySet(),
            nowUnixMs = 1000L,
        )
        assertEquals(true, onCell.find { it.signalId == SIGNAL_NETWORK_CONNECTED && it.key == "cellular:2" }?.value?.boolValue)
        assertEquals(true, onCell.find { it.signalId == SIGNAL_NETWORK_CONNECTED && it.key == CELLULAR_ANY_ID }?.value?.boolValue)

        // Offline
        val offline = networkSignals(
            NetworkSnapshot(isConnected = false),
            listOf(office),
            observedWifiSsids = emptySet(),
            nowUnixMs = 1000L,
        )
        assertEquals(true, offline.find { it.signalId == SIGNAL_NETWORK_OFFLINE }?.value?.boolValue)
    }

    @Test
    fun bluetoothSignalsOmitWhenDisabledForFailClosed() {
        val car = SavedBluetoothDevice.newBuilder()
            .setId("bt:AA:BB:CC:DD:EE:FF")
            .setName("Car Audio")
            .setAddress("aa:bb:cc:dd:ee:ff")
            .build()

        // Bluetooth off -> empty list (lets SignalGate.when_missing = true fail closed)
        assertTrue(bluetoothSignals(false, emptySet(), listOf(car), 1000L).isEmpty())

        // Bluetooth on, car connected
        val connected = bluetoothSignals(true, setOf("AA:BB:CC:DD:EE:FF"), listOf(car), 1000L)
        assertEquals(
            true,
            connected.find { it.signalId == SIGNAL_BLUETOOTH_CONNECTED && it.key == "bt:AA:BB:CC:DD:EE:FF" }?.value?.boolValue,
        )
    }

    @Test
    fun contextDemandOnlyActivatesReferencedEnabledSensors() {
        val gymFlow = Flow.newBuilder()
            .setId("gym")
            .setEnabled(true)
            .setGate(
                Gate.newBuilder().setAll(
                    GateList.newBuilder().addGates(
                        Gate.newBuilder().setSignal(
                            SignalGate.newBuilder()
                                .setExtensionId(CONTEXT_EXTENSION_ID)
                                .setSignalId(SIGNAL_PLACE_DWELL_MINUTES_TODAY)
                                .setKey("gym"),
                        ),
                    ),
                ),
            )
            .build()
        val disabledBt = Flow.newBuilder()
            .setId("car")
            .setEnabled(false)
            .setGate(
                Gate.newBuilder().setSignal(
                    SignalGate.newBuilder()
                        .setExtensionId(CONTEXT_EXTENSION_ID)
                        .setSignalId(SIGNAL_BLUETOOTH_CONNECTED)
                        .setKey("bt:11:22"),
                ),
            )
            .build()
        val bundle = PolicyBundle.newBuilder()
            .addFlows(gymFlow)
            .addFlows(disabledBt)
            .build()

        val demand = contextDemand(bundle)
        assertTrue(demand.location)
        assertFalse(demand.network)
        assertFalse(demand.bluetooth)
        assertFalse(demand.mediaQuota)

        val mediaFlow = Flow.newBuilder()
            .setId("spotify-media")
            .setEnabled(true)
            .setGate(
                Gate.newBuilder().setQuota(
                    dev.lockin.proto.policy.v1.QuotaGate.newBuilder().setCountMedia(true),
                ),
            )
            .build()
        assertTrue(contextDemand(bundle.toBuilder().addFlows(mediaFlow).build()).mediaQuota)
    }

    @Test
    fun mediaPlaybackLedgerCountsBackgroundOnlyAndMergesUsage() {
        val ledger = MediaPlaybackLedger()
        val t0 = 1_767_592_800_000L
        ledger.recordSample(setOf("com.spotify.music"), foregroundPackage = "com.android.launcher", nowUnixMs = t0)
        // +15s playing in background -> credited
        ledger.recordSample(setOf("com.spotify.music"), foregroundPackage = "com.android.launcher", nowUnixMs = t0 + 15_000L)
        // +15s playing in foreground -> NOT double-counted
        ledger.recordSample(setOf("com.spotify.music"), foregroundPackage = "com.spotify.music", nowUnixMs = t0 + 30_000L)

        val existing = UsageCounter.newBuilder()
            .setSelector(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.apps")
                    .setKind("app")
                    .setKey("com.spotify.music")
                    .build(),
            )
            .setForegroundMsDay(60_000L)
            .build()

        val merged = ledger.mergeInto(listOf(existing), t0 + 30_000L, 0, 0)
        assertEquals(1, merged.size)
        assertEquals(60_000L, merged.first().foregroundMsDay)
        assertEquals(15_000L, merged.first().mediaMsDay)
        assertEquals(15_000L, merged.first().mediaMsHour)
    }
}
