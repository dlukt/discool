<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Icon from '$lib/components/Icon.svelte'
import type { IconName } from '$lib/components/icons'
import type { VoiceConnectionStatus } from './types'

type Props = {
  guildName: string
  channelName: string
  connectionState: VoiceConnectionStatus
  variant?: 'default' | 'mobile'
  isMuted: boolean
  isDeafened: boolean
  isParticipantsOpen: boolean
  onToggleParticipants: () => void
  onToggleMute: () => void
  onToggleDeafen: () => void
  onDisconnect: () => void
  onOpenSheet?: () => void
}

let {
  guildName,
  channelName,
  connectionState,
  variant = 'default',
  isMuted,
  isDeafened,
  isParticipantsOpen,
  onToggleParticipants,
  onToggleMute,
  onToggleDeafen,
  onDisconnect,
  onOpenSheet,
}: Props = $props()

let quality = $derived.by(() => {
  if (connectionState === 'connected') return 'green'
  if (connectionState === 'connecting' || connectionState === 'retrying') {
    return 'yellow'
  }
  return 'red'
})

let qualityLabel = $derived.by(() => {
  if (quality === 'green') return 'Good'
  if (quality === 'yellow') return 'Limited'
  return 'Poor'
})

let qualityClass = $derived.by(() => {
  if (quality === 'green') return 'bg-positive'
  if (quality === 'yellow') return 'bg-warning'
  return 'bg-destructive'
})

let heading = $derived.by(() => {
  if (connectionState === 'connected') return 'Voice Connected'
  return 'Connecting…'
})

let headingTone = $derived.by(() => {
  if (quality === 'green') return 'text-[#6fcf87]'
  if (quality === 'yellow') return 'text-warning'
  return 'text-danger'
})

let reconnectAnimationClass = $derived(
  connectionState === 'retrying' ? 'motion-safe:animate-pulse' : '',
)

let reconnectStatusLabel = $derived.by(() => {
  if (connectionState === 'retrying') return 'Reconnecting...'
  if (connectionState === 'failed') return 'Connection lost'
  return null
})

let reconnectStatusTone = $derived(
  connectionState === 'failed' ? 'text-danger' : 'text-muted-foreground',
)

let voiceControlAnnouncement = $derived.by(() => {
  if (connectionState !== 'connected') return 'Voice disconnected.'
  if (isDeafened) return 'Voice controls updated. Deafened and muted.'
  if (isMuted) return 'Voice controls updated. Microphone muted.'
  return 'Voice controls updated. Microphone active.'
})

const SWIPE_OPEN_THRESHOLD_PX = 40
let mobileBarPointerStartY = $state<number | null>(null)
let isMobileVariant = $derived(variant === 'mobile')

function openSheet(): void {
  onOpenSheet?.()
}

function handleMobileBarPointerDown(event: PointerEvent): void {
  if (!isMobileVariant || event.pointerType === 'mouse') return
  mobileBarPointerStartY = event.clientY
}

function handleMobileBarPointerCancel(): void {
  mobileBarPointerStartY = null
}

function handleMobileBarPointerUp(event: PointerEvent): void {
  if (!isMobileVariant || mobileBarPointerStartY === null) return
  const pointerEndY = Number.isFinite(event.clientY)
    ? event.clientY
    : mobileBarPointerStartY
  const swipeDelta = mobileBarPointerStartY - pointerEndY
  const eventTarget = event.target
  const targetElement = eventTarget instanceof HTMLElement ? eventTarget : null
  const touchedInteractiveControl = targetElement?.closest('button') !== null
  mobileBarPointerStartY = null
  if (
    swipeDelta >= SWIPE_OPEN_THRESHOLD_PX ||
    (!touchedInteractiveControl && Math.abs(swipeDelta) <= 8)
  ) {
    openSheet()
  }
}
</script>

{#snippet control(options: {
  icon: IconName
  label: string
  testid: string
  engaged: boolean
  tone: 'danger' | 'neutral'
  large?: boolean
  onclick: () => void
})}
  <button
    type="button"
    class={`inline-flex shrink-0 items-center justify-center rounded-lg transition-colors ${
      options.large ? 'size-12' : 'size-9'
    } ${
      !options.engaged
        ? 'bg-white/8 text-foreground hover:bg-white/14 hover:text-heading'
        : options.tone === 'danger'
          ? 'bg-destructive/25 text-danger hover:bg-destructive/35'
          : 'bg-white/20 text-heading'
    }`}
    onclick={options.onclick}
    aria-label={options.label}
    title={options.label}
    data-testid={options.testid}
  >
    <Icon name={options.icon} />
  </button>
{/snippet}

{#snippet muteControl(large: boolean)}
  {@render control({
    icon: isMuted ? 'micOff' : 'mic',
    label: isMuted ? 'Unmute microphone' : 'Mute microphone',
    testid: 'voice-bar-toggle-mute',
    engaged: isMuted,
    tone: 'danger',
    large,
    onclick: onToggleMute,
  })}
{/snippet}

{#snippet reconnectStatus(className: string)}
  <p
    class={className}
    data-testid="voice-bar-status"
    aria-live={connectionState === 'failed' ? 'assertive' : 'polite'}
  >
    {reconnectStatusLabel}
  </p>
{/snippet}

{#snippet announcement()}
  <p class="sr-only" aria-live="polite" data-testid="voice-bar-live">
    {voiceControlAnnouncement}
  </p>
{/snippet}

{#if isMobileVariant}
  <section
    class="touch-manipulation rounded-lg border bg-raised p-2"
    aria-label="Voice controls"
    data-testid="voice-bar"
    onpointerdown={handleMobileBarPointerDown}
    onpointerup={handleMobileBarPointerUp}
    onpointercancel={handleMobileBarPointerCancel}
  >
    <div class="flex items-center gap-2">
      {@render muteControl(true)}
      <button
        type="button"
        class="min-w-0 flex-1 rounded-lg px-2 py-1.5 text-left hover:bg-white/5"
        onclick={openSheet}
        aria-label="Open voice controls"
        data-testid="voice-bar-open-sheet"
      >
        <p
          class="truncate text-sm font-semibold text-heading"
          data-testid="voice-bar-channel"
        >
          #{channelName}
        </p>
        <p
          class="truncate text-xs text-muted-foreground"
          data-testid="voice-bar-guild"
        >
          {guildName}
        </p>
      </button>
    </div>
    {#if reconnectStatusLabel}
      {@render reconnectStatus(`mt-1 text-xs ${reconnectStatusTone}`)}
    {/if}
    {@render announcement()}
  </section>
{:else}
  <section
    class="rounded-lg border bg-raised px-3 py-2"
    aria-label="Voice controls"
    data-testid="voice-bar"
  >
    <div class="flex flex-wrap items-center gap-3">
      <Icon
        name="signal"
        class={`size-5 ${headingTone} ${reconnectAnimationClass}`}
      />
      <div class="min-w-0">
        {#if reconnectStatusLabel}
          {@render reconnectStatus(`text-sm font-semibold ${headingTone}`)}
        {:else}
          <p class={`text-sm font-semibold ${headingTone}`}>{heading}</p>
        {/if}
        <p class="flex min-w-0 gap-1 text-xs text-muted-foreground">
          <span class="truncate" data-testid="voice-bar-channel">
            #{channelName}
          </span>
          <span aria-hidden="true">/</span>
          <span class="truncate" data-testid="voice-bar-guild">{guildName}</span>
        </p>
      </div>
      <div class="ml-auto flex items-center gap-1.5 text-xs text-muted-foreground">
        <span
          class={`size-2 rounded-full ${qualityClass} ${reconnectAnimationClass}`}
          data-testid="voice-bar-quality-dot"
          data-quality={quality}
        ></span>
        <span>{qualityLabel}</span>
      </div>
      <div class="flex items-center gap-2">
        {@render control({
          icon: 'members',
          label: isParticipantsOpen
            ? 'Hide voice participants'
            : 'Show voice participants',
          testid: 'voice-bar-toggle-participants',
          engaged: isParticipantsOpen,
          tone: 'neutral',
          onclick: onToggleParticipants,
        })}
        {@render muteControl(false)}
        {@render control({
          icon: isDeafened ? 'headphonesOff' : 'headphones',
          label: isDeafened ? 'Undeafen audio' : 'Deafen audio',
          testid: 'voice-bar-toggle-deafen',
          engaged: isDeafened,
          tone: 'danger',
          onclick: onToggleDeafen,
        })}
        <button
          type="button"
          class="inline-flex h-9 w-12 items-center justify-center rounded-lg bg-destructive text-white hover:bg-[#b42831]"
          onclick={onDisconnect}
          aria-label="Disconnect from voice channel"
          title="Disconnect"
          data-testid="voice-bar-disconnect"
        >
          <Icon name="phoneHangup" />
        </button>
      </div>
    </div>
    {@render announcement()}
  </section>
{/if}
