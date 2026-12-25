<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import type { VoiceParticipant } from './types'
import VoiceParticipantRow from './VoiceParticipant.svelte'

type Props = {
  channelName: string
  participants: VoiceParticipant[]
  variant?: 'default' | 'mobile-sheet'
  canModerateVoiceParticipants?: boolean
  onParticipantVolumeChange?: (
    participantUserId: string,
    volumePercent: number,
  ) => void
  onKickFromVoice?: (participantUserId: string) => void
}

let {
  channelName,
  participants,
  variant = 'default',
  canModerateVoiceParticipants = false,
  onParticipantVolumeChange,
  onKickFromVoice,
}: Props = $props()

let occupancyAnnouncement = $derived(
  `${participants.length} ${participants.length === 1 ? 'user' : 'users'} in voice channel ${channelName}`,
)
let isMobileSheetVariant = $derived(variant === 'mobile-sheet')
</script>

<section
  class={`rounded-lg border bg-raised p-2 ${isMobileSheetVariant ? 'max-h-[40vh] overflow-y-auto' : ''}`}
  data-testid="voice-panel"
  data-variant={variant}
  aria-label={`Voice participants for ${channelName}`}
>
  <p
    class="sr-only"
    aria-live="polite"
    aria-atomic="true"
    data-testid="voice-panel-occupancy-announcement"
  >
    {occupancyAnnouncement}
  </p>
  <h3 class="px-2 py-1 text-sm font-medium text-muted-foreground">
    In voice — {participants.length}
  </h3>

  {#if participants.length === 0}
    <p class="px-2 py-1 text-sm text-muted-foreground" data-testid="voice-panel-empty">
      No participants in voice.
    </p>
  {:else}
    <ul class="space-y-0.5" data-testid="voice-panel-list">
      {#each participants as participant (participant.userId)}
        <VoiceParticipantRow
          {participant}
          showKickPlaceholder={canModerateVoiceParticipants}
          onVolumeChange={onParticipantVolumeChange}
          {onKickFromVoice}
        />
      {/each}
    </ul>
  {/if}
</section>
