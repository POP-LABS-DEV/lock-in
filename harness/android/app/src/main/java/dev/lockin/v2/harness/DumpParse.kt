package dev.lockin.v2.harness

private const val A11Y_CLASS = "HarnessAccessibilityService"

// API 35 prints a bound service as `Service[label=…]` and omits the component name.
private const val A11Y_LABEL = "lockin-harness-a11y"

internal fun isDeviceOwnerDump(dump: String): Boolean {
    return deviceOwnerBlocks(dump).any { block -> ownerPackage(block) == TARGET_PACKAGE }
}

internal fun deviceOwnerBlocks(dump: String): List<String> {
    val lines = dump.lines()
    val heading = Regex("""(?i)^(\s*)Device Owner:\s*(.*)$""")
    val blocks = mutableListOf<String>()
    var index = 0
    while (index < lines.size) {
        val match = heading.matchEntire(lines[index])
        if (match == null) {
            index++
            continue
        }
        val headingIndent = match.groupValues[1].length
        val body = mutableListOf(lines[index])
        var next = index + 1
        while (next < lines.size) {
            val line = lines[next]
            if (line.isBlank()) {
                body += line
                next++
                continue
            }
            if (leadingIndent(line) <= headingIndent) break
            body += line
            next++
        }
        blocks += body.joinToString("\n")
        index = next
    }
    return blocks
}

internal fun ownerPackage(block: String): String? {
    val component = Regex("""ComponentInfo\{([^/}]+)/""").find(block)
    if (component != null) return component.groupValues[1]
    val field = Regex(
        """(?i)(?:^|\s)package\s*[:=]\s*([A-Za-z][\w.]*)""",
    ).find(block)
    if (field != null) return field.groupValues[1]
    val short = Regex(
        """(?<![.\w])([A-Za-z][\w.]*)/(\.[\w.]*HarnessDeviceAdminReceiver)""",
    ).find(block)
    return short?.groupValues?.get(1)
}

internal fun isHarnessA11yBound(dump: String): Boolean {
    val enabled = sectionContainsService(dump, "Enabled services") || serviceFlag(dump, "enabled")
    val bound = sectionContainsService(dump, "Bound services") || serviceFlag(dump, "bound")
    return enabled && bound
}

internal fun parseUserRestrictions(dump: String): Set<String>? {
    if (!isRestrictionDump(dump)) return null
    val lines = dump.lines()
    val heading = Regex(
        """(?i)^(\s*)(?:User restrictions|Effective restrictions|Device policy restrictions|Device policy global restrictions|Restrictions(?: set by DevicePolicyManager)?):\s*$""",
    )
    val keys = linkedSetOf<String>()
    var index = 0
    while (index < lines.size) {
        val match = heading.matchEntire(lines[index])
        if (match == null) {
            index++
            continue
        }
        val headingIndent = match.groupValues[1].length
        var next = index + 1
        while (next < lines.size) {
            val line = lines[next]
            if (line.isBlank()) {
                next++
                continue
            }
            if (leadingIndent(line) <= headingIndent) break
            restrictionKey(line)?.let { keys += it }
            next++
        }
        index = next
    }
    addResolvedRestrictionKeys(lines, keys)
    return keys
}

private fun addResolvedRestrictionKeys(lines: List<String>, keys: MutableSet<String>) {
    val keyLine = Regex("""UserRestrictionPolicyKey userRestriction_([a-z][a-z0-9_]*)""")
    val enabled = Regex("""BooleanPolicyValue \{ mValue= true \}""")
    for (index in lines.indices) {
        val match = keyLine.find(lines[index]) ?: continue
        val end = minOf(index + 8, lines.size)
        val window = lines.subList(index, end).joinToString("\n")
        val resolved = window.substringAfter("Resolved Policy", missingDelimiterValue = "")
        if (enabled.containsMatchIn(resolved)) keys += match.groupValues[1]
    }
}

internal fun permittedAccessibilityPackages(dump: String): Set<String>? {
    val match = Regex("""permittedAccessibilityServices=\[([^\]]*)]""").find(dump) ?: return null
    return packageList(match.groupValues[1])
}

internal fun userControlDisabledPackages(dump: String): Set<String>? {
    val heading = dump.indexOf("userControlDisabledPackages")
    if (heading < 0) return null
    val window = dump.substring(heading, minOf(heading + 600, dump.length))
    val marker = "PackageNameSetPolicyValue { ["
    val open = window.indexOf(marker)
    if (open < 0) return emptySet()
    val start = open + marker.length
    val end = window.indexOf(']', start)
    if (end < 0) return emptySet()
    return packageList(window.substring(start, end))
}

private fun packageList(body: String): Set<String> {
    return body.split(',').map { it.trim() }.filter { it.isNotEmpty() }.toSet()
}

internal fun parseMarks(log: String): List<LockInMark> {
    val pattern = Regex("""LOCKIN_MARK kind=(event|verdict|overlay) id=(\S+) t=(\d+)""")
    return pattern.findAll(log).map { match ->
        LockInMark(
            kind = match.groupValues[1],
            id = match.groupValues[2],
            t = match.groupValues[3].toLong(),
        )
    }.toList()
}

private fun sectionContainsService(dump: String, label: String): Boolean {
    val lines = dump.lines()
    val heading = Regex("""(?i)^(\s*).*\b${Regex.escape(label)}\b.*$""")
    for (i in lines.indices) {
        val match = heading.matchEntire(lines[i]) ?: continue
        if (isOurA11y(lines[i])) return true
        val headingIndent = match.groupValues[1].length
        var next = i + 1
        while (next < lines.size) {
            val line = lines[next]
            if (line.isNotBlank() && leadingIndent(line) <= headingIndent) break
            if (isOurA11y(line)) return true
            next++
        }
    }
    return false
}

private fun serviceFlag(dump: String, flag: String): Boolean {
    val lines = dump.lines()
    val starts = lines.indices.filter { isOurA11y(lines[it]) }
    val flagTrue = Regex("""(?i)\b${Regex.escape(flag)}\s*[:=]\s*true\b""")
    val flagFalse = Regex("""(?i)\b${Regex.escape(flag)}\s*[:=]\s*false\b""")
    for (start in starts) {
        val startIndent = leadingIndent(lines[start])
        var saw = flagTrue.containsMatchIn(lines[start])
        if (flagFalse.containsMatchIn(lines[start])) return false
        var next = start + 1
        while (next < lines.size) {
            val line = lines[next]
            if (line.isNotBlank() && leadingIndent(line) <= startIndent && !isOurA11y(line)) break
            if (flagFalse.containsMatchIn(line)) return false
            if (flagTrue.containsMatchIn(line)) saw = true
            next++
        }
        if (saw) return true
    }
    return false
}

private fun isOurA11y(line: String): Boolean {
    if (line.contains(A11Y_LABEL)) return true
    return line.contains(A11Y_CLASS) && line.contains(TARGET_PACKAGE)
}

private fun isRestrictionDump(dump: String): Boolean {
    if (dump.isBlank()) return false
    if (dump.contains("Can't find service", ignoreCase = true)) return false
    return dump.contains("UserInfo{") ||
        dump.contains("DevicePolicyManager") ||
        dump.contains("DEVICE POLICY") ||
        Regex("""(?m)^Users:\s*$""").containsMatchIn(dump) ||
        Regex("""(?m)^\s*User \d+:""").containsMatchIn(dump) ||
        Regex("""(?im)^\s*Device Owner:""").containsMatchIn(dump)
}

private fun restrictionKey(line: String): String? {
    val trimmed = line.trim()
    val bare = Regex("""^([a-z][a-z0-9_]*)(?:\s*[:=]\s*true)?$""").matchEntire(trimmed)
    if (bare != null) return bare.groupValues[1]
    val keyed = Regex("""(?i)(?:key|restriction)\s*[:=]\s*([a-z][a-z0-9_]*)""")
    return keyed.find(trimmed)?.groupValues?.get(1)
}

private fun leadingIndent(line: String): Int {
    val index = line.indexOfFirst { it != ' ' && it != '\t' }
    return if (index < 0) line.length else index
}
