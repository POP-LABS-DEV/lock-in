package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.BlockReleaseGrant
import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.commitment.v1.GrantScope
import org.junit.Assert.assertEquals
import org.junit.Test

class EnforcementGrantsTest {
    @Test
    fun aBlockReleaseGrantIsOnTheEvalContext() {
        val grant = Grant.newBuilder()
            .setId("rel-1")
            .setStartsAtUnixMs(1)
            .setEndsAtUnixMs(50)
            .setScope(
                GrantScope.newBuilder().setBlockRelease(
                    BlockReleaseGrant.newBuilder()
                        .setFlowId("evening")
                        .setTargetKey("com.discord"),
                ),
            )
            .build()
        val ctx = WindowHit.context(
            nowUnixMs = 10,
            utcOffsetMinutes = 0,
            grants = grantsForEval(emptyList(), listOf(grant)),
        )
        val release = ctx.grantsList.single().scope.blockRelease
        assertEquals("evening", release.flowId)
        assertEquals("com.discord", release.targetKey)
    }
}
