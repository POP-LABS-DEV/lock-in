package dev.lockin.enforcer

import dev.lockin.proto.sync.v1.PolicyBundle

/**
 * Whether this window is worth a screenshot. Tier 1 is a tree with no text.
 * A category wants pixels when an enabled detect/category flow does not except the package.
 * Protection off, or an exempt package, is never captured.
 */
internal object ScreenPolicy {
    const val DETECT = "lockin.builtin.detect"
    /** Prayer and confession app: binary completion seam only, never scored or inspected. */
    const val LYCHNIKON_PACKAGE = "com.chrisalexanderpop.lychnikon"

    fun treeIsBlind(nodes: List<CapturedNode>): Boolean =
        nodes.none { it.text.isNotBlank() || it.contentDesc.isNotBlank() }

    fun shouldCapture(bundle: PolicyBundle, packageName: String, nodes: List<CapturedNode>): Boolean {
        if (!bundle.hasScreenWatch() || !bundle.screenWatch.enabled) return false
        if (exempt(bundle, packageName)) return false
        return treeIsBlind(nodes) || wantsPixels(bundle, packageName)
    }

    fun exempt(bundle: PolicyBundle, packageName: String): Boolean {
        if (packageName == LYCHNIKON_PACKAGE) return true
        val flows = watchedFlows(bundle)
        return flows.isNotEmpty() && flows.all { flow -> excepts(flow, packageName) }
    }

    fun wantsPixels(bundle: PolicyBundle, packageName: String): Boolean =
        watchedFlows(bundle).any { flow -> !excepts(flow, packageName) }

    private fun watchedFlows(bundle: PolicyBundle) =
        bundle.flowsList.filter { flow ->
            flow.enabled && (
                flow.screenWatch ||
                    flow.selectsList.any { selector ->
                        selector.extensionId == DETECT && selector.kind == "category"
                    }
                )
        }

    private fun excepts(flow: dev.lockin.proto.policy.v1.Flow, packageName: String): Boolean =
        packageName.isNotEmpty() && flow.exceptionsList.any { selector ->
            selector.kind == "app" && selector.key == packageName
        }
}
