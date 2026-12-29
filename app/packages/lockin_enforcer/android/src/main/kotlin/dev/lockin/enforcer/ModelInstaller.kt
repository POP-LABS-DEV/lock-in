package dev.lockin.enforcer

import java.io.File

/** One APK catalog, one device-protected store. Called exclusively from [ModelWorker]. */
internal class ModelInstaller(
    private val catalog: File,
    private val asset: ByteArray,
    private val weights: File,
    private val metered: () -> Boolean,
    private val download: (String, File, (Long, Long) -> Unit) -> Boolean,
    private val now: () -> Long = System::currentTimeMillis,
    private val store: WeightStore = WeightStore(weights),
) {
    private val text = asset.toString(Charsets.UTF_8)
    private val clip by lazy { ClipWeights.specs(text) }
    private val retry = File(catalog.parentFile, "models.retry")
    private var publishPending = false

    fun install(job: ModelJob): ModelResult {
        val variant = job.variant
        val plan = adultPlan(text, variant)
            ?: return ModelResult("That precision is not in the catalog.")
        val saved = if (retry.isFile) retry.readText().split(':') else emptyList()
        val until = saved.firstOrNull()?.toLongOrNull() ?: 0L
        if (job.explicit == null && until > now()) {
            return ModelResult(retryAt = minOf(until, now() + MAX_DELAY), deferred = true)
        }
        val previous = saved.getOrNull(1)?.toLongOrNull()?.coerceIn(0L, MAX_DELAY) ?: 0L
        val delay = (previous * 2).coerceIn(MIN_DELAY, MAX_DELAY)
        var label = "model"
        var deferred = false
        var required = true
        var error: String? = null
        var optional: String? = null
        store.begin()
        val stage: (String) -> Unit = {
            label = it
            job.explicit?.progress?.invoke(it, 0, 0)
        }
        val pull: (String, File) -> Boolean = { url, temp ->
            check(!job.cancelled)
            if (job.explicit == null && metered()) {
                deferred = true
                false
            } else {
                // Arm before opening a socket, so process death also backs off.
                saveRetry(delay)
                var checkAt = now() + 1_000
                download(url, temp) { written, total ->
                    check(!job.cancelled)
                    if (job.explicit == null && now() >= checkAt) {
                        checkAt = now() + 1_000
                        if (metered()) {
                            deferred = true
                            throw Metered()
                        }
                    }
                    job.explicit?.progress?.invoke(label, written, total)
                }
            }
        }
        try {
            error = installPlan(variant, text, weights, pull, ::probeSpecialist, stage, store, cleanOld = false)
            if (error == null) {
                required = false
                val specs = clip
                optional = if (specs == null) "Category files are missing from the model catalog."
                else store.install(specs, pull, stage)
            }
        } catch (failure: Exception) {
            val reason = failure.message ?: "The $label download was interrupted."
            if (required) error = reason else optional = reason
        }
        publishPending = publishPending || store.changed
        if (job.cancelled) return ModelResult("Model installation cancelled.")
        var changed = false
        if (error == null && !(deferred && job.explicit != null)) {
            changed = ScreenCatalog.refresh(asset, catalog, publishPending)
            publishPending = false
            // Never prune the current selection before the user's new config is saved.
            if (job.explicit == null) dropOtherPrecisions(weights, plan)
        }
        val next = when {
            deferred -> {
                retry.delete()
                now() + METERED_DELAY
            }
            error != null || optional != null -> saveRetry(delay)
            else -> {
                retry.delete()
                Long.MAX_VALUE
            }
        }
        return ModelResult(error, optional, changed, next, deferred)
    }

    fun prune(variant: String) {
        adultPlan(text, variant)?.let { dropOtherPrecisions(weights, it) }
    }

    private fun saveRetry(delay: Long): Long {
        val until = now() + delay
        val temp = File.createTempFile("retry-", ".tmp", retry.parentFile)
        try {
            temp.writeText("$until:$delay")
            replaceAtomic(temp, retry)
        } finally {
            temp.delete()
        }
        return until
    }

    private class Metered : RuntimeException()

    private companion object {
        const val METERED_DELAY = 60_000L
        const val MIN_DELAY = 5 * 60_000L
        const val MAX_DELAY = 6 * 60 * 60_000L
    }
}
