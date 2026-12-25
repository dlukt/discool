<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Modal from '$lib/components/Modal.svelte'
import { guildState } from '$lib/features/guild/guildStore.svelte'
import {
  GUILD_PERMISSION_CATALOG,
  hasGuildPermission,
} from '$lib/features/guild/permissions'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import { createVoiceKick } from '$lib/features/moderation/moderationApi'
import { toastState } from '$lib/feedback/toastStore.svelte'
import { toUserFacingError } from '$lib/feedback/userFacingError'
import type { VoiceParticipant } from './types'
import VoiceBar from './VoiceBar.svelte'
import VoicePanel from './VoicePanel.svelte'
import { voiceState } from './voiceStore.svelte'

/** The current call, wherever in the app the user is looking. */
type Props = {
  guildSlug: string
  channelSlug: string
  guildName: string
  channelName: string
}

let { guildSlug, channelSlug, guildName, channelName }: Props = $props()

const MAX_KICK_REASON_CHARS = 500
const muteMembersPermission = GUILD_PERMISSION_CATALOG.find(
  (permission) => permission.key === 'MUTE_MEMBERS',
)

let participantsOpen = $state(false)
// Holds the call it was opened for, as the user can switch with it open.
let kickTarget = $state<{
  guildSlug: string
  channelSlug: string
  participant: VoiceParticipant
} | null>(null)
let kickReason = $state('')
let kickSubmitting = $state(false)
let kickError = $state<string | null>(null)

let participants = $derived(voiceState.activeChannelParticipants())
let canKick = $derived.by(() => {
  if (guildState.bySlug(guildSlug)?.isOwner) return true
  if (!muteMembersPermission) return false
  const { members, roles } = guildState.memberRoleDataForGuild(guildSlug)
  const userId = identityState.session?.user.id
  const ownRoleIds =
    members.find((member) => member.userId === userId)?.roleIds ?? []
  const permissions = roles
    .filter((role) => role.isDefault || ownRoleIds.includes(role.id))
    .reduce((mask, role) => mask | role.permissionsBitflag, 0)
  return hasGuildPermission(permissions, muteMembersPermission)
})

$effect(() => {
  if (!kickTarget) return
  const { userId } = kickTarget.participant
  if (
    kickTarget.guildSlug === guildSlug &&
    kickTarget.channelSlug === channelSlug &&
    participants.some((participant) => participant.userId === userId)
  ) {
    return
  }
  kickTarget = null
})

function openKickDialog(participantUserId: string): void {
  if (!canKick || kickSubmitting) return
  const participant = participants.find(
    (entry) => entry.userId === participantUserId,
  )
  if (!participant) return
  kickTarget = { guildSlug, channelSlug, participant }
  kickReason = ''
  kickError = null
}

function closeKickDialog(): void {
  if (kickSubmitting) return
  kickTarget = null
}

async function submitKick(): Promise<void> {
  if (!kickTarget || kickSubmitting) return
  const reason = kickReason.trim()
  if (!reason) {
    kickError = 'Reason is required.'
    return
  }
  if (reason.length > MAX_KICK_REASON_CHARS) {
    kickError = `Reason must be ${MAX_KICK_REASON_CHARS} characters or less.`
    return
  }

  kickSubmitting = true
  kickError = null
  try {
    await createVoiceKick(kickTarget.guildSlug, {
      targetUserId: kickTarget.participant.userId,
      channelSlug: kickTarget.channelSlug,
      reason,
    })
    toastState.show({ variant: 'success', message: 'User kicked from voice' })
    kickTarget = null
  } catch (error) {
    kickError = toUserFacingError(
      error,
      'Failed to kick user from voice.',
    ).message
  } finally {
    kickSubmitting = false
  }
}
</script>

{#if participantsOpen}
  <div class="max-h-[40dvh] overflow-y-auto rounded-lg shadow-md">
    <VoicePanel
      channelName={channelName}
      participants={participants}
      canModerateVoiceParticipants={canKick}
      onParticipantVolumeChange={(participantUserId, volumePercent) => {
        voiceState.setParticipantVolume(participantUserId, volumePercent)
      }}
      onKickFromVoice={openKickDialog}
    />
  </div>
{/if}

<VoiceBar
  guildName={guildName}
  channelName={channelName}
  connectionState={voiceState.status}
  isMuted={voiceState.isMuted}
  isDeafened={voiceState.isDeafened}
  isParticipantsOpen={participantsOpen}
  onToggleParticipants={() => {
    participantsOpen = !participantsOpen
  }}
  onToggleMute={() => voiceState.toggleMute()}
  onDisconnect={() => voiceState.disconnect()}
/>

{#if kickTarget}
  {const kickName = $derived(
    kickTarget.participant.displayName ?? kickTarget.participant.username,
  )}
  <Modal
    title={`Kick ${kickName}`}
    label={`Kick ${kickName} from voice`}
    description="Provide a reason before disconnecting this user from the voice channel."
    testid="voice-kick-dialog"
    onclose={closeKickDialog}
  >
    <label class="block space-y-1.5">
      <span class="text-sm font-medium">Reason</span>
      <textarea
        class="field min-h-24"
        bind:value={kickReason}
        data-testid="voice-kick-reason-input"
        maxlength={MAX_KICK_REASON_CHARS}
        placeholder="Required moderation reason"
      ></textarea>
    </label>
    {#if kickError}
      <p class="mt-2 text-sm text-danger" data-testid="voice-kick-error">
        {kickError}
      </p>
    {/if}
    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeKickDialog}
        disabled={kickSubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void submitKick()}
        disabled={kickSubmitting}
        data-testid="voice-kick-submit-button"
      >
        {kickSubmitting ? 'Kicking...' : 'Kick from voice'}
      </button>
    {/snippet}
  </Modal>
{/if}
