<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
type Props = {
  mode: 'home' | 'channel' | 'dm' | 'settings' | 'admin'
  activeGuild: string
  activeChannel: string
  activeDm?: string | null
  displayName: string
  isAdmin: boolean
  showRecoveryNudge: boolean
  showVoiceControls?: boolean
  visible?: boolean
}

let { mode, visible = true }: Props = $props()
</script>

<section data-testid="message-area">
  <h2>Messages</h2>
  <span>{mode}</span>
  <span data-testid="message-area-visible">{visible}</span>
</section>
