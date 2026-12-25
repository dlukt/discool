<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.

import { ApiError } from '$lib/api'
import Modal from '$lib/components/Modal.svelte'
import {
  fetchUserMessageHistory,
  type UserMessageHistoryEntry,
} from './moderationApi'

type Props = {
  activeGuild: string
  targetUserId: string
  targetDisplayName: string
  onClose?: () => void
}

const HISTORY_ROW_HEIGHT = 88
const VIRTUAL_OVERSCAN_PX = 176
const LOAD_MORE_THRESHOLD_PX = 120

let { activeGuild, targetUserId, targetDisplayName, onClose }: Props = $props()

let entries = $state<UserMessageHistoryEntry[]>([])
let cursor = $state<string | null>(null)
let loading = $state(false)
let loadingMore = $state(false)
let errorMessage = $state<string | null>(null)
let channelSlugFilter = $state('')
let fromFilter = $state('')
let toFilter = $state('')
let scrollTop = $state(0)
let viewportHeight = $state(320)
let listViewport = $state<HTMLDivElement | null>(null)
let requestId = 0

let totalHeight = $derived(entries.length * HISTORY_ROW_HEIGHT)
let hasMore = $derived(Boolean(cursor))
let visibleRows = $derived.by(() => {
  const start = Math.max(0, scrollTop - VIRTUAL_OVERSCAN_PX)
  const end = scrollTop + viewportHeight + VIRTUAL_OVERSCAN_PX
  return entries
    .map((entry, index) => ({
      entry,
      top: index * HISTORY_ROW_HEIGHT,
    }))
    .filter((row) => row.top + HISTORY_ROW_HEIGHT >= start && row.top <= end)
})

function messageFromError(err: unknown, fallback: string): string {
  if (err instanceof ApiError) return err.message
  if (err instanceof Error) return err.message
  return fallback
}

function mergeEntries(
  previous: UserMessageHistoryEntry[],
  next: UserMessageHistoryEntry[],
): UserMessageHistoryEntry[] {
  const byId = new Map<string, UserMessageHistoryEntry>()
  for (const item of previous) byId.set(item.id, item)
  for (const item of next) byId.set(item.id, item)
  return [...byId.values()]
}

function formatTimestamp(value: string): string {
  const parsed = new Date(value)
  if (Number.isNaN(parsed.getTime())) return value
  return parsed.toLocaleString()
}

async function loadHistory(reset: boolean): Promise<void> {
  if (!activeGuild || !targetUserId) return
  const nextRequestId = requestId + 1
  requestId = nextRequestId

  if (reset) {
    loading = true
    errorMessage = null
    scrollTop = 0
  } else {
    if (!cursor) return
    loadingMore = true
  }

  try {
    const page = await fetchUserMessageHistory(activeGuild, targetUserId, {
      limit: 50,
      cursor: reset ? null : cursor,
      channelSlug: channelSlugFilter || null,
      from: fromFilter || null,
      to: toFilter || null,
    })
    if (requestId !== nextRequestId) return
    entries = reset ? page.entries : mergeEntries(entries, page.entries)
    cursor = page.cursor
  } catch (err) {
    if (requestId !== nextRequestId) return
    errorMessage = messageFromError(err, 'Failed to load user message history.')
    if (reset) {
      entries = []
      cursor = null
    }
  } finally {
    if (requestId === nextRequestId) {
      loading = false
      loadingMore = false
    }
  }
}

function handleScroll(event: Event): void {
  const target = event.currentTarget as HTMLDivElement | null
  if (!target) return
  scrollTop = target.scrollTop
  viewportHeight = target.clientHeight || 320
  if (
    !loading &&
    !loadingMore &&
    hasMore &&
    target.scrollTop + target.clientHeight >=
      target.scrollHeight - LOAD_MORE_THRESHOLD_PX
  ) {
    void loadHistory(false)
  }
}

function openMessage(entry: UserMessageHistoryEntry): void {
  if (typeof window === 'undefined') return
  window.dispatchEvent(
    new CustomEvent('discool:open-message-history-intent', {
      detail: {
        guildSlug: activeGuild,
        channelSlug: entry.channelSlug,
        messageId: entry.id,
      },
    }),
  )
  onClose?.()
}

$effect(() => {
  if (!activeGuild || !targetUserId) return
  void channelSlugFilter
  void fromFilter
  void toFilter
  void loadHistory(true)
})

$effect(() => {
  viewportHeight = listViewport?.clientHeight || 320
})
</script>

<Modal
  title={`Message history · ${targetDisplayName}`}
  label={`Message history for ${targetDisplayName}`}
  size="lg"
  testid="user-message-history-panel"
  onclose={() => onClose?.()}
>
  <div class="mb-3 grid grid-cols-1 gap-2 md:grid-cols-3">
    <label class="space-y-1 text-xs text-muted-foreground">
      <span>Channel slug</span>
      <input
        class="field field-sm"
        type="text"
        bind:value={channelSlugFilter}
        placeholder="general"
        data-testid="user-message-history-filter-channel"
      />
    </label>
    <label class="space-y-1 text-xs text-muted-foreground">
      <span>From (RFC3339)</span>
      <input
        class="field field-sm"
        type="text"
        bind:value={fromFilter}
        placeholder="2026-03-01T00:00:00Z"
        data-testid="user-message-history-filter-from"
      />
    </label>
    <label class="space-y-1 text-xs text-muted-foreground">
      <span>To (RFC3339)</span>
      <input
        class="field field-sm"
        type="text"
        bind:value={toFilter}
        placeholder="2026-03-02T00:00:00Z"
        data-testid="user-message-history-filter-to"
      />
    </label>
  </div>

  {#if errorMessage}
    <p
      class="notice notice-error mb-3"
      role="alert"
      data-testid="user-message-history-error"
    >
      {errorMessage}
    </p>
  {/if}

  {#if loading && entries.length === 0}
    <p class="text-xs text-muted-foreground" data-testid="user-message-history-loading">
      Loading user message history…
    </p>
  {:else if entries.length === 0}
    <p class="text-xs text-muted-foreground" data-testid="user-message-history-empty">
      No messages found for this user.
    </p>
  {:else}
    <div
      class="relative h-[50dvh] overflow-y-auto"
      bind:this={listViewport}
      onscroll={handleScroll}
      data-testid="user-message-history-scroll"
    >
      <div class="relative" style:height={`${totalHeight}px`}>
        {#each visibleRows as row (row.entry.id)}
          <div
            class="absolute inset-x-0 px-0.5"
            style:top={`${row.top}px`}
              style:height={`${HISTORY_ROW_HEIGHT}px`}
          >
            <button
              type="button"
              class="flex h-full w-full flex-col items-start gap-1 rounded-lg px-3 py-2 text-left hover:bg-white/6"
              onclick={() => openMessage(row.entry)}
              data-testid={`user-message-history-row-${row.entry.id}`}
            >
              <span class="text-xs font-medium text-foreground">
                #{row.entry.channelName}
                <span class="text-muted-foreground">({row.entry.channelSlug})</span>
              </span>
              <span class="line-clamp-2 text-xs text-foreground">
                {row.entry.content || '(no content)'}
              </span>
              <span class="text-[11px] text-muted-foreground">
                {formatTimestamp(row.entry.createdAt)}
              </span>
            </button>
          </div>
        {/each}
      </div>
      {#if loadingMore}
        <p
          class="py-2 text-center text-xs text-muted-foreground"
          data-testid="user-message-history-loading-more"
        >
          Loading more…
        </p>
      {/if}
    </div>
  {/if}
</Modal>
