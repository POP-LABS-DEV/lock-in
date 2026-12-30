package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.AdultScreenInstall
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.NumericPrecision
import dev.lockin.proto.sync.v1.PolicyBundle

private val adultVariants = setOf("int8", "fp16", "fp32")
private const val DEFAULT_INTERVAL_MS = 5_000L

/**
 * Milliseconds between samples of [packageName].
 *
 * An enabled flow that selects that package, has [Flow.getScreenWatch], and a
 * non-zero `sample_interval_ms` wins. Otherwise the GCD of all enabled
 * screen-watch flows' intervals is used as the base tick. If no flows have a
 * non-zero interval, the factory default (5s) is used.
 */
internal fun captureFloorMs(bundle: PolicyBundle, packageName: String): Long {
    val flow = visionFlow(bundle, packageName)
    val flowInterval = flow?.sampleIntervalMs?.toLong() ?: 0L
    val gcd = computeScreenWatchGcd(bundle)
    return if (flowInterval != 0L) flowInterval else gcd
}

/** Computes the GCD of all enabled screen-watch flows with sample_interval_ms > 0. */
internal fun computeScreenWatchGcd(bundle: PolicyBundle): Long {
    val intervals = bundle.flowsList
        .filter { it.enabled && it.screenWatch && it.sampleIntervalMs > 0 }
        .map { it.sampleIntervalMs.toLong() }
    return if (intervals.isEmpty()) DEFAULT_INTERVAL_MS else intervals.reduce { a, b -> gcd(a, b) }
}

private fun gcd(a: Long, b: Long): Long = if (b == 0L) a else gcd(b, a % b)

/** True while an installed adult-screen extension has a screen-check rule. */
internal fun screenProtection(bundle: PolicyBundle): Boolean {
    if (adultScreenVariant(bundle) == null) return false
    return bundle.flowsList.any { flow -> flow.enabled && flow.screenWatch }
}

/**
 * The enabled screen-check rule that selects [packageName], or null.
 * An app block without [Flow.getScreenWatch] does not count.
 */
internal fun visionFlow(bundle: PolicyBundle, packageName: String): Flow? {
    if (packageName.isEmpty() || packageName in exemptCompanionPackages(bundle) || adultScreenVariant(bundle) == null) return null
    val named = bundle.flowsList.firstOrNull { flow ->
        flow.enabled && flow.screenWatch && selectsPackage(flow, packageName) && !exceptsPackage(flow, packageName)
    }
    if (named != null) return named
    return bundle.flowsList.firstOrNull { flow ->
        flow.enabled && flow.screenWatch && !hasAppSelector(flow) && !exceptsPackage(flow, packageName)
    }
}

/** int8, fp16, or fp32 when Adult screen check is installed and enabled. */
internal fun adultScreenVariant(bundle: PolicyBundle): String? {
    val installed = bundle.extensionsList.firstOrNull { ext ->
        ext.enabled && ext.hasManifest() && ext.manifest.id == ADULT_SCREEN_ID
    } ?: return null
    val variant = try {
        AdultScreenInstall.parseFrom(installed.config).variant
    } catch (_: Exception) {
        return null
    }
    return variant.takeIf { adultVariants.contains(it) }
}

/**
 * Catalog variant the scorer opens.
 *
 * fp8 is stored on the flow and scored as fp16 until an fp8 file exists.
 * A missing fp8 weight is not downloaded and does not fail the session closed.
 */
internal fun scoreVariant(precision: NumericPrecision): String = when (precision) {
    NumericPrecision.NUMERIC_PRECISION_FP8,
    NumericPrecision.NUMERIC_PRECISION_FP16,
    NumericPrecision.NUMERIC_PRECISION_UNSPECIFIED,
    NumericPrecision.UNRECOGNIZED,
    -> "fp16"
}

private fun selectsPackage(flow: Flow, packageName: String): Boolean =
    flow.selectsList.any { select ->
        select.kind == "app" && select.key == packageName
    }

private fun hasAppSelector(flow: Flow): Boolean =
    flow.selectsList.any { select -> select.kind == "app" }

private fun exceptsPackage(flow: Flow, packageName: String): Boolean =
    flow.exceptionsList.any { select -> select.kind == "app" && select.key == packageName }
