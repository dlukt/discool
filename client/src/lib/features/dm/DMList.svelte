<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { onMount } from 'svelte'
import Avatar from '$lib/components/Avatar.svelte'
import { routerLink } from '$lib/routerLink'
import { dmState } from './dmStore.svelte'

type Props = {
  activeDm: string | null
  onFindConversation?: () => void
}

let { activeDm, onFindConversation }: Props = $props()
let conversations = $derived(dmState.conversations)

onMount(() => {
  void dmState.ensureLoaded().catch(() => {})
})
</script>

<section
  class="flex h-full min-h-0 flex-col"
  data-testid="dm-list"
  aria-label="Direct messages"
>
  <div class="flex h-12 shrink-0 items-center border-b px-2.5">
    <button
      type="button"
      class="h-8 w-full truncate rounded-lg bg-white/6 px-2 text-sm font-medium text-foreground hover:bg-white/10"
      onclick={() => onFindConversation?.()}
    >
      Find or start a conversation
    </button>
  </div>

  <div class="min-h-0 flex-1 overflow-y-auto px-2 pt-4 pb-2">
    <h2 class="px-2 pb-1 text-sm font-medium text-muted-foreground">
      Direct Messages
    </h2>

    {#if conversations.length === 0}
      <p
        class="px-2 py-1 text-sm text-muted-foreground"
        data-testid="dm-list-empty"
      >
        No conversations yet. Open a member's profile in a guild to message
        them.
      </p>
    {:else}
      <ul class="space-y-0.5">
        {#each conversations as conversation (conversation.dmSlug)}
          {const active = $derived(activeDm === conversation.dmSlug)}
          <li>
            <a
              class={`flex h-[42px] items-center gap-3 rounded-lg px-2 ${
                active
                  ? 'bg-selected text-heading'
                  : conversation.hasUnreadActivity
                    ? 'text-heading hover:bg-white/5'
                    : 'text-muted-foreground hover:bg-white/5 hover:text-foreground'
              }`}
              href={`/dm/${conversation.dmSlug}`}
              data-testid={`dm-list-item-${conversation.dmSlug}`}
              aria-current={active ? 'page' : undefined}
              {@attach routerLink}
            >
              <Avatar
                name={conversation.participant.displayName}
                color={conversation.participant.avatarColor}
                src={conversation.participant.avatarUrl}
              />
              <span class="min-w-0 flex-1 leading-tight">
                <span class="block truncate text-base font-medium">
                  {conversation.participant.displayName}
                </span>
                {#if conversation.lastMessagePreview}
                  <span class="block truncate text-xs text-muted-foreground">
                    {conversation.lastMessagePreview}
                  </span>
                {/if}
              </span>
              {#if conversation.hasUnreadActivity}
                <span
                  class="size-2 shrink-0 rounded-full bg-heading"
                  data-testid={`dm-unread-badge-${conversation.dmSlug}`}
                ></span>
                <span class="sr-only">Unread</span>
              {/if}
            </a>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</section>
