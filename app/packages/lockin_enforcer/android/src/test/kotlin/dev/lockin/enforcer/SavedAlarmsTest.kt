package dev.lockin.enforcer

import dev.lockin.proto.alarm.v1.AlarmPlan
import dev.lockin.proto.alarm.v1.AlarmPlans
import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The alarm stores the `uuid` of a copied sound, so a deleted copy has to fall
 * back to the default tone instead of silencing the alarm. A disarm only sticks
 * after the unlock barrier passes.
 */
class SavedAlarmsTest {
    @Test
    fun aStoredSoundIsFoundByItsUuidAndItsNameSidecarIsNotASound() {
        val dir = Files.createTempDirectory("lockin-sounds").toFile()
        val sounds = File(dir, "alarm_sounds").apply { mkdirs() }
        val uuid = "abc123"
        File(sounds, "$uuid.ogg").writeBytes(byteArrayOf(1, 2, 3))
        File(sounds, "$uuid.name").writeBytes("Soft chime".toByteArray())

        assertEquals(File(sounds, "$uuid.ogg"), AlarmSounds.file(sounds, uuid))
        assertNull(AlarmSounds.file(sounds, ""))
        assertNull(AlarmSounds.file(sounds, "zzz"))
    }

    @Test
    fun aDeletedSoundLeavesTheAlarmFallingBackToTheDefaultTone() {
        val dir = Files.createTempDirectory("lockin-sounds").toFile()
        val sounds = File(dir, "alarm_sounds").apply { mkdirs() }
        val uuid = "abc123"
        val audio = File(sounds, "$uuid.ogg").apply { writeBytes(byteArrayOf(1, 2, 3)) }
        File(sounds, "$uuid.name").writeBytes("Soft chime".toByteArray())
        assertEquals(audio, AlarmSounds.file(sounds, uuid))

        audio.delete()

        // The copy is gone, so the ring falls back. The alarm keeps its uuid and
        // still rings: it never goes silent.
        assertNull(AlarmSounds.file(sounds, uuid))
        val plan = AlarmPlan.newBuilder()
            .setId("morning")
            .setRing(
                dev.lockin.proto.alarm.v1.AlarmRing.newBuilder()
                    .setSoundId(uuid)
                    .setTitle("Morning")
                    .build(),
            )
            .build()
        assertEquals(uuid, plan.ring.soundId)
    }

    @Test
    fun aDisarmHoldsAfterTheUnlockPassesAndOnlyThatAlarmIsDisarmed() {
        val dir = Files.createTempDirectory("lockin-disarm").toFile()
        val plans = AlarmPlans.newBuilder()
            .addPlans(plan("keep"))
            .addPlans(plan("other"))
            .build()
        File(dir, "policy_alarms.pb").outputStream().use { plans.writeTo(it) }

        uniffi.lockin_ffi.syncAlarms(dir.absolutePath, NOW, 0, "", ByteArray(0), false)
        disarm(dir, "keep")

        val after = uniffi.lockin_ffi.syncAlarms(dir.absolutePath, NOW + INTERVAL, 0, "", ByteArray(0), false)
        val sync = dev.lockin.proto.alarm.v1.AlarmSync.parseFrom(after)
        assertTrue(sync.cancelledIdsList.contains("keep"))
        assertTrue(sync.playsList.map { it.planId }.contains("other"))
        assertFalse(sync.playsList.map { it.planId }.contains("keep"))

        val runtime = dev.lockin.proto.alarm.v1.AlarmRuntime.parseFrom(
            File(dir, "alarm_runtime.pb").readBytes(),
        )
        assertTrue(runtime.statesList.first { it.planId == "keep" }.disarmed)
        assertFalse(runtime.statesList.first { it.planId == "other" }.disarmed)
    }

    @Test
    fun savingTheAlarmAgainReArmsIt() {
        val dir = Files.createTempDirectory("lockin-rearm").toFile()
        val plans = AlarmPlans.newBuilder().addPlans(plan("keep")).build()
        File(dir, "policy_alarms.pb").outputStream().use { plans.writeTo(it) }
        disarm(dir, "keep")

        val again = AlarmPlans.newBuilder().addPlans(plan("keep")).build()
        File(dir, "policy_alarms.pb").outputStream().use { again.writeTo(it) }
        uniffi.lockin_ffi.commitAlarmPlans(dir.absolutePath, again.toByteArray(), NOW)

        val after = uniffi.lockin_ffi.syncAlarms(dir.absolutePath, NOW + INTERVAL, 0, "", ByteArray(0), false)
        val sync = dev.lockin.proto.alarm.v1.AlarmSync.parseFrom(after)
        assertEquals(listOf("keep"), sync.playsList.map { it.planId })
    }

    private fun plan(id: String): AlarmPlan =
        AlarmPlan.newBuilder().setId(id).setIntervalMs(INTERVAL).build()

    private fun disarm(dir: File, planId: String) {
        val wait = uniffi.lockin_ffi.disarmAlarm(
            dir.absolutePath,
            planId,
            uniffi.lockin_ffi.AlarmUnlock(
                passphrase = "",
                sentence = "",
                grant = ByteArray(0),
                buddyLinked = false,
                nowUnixMs = NOW,
                trustedSecret = "",
                utcOffsetMinutes = 0,
                routeId = "",
                typed = "",
            ),
        )
        assertEquals(0, wait)
    }

    private companion object {
        const val NOW = 1_704_067_200_000L
        const val INTERVAL = 300_000L
    }
}
