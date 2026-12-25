<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.

import { ApiError } from '$lib/api'
import Modal from '$lib/components/Modal.svelte'

import { createInvite, listInvites, revokeInvite } from './guildApi'
import { guildState } from './guildStore.svelte'
import type { GuildInvite, InviteType } from './types'

type Props = {
  open: boolean
  guildSlug: string
  onClose?: () => void | Promise<void>
}

let { open, guildSlug, onClose }: Props = $props()
let guild = $derived(guildState.bySlug(guildSlug))
let canManageInvites = $derived(guildState.can(guildSlug, 'MANAGE_INVITES'))

let inviteType = $state<InviteType>('reusable')
let invites = $state<GuildInvite[]>([])
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let loading = $state(false)
let generating = $state(false)
let revokingCode = $state<string | null>(null)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let errorMessage = $state<string | null>(null)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let statusMessage = $state<string | null>(null)

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function formatInviteDate(value: string): string {
  const timestamp = Date.parse(value)
  if (Number.isNaN(timestamp)) return value
  return new Date(timestamp).toLocaleString()
}

function toInviteLink(invite: GuildInvite): string {
  if (typeof window === 'undefined') return invite.inviteUrl
  const url = new URL(invite.inviteUrl, window.location.origin)
  if (guild?.name) {
    url.searchParams.set('guild_name', guild.name)
  }
  return url.toString()
}

async function loadInvites() {
  if (!canManageInvites) return
  loading = true
  errorMessage = null
  try {
    invites = await listInvites(guildSlug)
  } catch (err) {
    if (err instanceof ApiError) {
      errorMessage = err.message
    } else if (err instanceof Error) {
      errorMessage = err.message
    } else {
      errorMessage = 'Failed to load invites.'
    }
  } finally {
    loading = false
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleGenerateInvite() {
  if (generating || !canManageInvites) return
  errorMessage = null
  statusMessage = null
  generating = true
  try {
    const created = await createInvite(guildSlug, { type: inviteType })
    invites = [
      created,
      ...invites.filter((invite) => invite.code !== created.code),
    ]
  } catch (err) {
    if (err instanceof ApiError) {
      errorMessage = err.message
    } else if (err instanceof Error) {
      errorMessage = err.message
    } else {
      errorMessage = 'Failed to generate invite.'
    }
  } finally {
    generating = false
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleCopyInvite(invite: GuildInvite) {
  errorMessage = null
  statusMessage = null
  try {
    await navigator.clipboard.writeText(toInviteLink(invite))
    statusMessage = 'Invite link copied'
  } catch {
    errorMessage = 'Failed to copy invite link.'
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleRevokeInvite(invite: GuildInvite) {
  if (!canManageInvites || revokingCode) return
  errorMessage = null
  statusMessage = null
  revokingCode = invite.code
  try {
    await revokeInvite(guildSlug, invite.code)
    invites = invites.filter((item) => item.code !== invite.code)
  } catch (err) {
    if (err instanceof ApiError) {
      errorMessage = err.message
    } else if (err instanceof Error) {
      errorMessage = err.message
    } else {
      errorMessage = 'Failed to revoke invite.'
    }
  } finally {
    revokingCode = null
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleClose() {
  await onClose?.()
}

$effect(() => {
  if (!open) return
  void loadInvites()
})

$effect(() => {
  if (open) return
  invites = []
  inviteType = 'reusable'
  loading = false
  generating = false
  revokingCode = null
  errorMessage = null
  statusMessage = null
})
</script>

{#if open}
  <Modal
    title="Invite people"
    description={guild ? `Share a link to ${guild.name}` : undefined}
    size="md"
    closeLabel="Close invite modal"
    onclose={() => void handleClose()}
  >
    {#if !guild}
      <p class="notice notice-error">
        Guild not found.
      </p>
    {:else if !canManageInvites}
      <p class="notice notice-error">
        You need the Manage invites permission to manage guild invites.
      </p>
    {:else}
      {#if statusMessage}
        <p class="notice notice-success mb-3" aria-live="polite">
          {statusMessage}
        </p>
      {:else}
        <p class="sr-only" aria-live="polite"></p>
      {/if}

      {#if errorMessage}
        <p class="notice notice-error mb-3" role="alert">
          {errorMessage}
        </p>
      {/if}

      <div class="mb-6 flex items-end gap-3">
        <div class="space-y-1">
          <label for="invite-type" class="text-sm font-medium">Invite type</label>
          <select
            id="invite-type"
            class="field"
            bind:value={inviteType}
          >
            <option value="reusable">Reusable</option>
            <option value="single_use">Single-use</option>
          </select>
        </div>
        <button
          type="button"
          class="btn btn-primary"
          onclick={() => void handleGenerateInvite()}
          disabled={generating}
        >
          {generating ? 'Generating...' : 'Generate invite'}
        </button>
      </div>

      <section class="space-y-2" aria-label="Active invites">
        <h3 class="text-sm font-medium text-muted-foreground">Active invites</h3>
        {#if loading}
          <p class="text-sm text-muted-foreground">Loading invites...</p>
        {:else if invites.length === 0}
          <p class="text-sm text-muted-foreground">No active invites yet.</p>
        {:else}
          <ul class="space-y-2">
            {#each invites as invite (invite.code)}
              <li
                class="rounded-lg bg-background p-3"
                data-testid={`invite-card-${invite.code}`}
              >
                <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
                  <span class="rounded bg-muted px-2 py-0.5 text-xs font-medium uppercase tracking-wide text-muted-foreground">
                    {invite.type === 'single_use' ? 'Single-use' : 'Reusable'}
                  </span>
                  <span class="text-xs text-muted-foreground">
                    {formatInviteDate(invite.createdAt)}
                  </span>
                </div>
                <p class="mb-2 truncate text-xs text-foreground">{toInviteLink(invite)}</p>
                <div class="mb-2 flex flex-wrap gap-2 text-xs text-muted-foreground">
                  <span>Created by {invite.creatorUsername}</span>
                  {#if invite.type === 'single_use'}
                    <span>
                      {#if invite.usesRemaining > 0}
                        {invite.usesRemaining} use remaining
                      {:else}
                        Invalid
                      {/if}
                    </span>
                  {/if}
                </div>
                <div class="flex gap-2">
                  <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    onclick={() => void handleCopyInvite(invite)}
                  >
                    Copy
                  </button>
                  <button
                    type="button"
                    class="btn btn-danger btn-sm"
                    onclick={() => void handleRevokeInvite(invite)}
                    disabled={revokingCode === invite.code}
                  >
                    {revokingCode === invite.code ? 'Revoking...' : 'Revoke'}
                  </button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}
  </Modal>
{/if}
