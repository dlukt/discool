<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Avatar from '$lib/components/Avatar.svelte'
import Icon from '$lib/components/Icon.svelte'
import {
  normalizeParticipantVolumePercent,
  PARTICIPANT_VOLUME_DEFAULT_PERCENT,
} from './participantVolume'
import type { VoiceParticipant } from './types'

type Props = {
  participant: VoiceParticipant
  showKickPlaceholder?: boolean
  onVolumeChange?: (participantUserId: string, volumePercent: number) => void
  onKickFromVoice?: (participantUserId: string) => void
}

let {
  participant,
  showKickPlaceholder = false,
  onVolumeChange,
  onKickFromVoice,
}: Props = $props()

let controlsOpen = $state(false)

let participantName = $derived(
  participant.displayName?.trim() || participant.username,
)

let currentVolumePercent = $derived(
  normalizeParticipantVolumePercent(
    participant.volumePercent ?? PARTICIPANT_VOLUME_DEFAULT_PERCENT,
  ),
)

let rowLabel = $derived.by(() => {
  const labels = [participantName, `volume ${currentVolumePercent}%`]
  if (participant.isMuted) labels.push('muted')
  if (participant.isDeafened) labels.push('deafened')
  if (participant.isSpeaking) labels.push('speaking')
  return labels.join(', ')
})

let controlContainerId = $derived(
  `voice-participant-controls-${participant.userId}`,
)

let sliderId = $derived(`voice-participant-volume-slider-${participant.userId}`)

function toggleControls(): void {
  controlsOpen = !controlsOpen
}

function handleVolumeInput(event: Event): void {
  const target = event.currentTarget as HTMLInputElement | null
  if (!target) return
  const nextVolumePercent = normalizeParticipantVolumePercent(
    Number(target.value),
  )
  onVolumeChange?.(participant.userId, nextVolumePercent)
}

function handleKickFromVoice(): void {
  onKickFromVoice?.(participant.userId)
}
</script>

<li
  class="rounded-lg hover:bg-white/4"
  data-testid={`voice-participant-${participant.userId}`}
  aria-label={rowLabel}
>
  <button
    type="button"
    class="flex w-full items-center gap-3 rounded-lg px-2 py-1 text-left"
    data-testid={`voice-participant-toggle-${participant.userId}`}
    aria-expanded={controlsOpen}
    aria-controls={controlContainerId}
    onclick={toggleControls}
  >
    <Avatar
      name={participantName}
      color={participant.avatarColor}
      src={participant.avatarUrl}
      class={`transition-shadow motion-reduce:transition-none ${
        participant.isSpeaking
          ? 'shadow-[0_0_0_2px_var(--raised),0_0_0_4px_var(--positive)] motion-reduce:shadow-none motion-reduce:outline-2 motion-reduce:outline-positive'
          : ''
      }`}
      data-testid={`voice-participant-avatar-${participant.userId}`}
    />
    <span
      class="min-w-0 flex-1 truncate text-base font-medium"
      title={`@${participant.username}`}
      data-testid={`voice-participant-name-${participant.userId}`}
    >
      {participantName}
    </span>
    <span
      class="inline-flex items-center gap-2 text-muted-foreground"
      aria-hidden="true"
    >
      {#if participant.isMuted}
        <span data-testid={`voice-participant-muted-${participant.userId}`}>
          <Icon name="micOff" class="size-4.5" />
        </span>
      {/if}
      {#if participant.isDeafened}
        <span data-testid={`voice-participant-deafened-${participant.userId}`}>
          <Icon name="headphonesOff" class="size-4.5" />
        </span>
      {/if}
      <span
        class="w-10 text-right text-xs tabular-nums"
        data-testid={`voice-participant-volume-label-${participant.userId}`}
      >
        {currentVolumePercent}%
      </span>
      <Icon name={controlsOpen ? 'chevronDown' : 'chevronRight'} class="size-4" />
    </span>
  </button>

  {#if controlsOpen}
    <div
      id={controlContainerId}
      class="flex items-center gap-3 px-2 pt-1 pb-2"
      data-testid={controlContainerId}
    >
      <Icon name="volume" class="size-4.5 text-muted-foreground" />
      <label class="sr-only" for={sliderId}>{participantName} volume</label>
      <input
        id={sliderId}
        type="range"
        min="0"
        max="200"
        step="5"
        value={currentVolumePercent}
        class="h-2 min-w-0 flex-1 cursor-pointer accent-primary"
        aria-label={`${participantName} volume`}
        aria-valuemin={0}
        aria-valuemax={200}
        aria-valuenow={currentVolumePercent}
        aria-valuetext={`${currentVolumePercent}%`}
        data-testid={sliderId}
        oninput={handleVolumeInput}
      />
      {#if showKickPlaceholder}
        <button
          type="button"
          class="btn btn-danger btn-sm"
          data-testid={`voice-participant-kick-${participant.userId}`}
          onclick={handleKickFromVoice}
        >
          Kick from voice
        </button>
      {/if}
    </div>
  {/if}
</li>
