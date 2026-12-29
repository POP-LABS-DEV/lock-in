package dev.lockin.enforcer

import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.proto.moment.v1.BlockMoment
import dev.lockin.proto.moment.v1.MomentChoice
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.Verdict

/** What the overlay draws. Null means the overlay stays hidden. */
internal data class BlockCopy(
    val flowId: String,
    val explanation: String,
    val futureYou: String = "",
    val choices: List<MomentChoice> = emptyList(),
    val launchPackage: String = "",
    val dismiss: Boolean = false,
    val appId: String = "",
    val origin: String = "",
    val contributing: List<String> = emptyList(),
    val isFriction: Boolean = false,
    val isWarn: Boolean = false,
    val endsAtUnixMs: Long = 0L,
    val isRedirect: Boolean = false,
    val isHideSurface: Boolean = false,
    val isDisplayFilter: Boolean = false,
    val grayscale: Boolean = false,
    val dimPercent: Int = 0,
    val muteNotifications: Boolean = false,
    val stopMedia: Boolean = false,
    val abandonAudioFocus: Boolean = false,
    val suspendPackage: Boolean = false,
    val lockoutRestOfDay: Boolean = false,
    val isAlarm: Boolean = false,
    val alarmSoundId: String = "",
    val alarmVolumePercent: Int = 100,
    val alarmTitle: String = "",
    val alarmBody: String = "",
) {
    companion object {
        fun fromVerdict(bytes: ByteArray): BlockCopy? {
            val verdict = try {
                Verdict.parseFrom(bytes)
            } catch (_: InvalidProtocolBufferException) {
                return null
            }
            if (verdict.decision != Decision.DECISION_BLOCK &&
                verdict.decision != Decision.DECISION_FRICTION &&
                verdict.decision != Decision.DECISION_WARN
            ) {
                return null
            }
            if (verdict.hasStep() &&
                !verdict.step.hasBlock() &&
                !verdict.step.hasReflect() &&
                !verdict.step.hasWhyPrompt() &&
                !verdict.step.hasDelay() &&
                !verdict.step.hasWarn() &&
                !verdict.step.hasRedirect() &&
                !verdict.step.hasHideSurface() &&
                !verdict.step.hasDisplayFilter() &&
                !verdict.step.hasPing() &&
                !verdict.step.hasStopMedia() &&
                !verdict.step.hasAlarm()
            ) {
                return null
            }
            // Same lines as lockin_policy::overlay_text: explanation, then the intention.
            val text = listOf(
                verdict.explanation.headline,
                verdict.explanation.detail,
                verdict.explanation.next,
                verdict.intention.instead,
            )
                .filter { it.isNotBlank() }
                .joinToString("\n")

            val isRedirect = verdict.hasStep() && verdict.step.hasRedirect()
            val isHideSurface = verdict.hasStep() && verdict.step.hasHideSurface()
            val isDisplayFilter = verdict.hasStep() && verdict.step.hasDisplayFilter()
            val isLegacyStopMedia = verdict.hasStep() && verdict.step.hasStopMedia()
            val isBlockStep = verdict.hasStep() && verdict.step.hasBlock()
            val primaryAlarm = if (verdict.hasStep() && verdict.step.hasAlarm()) verdict.step.alarm else null
            val secondaryAlarm = verdict.secondaryStepsList.firstOrNull { it.hasAlarm() }?.alarm
            val alarmAction = primaryAlarm ?: secondaryAlarm
            val secondaryStopMedia = verdict.secondaryStepsList.any {
                it.hasStopMedia() || (it.hasBlock() && (it.block.stopMedia || it.block.abandonAudioFocus))
            }
            val secondaryAbandonFocus = verdict.secondaryStepsList.any {
                (it.hasStopMedia() && it.stopMedia.abandonFocus) ||
                    (it.hasBlock() && it.block.abandonAudioFocus)
            }
            val blockStopMedia = isBlockStep &&
                (verdict.step.block.stopMedia || verdict.step.block.abandonAudioFocus)
            val isStopMedia = isLegacyStopMedia || blockStopMedia || secondaryStopMedia

            val isFriction = verdict.decision == Decision.DECISION_FRICTION ||
                (verdict.hasStep() && (verdict.step.hasReflect() || verdict.step.hasWhyPrompt() || verdict.step.hasDelay() || verdict.step.hasPing() || isDisplayFilter))
            val isWarn = verdict.decision == Decision.DECISION_WARN ||
                (verdict.hasStep() && verdict.step.hasWarn())

            val dismiss = when {
                isFriction || isWarn || isRedirect || isHideSurface || isDisplayFilter || primaryAlarm != null -> false
                isBlockStep -> verdict.step.block.dismiss
                else -> verdict.explanation.detail == "close"
            }
            val endsAtUnixMs = if (isFriction) verdict.endsAtUnixMs else 0L

            val launchPackage = if (isRedirect) redirectTargetPackage(verdict) else ""
            val grayscale = if (isDisplayFilter) verdict.step.displayFilter.grayscale else false
            val dimPercent = if (isDisplayFilter) verdict.step.displayFilter.dimPercent else 0
            val muteNotifications = if (isDisplayFilter) verdict.step.displayFilter.muteNotifications else false
            val stopMedia = isStopMedia
            val abandonAudioFocus = when {
                isBlockStep && verdict.step.block.abandonAudioFocus -> true
                isLegacyStopMedia -> verdict.step.stopMedia.abandonFocus
                secondaryAbandonFocus -> true
                else -> false
            }
            val suspendPackage = isBlockStep && verdict.step.block.suspendPackage
            val lockoutRestOfDay = isBlockStep && verdict.step.block.lockoutRestOfDay

            val also = verdict.contributingFlowIdsList.filter { id ->
                id.isNotBlank() && id != verdict.flowId
            }
            return BlockCopy(
                flowId = verdict.flowId,
                explanation = text,
                launchPackage = launchPackage,
                dismiss = dismiss,
                contributing = also,
                isFriction = isFriction,
                isWarn = isWarn,
                endsAtUnixMs = endsAtUnixMs,
                isRedirect = isRedirect,
                isHideSurface = isHideSurface,
                isDisplayFilter = isDisplayFilter,
                grayscale = grayscale,
                dimPercent = dimPercent,
                muteNotifications = muteNotifications,
                stopMedia = stopMedia,
                abandonAudioFocus = abandonAudioFocus,
                suspendPackage = suspendPackage,
                lockoutRestOfDay = lockoutRestOfDay,
                isAlarm = alarmAction != null,
                alarmSoundId = alarmAction?.soundId.orEmpty(),
                alarmVolumePercent = alarmAction?.volumePercent?.takeIf { it > 0 } ?: 100,
                alarmTitle = if (alarmAction != null) {
                    alarmAction.title.ifBlank { verdict.explanation.headline }
                } else {
                    ""
                },
                alarmBody = if (alarmAction != null) {
                    alarmAction.body.ifBlank { verdict.explanation.detail }
                } else {
                    ""
                },
            )
        }

        /** A decode failure keeps [base]: the sentence, and no buttons. */
        fun withMoment(base: BlockCopy, bytes: ByteArray): BlockCopy {
            if (bytes.isEmpty()) return base
            val moment = try {
                BlockMoment.parseFrom(bytes)
            } catch (_: InvalidProtocolBufferException) {
                return base
            }
            return base.copy(
                futureYou = moment.futureYou,
                choices = moment.choicesList.filter { choice ->
                    choice != MomentChoice.MOMENT_CHOICE_UNSPECIFIED &&
                        choice != MomentChoice.UNRECOGNIZED
                },
                launchPackage = if (base.launchPackage.isNotBlank()) base.launchPackage else launchPackage(moment),
                appId = moment.appId.ifBlank { base.appId },
            )
        }

        private fun redirectTargetPackage(verdict: Verdict): String {
            if (!verdict.hasStep() || !verdict.step.hasRedirect()) return ""
            val redirect = verdict.step.redirect
            if (!redirect.hasTarget()) return ""
            val target = redirect.target
            return if (target.kind.isEmpty() || target.kind == "app") {
                target.key
            } else {
                target.paramsMap["package"] ?: target.key
            }
        }

        private fun launchPackage(moment: BlockMoment): String {
            if (!moment.hasVerdict()) return ""
            val verdict = moment.verdict
            if (!verdict.hasIntention() || !verdict.intention.hasLaunch()) return ""
            val launch = verdict.intention.launch
            return if (launch.kind == "app") launch.key else ""
        }
    }
}
