<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Avatar from '$lib/components/Avatar.svelte'
import Icon from '$lib/components/Icon.svelte'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import { voiceState } from '$lib/features/voice/voiceStore.svelte'
import type { WsLifecycleState } from '$lib/ws/protocol'

type Props = {
  displayName: string
  connection: WsLifecycleState
  onOpenSettings: () => void
}

let { displayName, connection, onOpenSettings }: Props = $props()

const NOT_IN_VOICE = 'Join a voice channel first'

let user = $derived(identityState.session?.user ?? null)
let inVoice = $derived(voiceState.status === 'connected')
let muteLabel = $derived(voiceState.isMuted ? 'Unmute' : 'Mute')
let deafenLabel = $derived(voiceState.isDeafened ? 'Undeafen' : 'Deafen')
let status = $derived.by(() => {
  if (connection === 'connected') return { label: 'Online', dot: 'bg-positive' }
  if (connection === 'disconnected') {
    return { label: 'Offline', dot: 'bg-[#82838b]' }
  }
  return { label: 'Connecting…', dot: 'bg-warning' }
})
</script>

<section
  class="flex h-14 items-center gap-1 rounded-lg border bg-raised px-2 shadow-md"
  aria-label="Your account"
  data-testid="user-panel"
>
  <button
    type="button"
    class="flex min-w-0 flex-1 items-center gap-2 rounded-lg p-1 text-left hover:bg-white/8"
    onclick={onOpenSettings}
    aria-label={`Open profile for ${displayName}`}
  >
    <span class="relative">
      <Avatar
        name={displayName}
        color={user?.avatarColor}
        src={user?.avatarUrl}
      />
      <span
        class={`absolute -right-0.5 -bottom-0.5 size-3.5 rounded-full border-[3px] border-raised ${status.dot}`}
      ></span>
    </span>
    <span class="min-w-0 leading-tight">
      <span class="block truncate text-sm font-semibold text-heading">
        {displayName}
      </span>
      <span class="block truncate text-xs text-muted-foreground">
        {status.label}
      </span>
    </span>
  </button>

  <button
    type="button"
    class={`icon-btn ${voiceState.isMuted ? 'bg-destructive/20 text-danger' : ''}`}
    aria-label={muteLabel}
    aria-pressed={voiceState.isMuted}
    title={inVoice ? muteLabel : NOT_IN_VOICE}
    disabled={!inVoice}
    onclick={() => voiceState.toggleMute()}
  >
    <Icon name={voiceState.isMuted ? 'micOff' : 'mic'} />
  </button>
  <button
    type="button"
    class={`icon-btn ${voiceState.isDeafened ? 'bg-destructive/20 text-danger' : ''}`}
    aria-label={deafenLabel}
    aria-pressed={voiceState.isDeafened}
    title={inVoice ? deafenLabel : NOT_IN_VOICE}
    disabled={!inVoice}
    onclick={() => voiceState.toggleDeafen()}
  >
    <Icon name={voiceState.isDeafened ? 'headphonesOff' : 'headphones'} />
  </button>
  <button
    type="button"
    class="icon-btn"
    aria-label="User settings"
    title="User settings"
    onclick={onOpenSettings}
  >
    <Icon name="cog" />
  </button>
</section>
