package chrisalexanderpop.lockin.app.vpn

import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.net.VpnService
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log
import chrisalexanderpop.lockin.app.MainActivity

/**
 * Quick Settings Tile Service for Lock-In VPN (Milestone P10).
 *
 * Provides:
 * 1. 1-tap route inspection: inspects active upstream tunnel / multi-hop route / Tor circuit.
 * 2. Pause / resume toggle: respects active lock-in commitment levels and challenges.
 * 3. Real-time status display:
 *    - STATE_ACTIVE: Connected
 *    - STATE_INACTIVE: Disconnected
 *    - STATE_UNAVAILABLE: Locked / Error
 */
class LockinVpnTileService : TileService() {

    override fun onStartListening() {
        super.onStartListening()
        updateTileDisplay()
    }

    override fun onStopListening() {
        super.onStopListening()
    }

    override fun onClick() {
        super.onClick()
        val presentation = resolveCurrentPresentation()
        val inspection = LockinVpnTileLogic.inspectRoute(this)
        val vpnRequired = NetworkControls.vpnRequired()

        val result = LockinVpnTileLogic.handleTileClick(this, presentation, vpnRequired, inspection)
        when (result.action) {
            LockinVpnTileLogic.TileClickAction.RESUME -> {
                Log.i(TAG, "Tile clicked: Resuming VPN")
                if (VpnService.prepare(this) != null) {
                    val intent = Intent(this, MainActivity::class.java).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                    }
                    startActivityAndCollapse(intent)
                } else {
                    NetworkControls.start(this)
                }
            }
            LockinVpnTileLogic.TileClickAction.PAUSE -> {
                Log.i(TAG, "Tile clicked: Pausing VPN")
                NetworkControls.stop(this)
            }
            LockinVpnTileLogic.TileClickAction.REFUSED_LOCKED -> {
                Log.w(TAG, "Tile clicked: Cannot pause - commitment is locked")
                showRouteInspectionDialog(inspection, isLocked = true)
            }
            LockinVpnTileLogic.TileClickAction.INSPECT_ROUTE -> {
                Log.i(TAG, "Tile clicked: Inspecting route")
                showRouteInspectionDialog(inspection, isLocked = false)
            }
        }

        updateTileDisplay()
    }

    fun updateTileDisplay() {
        val tile = qsTile ?: return
        val presentation = resolveCurrentPresentation()

        tile.state = presentation.state
        tile.label = presentation.label
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            tile.subtitle = presentation.subtitle
        }
        tile.contentDescription = presentation.contentDescription
        tile.icon = Icon.createWithResource(this, android.R.drawable.ic_lock_lock)
        tile.updateTile()
    }

    private fun resolveCurrentPresentation(): LockinVpnTileLogic.TilePresentation {
        val inspection = LockinVpnTileLogic.inspectRoute(this)
        val running = VpnStatus.running
        val vpnRequired = NetworkControls.vpnRequired()
        val errorNote = VpnStatus.note
        val hasError = errorNote.isNotEmpty() && !running

        return LockinVpnTileLogic.resolveTilePresentation(
            running = running,
            vpnRequired = vpnRequired,
            hasError = hasError,
            errorNote = errorNote,
            route = inspection,
        )
    }

    private fun showRouteInspectionDialog(inspection: LockinVpnTileLogic.RouteInspection, isLocked: Boolean) {
        if (isLocked()) {
            unlockAndRun { showRouteInspectionDialog(inspection, isLocked) }
            return
        }

        val message = buildString {
            if (isLocked) {
                append("🔒 Lock-In Commitment Active: Fail-Closed Protection Engaged.\n\n")
            }
            append("Protocol: ").append(inspection.routeType).append("\n")
            append("Active Upstream: ")
                .append(inspection.tunnelName.ifEmpty { inspection.activeId.ifEmpty { "None" } })
                .append("\n")
            if (inspection.hops.isNotEmpty()) {
                append("Hops: ").append(inspection.hops.joinToString(" ➔ ")).append("\n")
            }
            if (inspection.endpoint.isNotEmpty()) {
                append("Endpoint: ").append(inspection.endpoint).append("\n")
            }
            if (inspection.isTor) {
                append("Tor Circuit: Isolated by UID & Generation\n")
                append("Synthetic DNS: 198.18.0.0/15 Active\n")
            }
            append("\nStatus: ").append(inspection.summary)
        }

        try {
            val dialog = AlertDialog.Builder(this)
                .setTitle("Lock-In VPN Route Inspection")
                .setMessage(message)
                .setPositiveButton("Open App") { _, _ ->
                    val intent = Intent(this, MainActivity::class.java).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                    }
                    startActivityAndCollapse(intent)
                }
                .setNegativeButton("Close", null)
                .create()
            showDialog(dialog)
        } catch (e: Exception) {
            Log.w(TAG, "Cannot show inspection dialog: ${e.message}")
        }
    }

    companion object {
        private const val TAG = "LockinVpnTile"

        fun inspectRoute(context: Context): LockinVpnTileLogic.RouteInspection =
            LockinVpnTileLogic.inspectRoute(context)
    }
}

/**
 * Pure business logic and state resolution for [LockinVpnTileService].
 * Fully isolated from Android Framework specifics for rigorous unit testing.
 */
object LockinVpnTileLogic {

    data class RouteInspection(
        val routeType: String,
        val activeId: String,
        val tunnelName: String,
        val hops: List<String>,
        val endpoint: String,
        val isTor: Boolean,
        val summary: String,
    )

    data class TilePresentation(
        val state: Int, // Tile.STATE_ACTIVE, Tile.STATE_INACTIVE, Tile.STATE_UNAVAILABLE
        val label: String,
        val subtitle: String,
        val contentDescription: String,
        val canToggle: Boolean,
        val isLocked: Boolean,
    )

    enum class TileClickAction {
        RESUME,
        PAUSE,
        REFUSED_LOCKED,
        INSPECT_ROUTE,
    }

    data class TileClickResult(
        val action: TileClickAction,
        val message: String,
        val nextState: TilePresentation,
    )

    fun inspectRoute(context: Context): RouteInspection {
        val activeId = NetworkControls.activeId()
        val hops = NetworkControls.activeHops()
        val saved = TunnelStore.load(context)
        val activeTunnel = saved.tunnels.firstOrNull { it.id == activeId }
        val name = activeTunnel?.name ?: activeId
        val text = activeTunnel?.text.orEmpty()

        if (hops.size > 1) {
            val hopChain = hops.joinToString(" ➔ ")
            return RouteInspection(
                routeType = "Multi-Hop",
                activeId = activeId,
                tunnelName = name,
                hops = hops,
                endpoint = endpointOf(text),
                isTor = hops.any { it.contains("tor", ignoreCase = true) } || TorCoordinator.isTorConfig(text),
                summary = "Multi-Hop: $hopChain",
            )
        }

        if (TorCoordinator.isTorConfig(text) || activeId.contains("tor", ignoreCase = true)) {
            return RouteInspection(
                routeType = "Tor",
                activeId = activeId,
                tunnelName = name.ifEmpty { "Tor Circuit" },
                hops = if (activeId.isNotEmpty()) listOf(activeId) else emptyList(),
                endpoint = "127.0.0.1:9050",
                isTor = true,
                summary = "Tor Circuit: ${name.ifEmpty { "Onion Routing" }}",
            )
        }

        if (OpenVpnCoordinator.isOpenVpnConfig(text)) {
            return RouteInspection(
                routeType = "OpenVPN",
                activeId = activeId,
                tunnelName = name.ifEmpty { "OpenVPN Tunnel" },
                hops = if (activeId.isNotEmpty()) listOf(activeId) else emptyList(),
                endpoint = endpointOf(text),
                isTor = false,
                summary = "OpenVPN: ${name.ifEmpty { activeId }}",
            )
        }

        if (activeId.isNotEmpty()) {
            return RouteInspection(
                routeType = "WireGuard",
                activeId = activeId,
                tunnelName = name.ifEmpty { "WireGuard" },
                hops = listOf(activeId),
                endpoint = endpointOf(text),
                isTor = false,
                summary = "WireGuard: ${name.ifEmpty { activeId }}",
            )
        }

        val isRunning = VpnStatus.running
        return RouteInspection(
            routeType = if (isRunning) "Local Direct" else "None",
            activeId = "",
            tunnelName = if (isRunning) "Local Direct" else "Disconnected",
            hops = emptyList(),
            endpoint = "",
            isTor = false,
            summary = if (isRunning) "Local Direct: Filtering Active" else "Disconnected",
        )
    }

    fun resolveTilePresentation(
        running: Boolean,
        vpnRequired: Boolean,
        hasError: Boolean,
        errorNote: String,
        route: RouteInspection,
    ): TilePresentation {
        val label = "Lock-In VPN"

        if (hasError) {
            val errorMsg = if (errorNote.isNotEmpty()) "Error: $errorNote" else "Error"
            return TilePresentation(
                state = Tile.STATE_UNAVAILABLE,
                label = label,
                subtitle = errorMsg,
                contentDescription = "$label, $errorMsg",
                canToggle = false,
                isLocked = false,
            )
        }

        if (vpnRequired && !running) {
            val subtitle = "Locked (Fail-Closed)"
            return TilePresentation(
                state = Tile.STATE_UNAVAILABLE,
                label = label,
                subtitle = subtitle,
                contentDescription = "$label, $subtitle",
                canToggle = false,
                isLocked = true,
            )
        }

        if (running) {
            val subtitle = if (vpnRequired) "Locked: ${route.summary}" else route.summary
            return TilePresentation(
                state = Tile.STATE_ACTIVE,
                label = label,
                subtitle = subtitle,
                contentDescription = "$label, Connected, ${route.summary}",
                canToggle = !vpnRequired,
                isLocked = vpnRequired,
            )
        }

        return TilePresentation(
            state = Tile.STATE_INACTIVE,
            label = label,
            subtitle = "Disconnected",
            contentDescription = "$label, Disconnected",
            canToggle = true,
            isLocked = false,
        )
    }

    fun handleTileClick(
        context: Context? = null,
        currentState: TilePresentation,
        vpnRequired: Boolean,
        route: RouteInspection,
    ): TileClickResult {
        if (currentState.state == Tile.STATE_INACTIVE) {
            val next = resolveTilePresentation(
                running = true,
                vpnRequired = vpnRequired,
                hasError = false,
                errorNote = "",
                route = route,
            )
            return TileClickResult(
                action = TileClickAction.RESUME,
                message = "Connecting VPN",
                nextState = next,
            )
        }

        if (currentState.state == Tile.STATE_ACTIVE) {
            if (vpnRequired) {
                return TileClickResult(
                    action = TileClickAction.REFUSED_LOCKED,
                    message = "Cannot bypass VPN: Lock-In commitment is active",
                    nextState = currentState,
                )
            }
            val next = resolveTilePresentation(
                running = false,
                vpnRequired = false,
                hasError = false,
                errorNote = "",
                route = route,
            )
            return TileClickResult(
                action = TileClickAction.PAUSE,
                message = "Pausing VPN",
                nextState = next,
            )
        }

        return TileClickResult(
            action = TileClickAction.INSPECT_ROUTE,
            message = "Inspect Route: ${route.summary}",
            nextState = currentState,
        )
    }

    private fun endpointOf(text: String): String {
        for (line in text.lineSequence()) {
            val trimmed = line.trim()
            if (trimmed.startsWith("Endpoint", ignoreCase = true) && trimmed.contains("=")) {
                return trimmed.substringAfter("=").trim()
            }
            if (trimmed.startsWith("remote ", ignoreCase = true)) {
                return trimmed.substringAfter("remote ").trim()
            }
        }
        return ""
    }
}
