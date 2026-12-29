package chrisalexanderpop.lockin.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TunnelFilePickerTest {
    @Test
    fun pickerOffersOpenVpnAsWellAsConfAndZip() {
        assertEquals("*/*", tunnelConfigPickerType)
        assertTrue(tunnelConfigMimeTypes.contains("*/*"))
        assertTrue(tunnelConfigMimeTypes.contains("application/octet-stream"))
        assertTrue(tunnelConfigMimeTypes.contains("application/x-openvpn-profile"))
        assertTrue(tunnelConfigMimeTypes.contains("application/ovpn"))
        assertTrue(tunnelConfigMimeTypes.contains("text/plain"))
        assertTrue(tunnelConfigMimeTypes.contains("application/zip"))
        assertTrue(tunnelConfigMimeTypes.contains("application/x-zip-compressed"))
    }

    @Test
    fun displayNameBeatsADownloadsDocumentId() {
        assertEquals("home.ovpn", tunnelConfigFileName("home.ovpn", "msf:44"))
    }

    @Test
    fun storageDocumentIdKeepsTheOvpnName() {
        assertEquals(
            "home.ovpn",
            tunnelConfigFileName(null, "primary:Download/lockin-ovpn/home.ovpn"),
        )
    }

    @Test
    fun rawDownloadUriKeepsTheOvpnName() {
        assertEquals(
            "home.ovpn",
            tunnelConfigFileName(
                null,
                "raw:/storage/emulated/0/Download/lockin-ovpn/home.ovpn",
            ),
        )
    }

    @Test
    fun aBareDocumentIdIsNotAFileName() {
        assertEquals("config", tunnelConfigFileName(null, "msf:44"))
        assertEquals("config", tunnelConfigFileName("  ", null))
    }
}
