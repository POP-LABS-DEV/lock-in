package dev.lockin.v2.harness

import android.graphics.drawable.Icon
import android.provider.Settings
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log
import chrisalexanderpop.lockin.app.R

/**
 * Shade stand-in for the VPN tile. This image has no stock one. SystemUI still draws it as a
 * `QSTileViewImpl`, and a click writes the always-on slot the way the real tile would.
 */
class VpnRelaxTile : TileService() {
    override fun onStartListening() {
        val tile = qsTile ?: return
        tile.label = "VPN"
        tile.contentDescription = "VPN"
        tile.state = Tile.STATE_ACTIVE
        tile.icon = Icon.createWithResource(this, android.R.drawable.ic_lock_lock)
        tile.updateTile()
    }

    override fun onClick() {
        val resolver = contentResolver
        try {
            Settings.Secure.putString(resolver, "always_on_vpn_app", "com.android.shell")
            Settings.Secure.putInt(resolver, "always_on_vpn_lockdown", 0)
        } catch (denied: SecurityException) {
            Log.w(TAG, "cannot write the always-on vpn slot", denied)
        }
    }

    private companion object {
        const val TAG = "VpnRelaxTile"
    }
}

/**
 * Shade stand-in for the accessibility shortcut tile. The label is the Lock-In service label.
 * A click clears the enabled services the way that shortcut would.
 */
class ServiceRelaxTile : TileService() {
    override fun onStartListening() {
        val tile = qsTile ?: return
        val label = getString(R.string.harness_accessibility_label)
        tile.label = label
        tile.contentDescription = label
        tile.state = Tile.STATE_ACTIVE
        tile.icon = Icon.createWithResource(this, android.R.drawable.ic_lock_lock)
        tile.updateTile()
    }

    override fun onClick() {
        val resolver = contentResolver
        try {
            Settings.Secure.putString(resolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "")
            Settings.Secure.putInt(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, 0)
        } catch (denied: SecurityException) {
            Log.w(TAG, "cannot clear the accessibility service", denied)
        }
    }

    private companion object {
        const val TAG = "ServiceRelaxTile"
    }
}
