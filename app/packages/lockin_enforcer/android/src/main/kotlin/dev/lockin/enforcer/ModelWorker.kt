package dev.lockin.enforcer

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

private val modelScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

internal data class ModelResult(
    val error: String? = null,
    val optionalError: String? = null,
    val changed: Boolean = false,
    val retryAt: Long = Long.MAX_VALUE,
    val deferred: Boolean = false,
)

internal class ExplicitInstall(
    val progress: (String, Long, Long) -> Unit,
    val finish: (ModelResult) -> Unit,
)

internal class ModelJob(val variant: String, @Volatile var explicit: ExplicitInstall? = null) {
    @Volatile var cancelled = false
}

/**
 * One process-wide drain. Foreground samples never queue, and a user install can join
 * the current refresh or reserve the one pending slot for a different precision.
 * The lock guards scheduling only, never downloads, callbacks, hashing or disk IO.
 */
internal class ModelWorker(
    private val install: (ModelJob) -> ModelResult,
    private val reload: () -> Unit,
    private val removeFiles: () -> Unit,
    private val now: () -> Long = System::currentTimeMillis,
    private val submit: (() -> Unit) -> Unit = { task -> modelScope.launch { task() } },
) {
    private var running = false
    private var active: ModelJob? = null
    private var pending: ModelJob? = null
    private var removing = false
    private var checkedVariant: String? = null
    private var nextCheck = 0L

    @Synchronized
    fun automatic(variant: String) {
        if (running || (variant == checkedVariant && now() < nextCheck)) return
        pending = ModelJob(variant)
        start()
    }

    @Synchronized
    fun explicit(variant: String, request: ExplicitInstall) {
        val current = active
        if (current != null && current.variant == variant && !current.cancelled) {
            current.explicit = request
            pending = null
            return
        }
        // The single foreground service represents the latest user selection.
        if (pending?.variant == variant && pending?.cancelled == false) {
            pending?.explicit = request
            return
        }
        pending = ModelJob(variant, request)
        start()
    }

    @Synchronized
    fun remove() {
        active?.cancelled = true
        pending?.cancelled = true
        removing = true
        checkedVariant = null
        start()
    }

    private fun start() {
        if (running) return
        running = true
        submit(::drain)
    }

    private fun drain() {
        while (true) {
            val job = synchronized(this) {
                when {
                    removing -> {
                        removing = false
                        null
                    }
                    pending != null -> pending.also { active = it; pending = null }
                    else -> {
                        running = false
                        return
                    }
                }
            }
            if (job == null) {
                runCatching { removeFiles() }
                continue
            }
            val result = try {
                if (job.cancelled) ModelResult() else install(job)
            } catch (error: Exception) {
                ModelResult(error.message ?: "The model could not be installed.", retryAt = now() + 60_000)
            }
            val explicit = synchronized(this) {
                active = null
                if (!job.cancelled) {
                    checkedVariant = job.variant
                    nextCheck = result.retryAt
                    // A manual request raced the final metering/backoff check.
                    if (result.deferred && job.explicit != null && pending == null) {
                        pending = job
                        return@synchronized null
                    }
                }
                job.explicit
            }
            val final = if (job.cancelled) ModelResult("Model installation cancelled.") else result
            runCatching { explicit?.finish?.invoke(final) }
            if (final.changed || (explicit != null && final.error == null)) runCatching { reload() }
        }
    }
}
