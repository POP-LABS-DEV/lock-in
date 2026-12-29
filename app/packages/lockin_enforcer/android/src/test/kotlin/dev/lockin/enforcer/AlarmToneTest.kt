package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Test

class AlarmToneTest {
    @Test
    fun unsetAndOutOfRangeStayFull() {
        assertEquals(1f, alarmGain(0), 0.0001f)
        assertEquals(1f, alarmGain(100), 0.0001f)
        assertEquals(1f, alarmGain(-4), 0.0001f)
        assertEquals(1f, alarmGain(140), 0.0001f)
    }

    @Test
    fun aPercentIsThatFractionOfFull() {
        assertEquals(0.4f, alarmGain(40), 0.0001f)
        assertEquals(0.1f, alarmGain(10), 0.0001f)
    }

    @Test
    fun theStreamSitsAtThatFractionOfItsMaximum() {
        assertEquals(15, alarmStreamLevel(15, 100))
        assertEquals(15, alarmStreamLevel(15, 0))
        assertEquals(4, alarmStreamLevel(15, 30))
        assertEquals(1, alarmStreamLevel(10, 10))
    }
}
