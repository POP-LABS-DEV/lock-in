package dev.lockin.enforcer

import android.content.Context
import android.net.ConnectivityManager
import android.util.Log
import java.io.IOException

/** Application lifetime: a service restart must not create a second downloader. */
internal class ScreenModels private constructor(private val context: Context) {
    private val installer by lazy {
        val catalog = ScreenFiles.catalog(context)
        val asset = try {
            context.assets.open("models.toml").use { it.readBytes() }
        } catch (_: IOException) {
            catalog.readBytes()
        }
        ModelInstaller(
            catalog, asset, ScreenFiles.weights(context),
            metered = {
                runCatching {
                    val manager = context.getSystemService(ConnectivityManager::class.java)
                    manager?.activeNetwork == null || manager.isActiveNetworkMetered
                }.getOrDefault(true)
            },
            download = { url, temp, progress ->
                pullWeight(url, temp, { weightConnection(context, it) }, progress)
            },
        )
    }

    val worker = ModelWorker(
        install = { job ->
            installer.install(job).also { result ->
                if (result.deferred) {
                    Log.i(TAG, "Automatic model refresh deferred until ${result.retryAt}")
                } else {
                    result.error?.let { Log.w(TAG, it) }
                    result.optionalError?.let { Log.w(TAG, "Category matching unavailable: $it") }
                }
            }
        },
        reload = { ForegroundEnforcer.reconsider() },
        removeFiles = { AdultWeights.removeFiles(ScreenFiles.weights(context)) },
    )

    fun prune(variant: String) = installer.prune(variant)

    companion object {
        private const val TAG = "LockinWeights"
        private var instance: ScreenModels? = null

        @Synchronized
        fun get(context: Context): ScreenModels =
            instance ?: ScreenModels(context.applicationContext).also { instance = it }

        fun remove(context: Context) = get(context).worker.remove()
    }
}
