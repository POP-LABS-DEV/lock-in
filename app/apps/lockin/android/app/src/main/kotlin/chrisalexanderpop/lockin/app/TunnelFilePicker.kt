package chrisalexanderpop.lockin.app

/**
 * Document types the upstream picker asks Android to offer.
 *
 * The wildcard type keeps .conf and .zip selectable. The OpenVPN types are
 * listed as well because a .ovpn file is often application/x-openvpn-profile,
 * and some pickers hide that vendor type when the intent only names the wildcard.
 */
internal const val tunnelConfigPickerType: String = "*/*"

internal val tunnelConfigMimeTypes: Array<String> = arrayOf(
    "*/*",
    "application/octet-stream",
    "application/x-openvpn-profile",
    "application/ovpn",
    "text/plain",
    "application/zip",
    "application/x-zip-compressed",
)

/**
 * File name for the import path.
 *
 * [displayName] is the provider's display name. [documentId] is the content
 * URI's last segment. On Downloads that segment is often `msf:123`, which
 * does not end in `.ovpn`, so the OpenVPN import never ran.
 */
internal fun tunnelConfigFileName(displayName: String?, documentId: String?): String {
    fileNameOf(displayName)?.let { return it }
    fileNameOf(documentId)?.let { return it }
    return "config"
}

private fun fileNameOf(raw: String?): String? {
    val trimmed = raw?.trim().orEmpty()
    if (trimmed.isEmpty()) return null
    val tail = trimmed.substringAfterLast('/')
    val afterColon = tail.substringAfterLast(':')
    val candidate = if ('.' in afterColon) afterColon else tail
    return candidate.takeIf { '.' in it }
}
