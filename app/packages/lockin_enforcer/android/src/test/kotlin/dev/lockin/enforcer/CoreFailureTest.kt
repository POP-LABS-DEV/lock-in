package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.lockin_ffi.CoreException

class CoreFailureTest {
    @Test
    fun editChallengeTransitionUnwrapsReasonWithoutUniFfiPrefix() {
        val payload = "edit-1\nLOOSEN\n0\nweb\nAllow browsers that have no Lock-In extension."
        val failure = coreFailure(CoreException.Transition(reason = "EDIT_CHALLENGE\n$payload"))
        assertEquals("EDIT_CHALLENGE", failure.code)
        assertEquals(payload, failure.message)
    }

    @Test
    fun missingGrantTransitionMapsToMissingGrantCode() {
        val failure = coreFailure(CoreException.Transition(reason = "LOWER:MISSING_GRANT"))
        assertEquals("MISSING_GRANT", failure.code)
        assertEquals("LOWER:MISSING_GRANT", failure.message)
    }

    @Test
    fun plainTransitionMapsToRefusedWithoutReasonPrefix() {
        val failure = coreFailure(CoreException.Transition(reason = "edit_pending"))
        assertEquals("refused", failure.code)
        assertEquals("edit_pending", failure.message)
    }

    @Test
    fun decodeErrorIncludesKindAndReason() {
        val failure = coreFailure(CoreException.Decode(kind = "WebConfig", reason = "truncated"))
        assertEquals("refused", failure.code)
        assertEquals("WebConfig: truncated", failure.message)
    }
}
