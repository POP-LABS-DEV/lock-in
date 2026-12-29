package dev.lockin.enforcer

import android.Manifest
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CalendarContract
import androidx.core.content.ContextCompat

internal data class DeviceCalendar(
    val id: String,
    val name: String,
    val writable: Boolean,
)

internal data class CalendarEntryView(
    val eventId: String,
    val title: String,
    val note: String,
    val startMs: Long,
    val endMs: Long,
    val autoLogged: Boolean,
)

internal data class CalendarSuggestionView(
    val title: String,
    val startMs: Long,
    val endMs: Long,
)

/** Reads and writes one calendar. The plan calendar is only ever queried. */
internal object CalendarStore {
    fun granted(context: Context): Boolean {
        val read = ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALENDAR)
        val write = ContextCompat.checkSelfPermission(context, Manifest.permission.WRITE_CALENDAR)
        return read == PackageManager.PERMISSION_GRANTED && write == PackageManager.PERMISSION_GRANTED
    }

    fun list(context: Context): List<DeviceCalendar> {
        if (!granted(context)) return emptyList()
        val cursor = context.contentResolver.query(
            CalendarContract.Calendars.CONTENT_URI,
            arrayOf(
                CalendarContract.Calendars._ID,
                CalendarContract.Calendars.CALENDAR_DISPLAY_NAME,
                CalendarContract.Calendars.CALENDAR_ACCESS_LEVEL,
            ),
            null,
            null,
            CalendarContract.Calendars.CALENDAR_DISPLAY_NAME,
        ) ?: return emptyList()
        cursor.use { rows ->
            val id = rows.getColumnIndexOrThrow(CalendarContract.Calendars._ID)
            val name = rows.getColumnIndexOrThrow(CalendarContract.Calendars.CALENDAR_DISPLAY_NAME)
            val access = rows.getColumnIndexOrThrow(CalendarContract.Calendars.CALENDAR_ACCESS_LEVEL)
            val out = ArrayList<DeviceCalendar>()
            while (rows.moveToNext()) {
                out += DeviceCalendar(
                    id = rows.getLong(id).toString(),
                    name = rows.getString(name).orEmpty(),
                    writable = rows.getInt(access) >= CalendarContract.Calendars.CAL_ACCESS_CONTRIBUTOR,
                )
            }
            return out
        }
    }

    fun events(
        context: Context,
        calendarId: Long,
        rangeStartMs: Long,
        rangeEndMs: Long,
    ): List<StoredCalendarEvent> {
        if (!granted(context) || rangeEndMs <= rangeStartMs) return emptyList()
        val cursor = context.contentResolver.query(
            CalendarContract.Events.CONTENT_URI,
            arrayOf(
                CalendarContract.Events._ID,
                CalendarContract.Events.TITLE,
                CalendarContract.Events.DESCRIPTION,
                CalendarContract.Events.DTSTART,
                CalendarContract.Events.DTEND,
                CalendarContract.Events.ALL_DAY,
            ),
            "${CalendarContract.Events.CALENDAR_ID}=? AND ${CalendarContract.Events.DTSTART}<? AND " +
                "(${CalendarContract.Events.DTEND}>? OR ${CalendarContract.Events.DTEND} IS NULL)",
            arrayOf(calendarId.toString(), rangeEndMs.toString(), rangeStartMs.toString()),
            "${CalendarContract.Events.DTSTART} ASC",
        ) ?: return emptyList()
        cursor.use { rows ->
            val id = rows.getColumnIndexOrThrow(CalendarContract.Events._ID)
            val title = rows.getColumnIndexOrThrow(CalendarContract.Events.TITLE)
            val description = rows.getColumnIndexOrThrow(CalendarContract.Events.DESCRIPTION)
            val start = rows.getColumnIndexOrThrow(CalendarContract.Events.DTSTART)
            val end = rows.getColumnIndexOrThrow(CalendarContract.Events.DTEND)
            val allDay = rows.getColumnIndexOrThrow(CalendarContract.Events.ALL_DAY)
            val out = ArrayList<StoredCalendarEvent>()
            while (rows.moveToNext()) {
                val startMs = rows.getLong(start)
                val endMs = if (rows.isNull(end)) startMs else rows.getLong(end)
                out += StoredCalendarEvent(
                    eventId = rows.getLong(id).toString(),
                    startMs = startMs,
                    endMs = endMs,
                    title = rows.getString(title).orEmpty(),
                    description = rows.getString(description).orEmpty(),
                    allDay = !rows.isNull(allDay) && rows.getInt(allDay) == 1,
                )
            }
            return out
        }
    }

    fun insert(
        context: Context,
        calendarId: Long,
        startMs: Long,
        endMs: Long,
        title: String,
        description: String,
    ) {
        context.contentResolver.insert(
            CalendarContract.Events.CONTENT_URI,
            values(calendarId, startMs, endMs, title, description),
        )
    }

    fun update(
        context: Context,
        calendarId: Long,
        eventId: Long,
        startMs: Long,
        endMs: Long,
        title: String,
        description: String,
    ) {
        val uri = ContentUris.withAppendedId(CalendarContract.Events.CONTENT_URI, eventId)
        context.contentResolver.update(
            uri,
            values(calendarId, startMs, endMs, title, description),
            "${CalendarContract.Events.CALENDAR_ID}=?",
            arrayOf(calendarId.toString()),
        )
    }

    private fun values(
        calendarId: Long,
        startMs: Long,
        endMs: Long,
        title: String,
        description: String,
    ): ContentValues = ContentValues().apply {
        put(CalendarContract.Events.CALENDAR_ID, calendarId)
        put(CalendarContract.Events.TITLE, title)
        put(CalendarContract.Events.DESCRIPTION, description)
        put(CalendarContract.Events.DTSTART, startMs)
        put(CalendarContract.Events.DTEND, endMs)
        put(CalendarContract.Events.EVENT_TIMEZONE, java.time.ZoneId.systemDefault().id)
        put(CalendarContract.Events.ALL_DAY, 0)
    }
}
