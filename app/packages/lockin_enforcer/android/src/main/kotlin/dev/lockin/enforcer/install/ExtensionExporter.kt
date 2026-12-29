package dev.lockin.enforcer.install

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

private const val XPI_MIME = "application/x-xpinstall"

/** The toast a successful export shows. */
internal const val EXPORT_SUCCESS_MESSAGE = "Exported to Downloads/lockin-firefox.xpi"

/** What [exportBundledExtension] did. [exported] is false only when nothing landed. */
internal data class ExtensionExport(val exported: Boolean, val message: String)

/**
 * Copies the bundled .xpi into the public Downloads directory so the user can
 * pick it in Firefox's "Install extension from file" dialog. The block screen
 * calls this directly; the Flutter Settings card reaches it through the pigeon
 * [dev.lockin.enforcer.EnforcerApi]. A second call overwrites the same Downloads
 * row, so re-export keeps one file with the exact name.
 *
 * shortcut: verified only by the [copyStream] unit test. Whether the Firefox
 * picker lists the entry is a device check, same as [openBundledExtension].
 */
internal fun exportBundledExtension(context: Context): ExtensionExport {
    if (!hasBundledExtension(context)) {
        return ExtensionExport(
            false,
            "The extension file is missing from this build of Lock-In. Update or reinstall the app.",
        )
    }
    val resolver = context.contentResolver
    val uri = try {
        downloadsUri(resolver)
    } catch (error: Exception) {
        null
    } ?: return ExtensionExport(false, "Could not export the extension.")
    val copied = try {
        context.assets.open(FIREFOX_XPI_ASSET).use { input ->
            resolver.openOutputStream(uri)?.use { output ->
                copyStream(input, output)
            } ?: false
        }
    } catch (error: IOException) {
        false
    }
    return if (copied) {
        ExtensionExport(true, EXPORT_SUCCESS_MESSAGE)
    } else {
        ExtensionExport(false, "Could not export the extension.")
    }
}

/** Reuses the Downloads row when it already exists, so the file name stays exact. */
private fun downloadsUri(resolver: ContentResolver): Uri? {
    val projection = arrayOf(MediaStore.MediaColumns._ID)
    resolver.query(
        MediaStore.Downloads.EXTERNAL_CONTENT_URI,
        projection,
        "${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
        arrayOf(FIREFOX_XPI_ASSET),
        null,
    )?.use { cursor ->
        if (cursor.moveToFirst()) {
            val id = cursor.getLong(cursor.getColumnIndexOrThrow(MediaStore.MediaColumns._ID))
            return Uri.withAppendedPath(
                MediaStore.Downloads.EXTERNAL_CONTENT_URI,
                id.toString(),
            )
        }
    }
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, FIREFOX_XPI_ASSET)
        put(MediaStore.MediaColumns.MIME_TYPE, XPI_MIME)
        put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
    }
    return resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
}

/** Copies [input] into [output]. True when every byte moved. */
internal fun copyStream(input: InputStream, output: OutputStream): Boolean = try {
    input.copyTo(output)
    true
} catch (error: IOException) {
    false
}
