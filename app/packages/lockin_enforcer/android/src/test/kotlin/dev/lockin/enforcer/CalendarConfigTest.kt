package dev.lockin.enforcer

import com.google.protobuf.ByteString
import dev.lockin.proto.builtin.v1.CalendarConfig
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CalendarConfigTest {
    @Test
    fun missingConfigAndExtensionIsInactive() {
        val loaded = calendarSettings(PolicyBundle.getDefaultInstance())
        assertTrue(loaded is CalendarSettingsResult.Inactive)
    }

    @Test
    fun installedExtensionWithoutConfigLogsScattered() {
        val ready = calendarSettings(installed()) as CalendarSettingsResult.Ready
        assertTrue(ready.settings.logScatteredPhone)
        assertEquals(30, ready.settings.graceMinutes)
        assertEquals(15, ready.settings.minBlockMinutes)
        assertEquals(5, ready.settings.mergeGapMinutes)
        assertEquals("Scattered", ready.settings.scatteredLabel)
    }

    @Test
    fun zeroDurationsUseProductDefaults() {
        val config = CalendarConfig.newBuilder()
            .setActualsCalendarId("actuals")
            .setGraceMinutes(0)
            .setMinBlockMinutes(0)
            .setMergeGapMinutes(0)
            .setScatteredLabel("")
            .setLogScatteredPhone(false)
            .build()
        val ready = calendarSettings(
            PolicyBundle.newBuilder().setCalendar(config).build(),
        ) as CalendarSettingsResult.Ready
        assertEquals("actuals", ready.settings.actualsCalendarId)
        assertEquals(30, ready.settings.graceMinutes)
        assertEquals(15, ready.settings.minBlockMinutes)
        assertEquals(5, ready.settings.mergeGapMinutes)
        assertEquals("Scattered", ready.settings.scatteredLabel)
        assertFalse(ready.settings.logScatteredPhone)
    }

    @Test
    fun bundleCalendarWinsOverExtensionBytes() {
        val onBundle = CalendarConfig.newBuilder().setActualsCalendarId("bundle").build()
        val onExtension = CalendarConfig.newBuilder().setActualsCalendarId("extension").build()
        val bundle = installed().toBuilder()
            .setCalendar(onBundle)
            .setExtensions(
                0,
                installed().getExtensions(0).toBuilder()
                    .setConfig(ByteString.copyFrom(onExtension.toByteArray())),
            )
            .build()
        val ready = calendarSettings(bundle) as CalendarSettingsResult.Ready
        assertEquals("bundle", ready.settings.actualsCalendarId)
    }

    private fun installed(): PolicyBundle = PolicyBundle.newBuilder()
        .addExtensions(
            InstalledExtension.newBuilder()
                .setEnabled(true)
                .setManifest(ExtensionManifest.newBuilder().setId(CALENDAR_EXTENSION_ID)),
        )
        .build()
}
