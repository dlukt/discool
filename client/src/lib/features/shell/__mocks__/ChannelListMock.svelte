<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
type Props = {
  activeGuild: string
  activeChannel: string
  onInvitePeople?: () => void
  onOpenGuildSettings?: () => void
}

let { activeGuild, activeChannel, onInvitePeople }: Props = $props()
</script>

<aside data-testid="channel-list">
  <h2>Channels</h2>
  <span>{activeGuild}/{activeChannel}</span>
  <button type="button" onclick={onInvitePeople}>Invite people</button>
</aside>
