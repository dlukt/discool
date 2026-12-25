<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { goto } from '@mateothegreat/svelte5-router'
import { onMount } from 'svelte'

import { ApiError } from '$lib/api'
import Icon from '$lib/components/Icon.svelte'
import MediaImage from '$lib/components/MediaImage.svelte'
import Modal from '$lib/components/Modal.svelte'
import { dmState } from '$lib/features/dm/dmStore.svelte'
import { getLastViewedChannel } from '$lib/features/identity/navigationState'

import { guildState } from './guildStore.svelte'
import type { Guild } from './types'

const MAX_ICON_BYTES = 2 * 1024 * 1024
const allowedIconTypes = new Set(['image/png', 'image/jpeg', 'image/webp'])

type Props = {
  activeGuild: string
  activeChannel: string
  mode: 'home' | 'channel' | 'dm' | 'settings' | 'admin'
}

let { activeGuild, activeChannel, mode }: Props = $props()

let guilds = $derived(guildState.guilds)
let createDialogOpen = $state(false)
let createName = $state('')
let createNameError = $state<string | null>(null)
let createError = $state<string | null>(null)
let createSubmitting = $state(false)
let selectedIcon = $state<File | null>(null)
let iconError = $state<string | null>(null)
let tooltipTop = $state(0)
let draggedGuildSlug = $state<string | null>(null)
let hasUnreadDms = $derived(dmState.hasUnreadActivity())
let homeActive = $derived(mode !== 'channel')

onMount(() => {
  void guildState.loadGuilds().catch(() => {
    // errors are surfaced in the create form or other shell views; rail can remain usable.
  })
  void dmState.ensureLoaded().catch(() => {
    // DM list remains optional if loading fails.
  })
})

function initials(value: string): string {
  const trimmed = value.trim()
  if (!trimmed) return '?'
  return trimmed.slice(0, 1).toUpperCase()
}

function validateGuildName(value: string): string | null {
  const trimmed = value.trim()
  if (!trimmed) return 'Guild name is required.'
  if (trimmed.length > 64) return 'Guild name must be 64 characters or less.'
  return null
}

function openCreateDialog() {
  createDialogOpen = true
  createName = ''
  createNameError = null
  createError = null
  selectedIcon = null
  iconError = null
}

function closeCreateDialog() {
  createDialogOpen = false
}

function onCreateNameBlur() {
  createNameError = validateGuildName(createName)
}

function onIconChange(event: Event) {
  iconError = null
  const input = event.currentTarget as HTMLInputElement | null
  const file = input?.files?.[0]
  if (!file) {
    selectedIcon = null
    return
  }

  if (!allowedIconTypes.has(file.type)) {
    selectedIcon = null
    iconError = 'Only PNG, JPEG, and WEBP images are supported.'
    return
  }

  if (file.size > MAX_ICON_BYTES) {
    selectedIcon = null
    iconError = 'Guild icon image must be 2 MB or smaller.'
    return
  }

  selectedIcon = file
}

async function handleCreateSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (createSubmitting) return

  createError = null
  createNameError = validateGuildName(createName)
  if (createNameError || iconError) return

  createSubmitting = true
  try {
    const guild = await guildState.createGuild(
      { name: createName.trim() },
      selectedIcon,
    )
    closeCreateDialog()
    await goto(`/${guild.slug}/${guild.defaultChannelSlug}`)
  } catch (err) {
    if (err instanceof ApiError) {
      createError = err.message
    } else if (err instanceof Error) {
      createError = err.message
    } else {
      createError = 'Failed to create guild.'
    }
  } finally {
    createSubmitting = false
  }
}

// The rail scrolls, which clips anything overflowing it sideways, so tooltips
// are `fixed` and need the hovered icon's viewport position.
function positionTooltip(event: Event): void {
  const target = event.currentTarget
  if (!(target instanceof HTMLElement)) return
  const { top, height } = target.getBoundingClientRect()
  tooltipTop = top + height / 2
}

function resolveTargetChannel(guild: Guild): string {
  return (
    getLastViewedChannel(guild.slug) ??
    guild.lastViewedChannelSlug ??
    guild.defaultChannelSlug ??
    activeChannel
  )
}

async function goToGuild(guild: Guild): Promise<void> {
  await goto(`/${guild.slug}/${resolveTargetChannel(guild)}`)
}

async function goHome(): Promise<void> {
  await goto('/')
}

function tooltipIdForGuild(guildSlug: string): string {
  return `guild-tooltip-${guildSlug}`
}

function focusGuildButtonByOffset(source: HTMLElement, offset: number): void {
  const rail = source.closest('[data-testid="guild-rail"]')
  if (!rail) return
  const guildButtons = [
    ...rail.querySelectorAll<HTMLButtonElement>(
      '[data-guild-nav-button="true"]',
    ),
  ]
  if (guildButtons.length === 0) return
  const currentIndex = guildButtons.indexOf(source as HTMLButtonElement)
  if (currentIndex < 0) return
  const targetIndex =
    (currentIndex + offset + guildButtons.length) % guildButtons.length
  guildButtons[targetIndex]?.focus()
}

function onGuildKeydown(event: KeyboardEvent, guild: Guild): void {
  const source = event.currentTarget as HTMLElement | null
  if (!source) return

  if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
    event.preventDefault()
    focusGuildButtonByOffset(source, 1)
    return
  }
  if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
    event.preventDefault()
    focusGuildButtonByOffset(source, -1)
    return
  }
  if (event.key === 'Enter') {
    event.preventDefault()
    void goToGuild(guild)
  }
}

function resolveDraggedGuildSlug(event: DragEvent): string | null {
  return draggedGuildSlug ?? event.dataTransfer?.getData('text/plain') ?? null
}

function onGuildDragStart(event: DragEvent, guildSlug: string): void {
  draggedGuildSlug = guildSlug
  event.dataTransfer?.setData('text/plain', guildSlug)
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move'
  }
}

function onGuildDragOver(event: DragEvent): void {
  const sourceSlug = resolveDraggedGuildSlug(event)
  if (!sourceSlug) return
  event.preventDefault()
  if (event.dataTransfer) {
    event.dataTransfer.dropEffect = 'move'
  }
}

function persistGuildOrder(sourceSlug: string, targetSlug: string): void {
  const slugs = guilds.map((guild) => guild.slug)
  const sourceIndex = slugs.indexOf(sourceSlug)
  const targetIndex = slugs.indexOf(targetSlug)
  if (sourceIndex < 0 || targetIndex < 0 || sourceIndex === targetIndex) return
  const [moved] = slugs.splice(sourceIndex, 1)
  slugs.splice(targetIndex, 0, moved)
  guildState.setGuildOrder(slugs)
}

function onGuildDrop(event: DragEvent, targetSlug: string): void {
  event.preventDefault()
  const sourceSlug = resolveDraggedGuildSlug(event)
  draggedGuildSlug = null
  if (!sourceSlug || sourceSlug === targetSlug) return
  persistGuildOrder(sourceSlug, targetSlug)
}

function onGuildDragEnd(): void {
  draggedGuildSlug = null
}
</script>

{#snippet pill(active: boolean, unread: boolean, testid?: string)}
  <span
    class={`absolute left-0 w-1 rounded-r-full bg-heading transition-[height] duration-150 motion-reduce:transition-none ${
      active
        ? 'h-10'
        : unread
          ? 'h-2 group-hover:h-5 group-has-focus-visible:h-5'
          : 'h-0 group-hover:h-5 group-has-focus-visible:h-5'
    }`}
    data-testid={testid}
    aria-hidden="true"
  ></span>
{/snippet}

{#snippet tooltip(id: string, text: string)}
  <span
    {id}
    class="pointer-events-none invisible fixed left-[76px] z-40 -translate-y-1/2 rounded-md border bg-popover px-3 py-2 text-sm font-semibold whitespace-nowrap text-heading shadow-lg group-hover:visible group-has-focus-visible:visible"
    style:top={`${tooltipTop}px`}
    role="tooltip"
  >
    {text}
  </span>
{/snippet}

<div
  class="flex h-full w-full flex-col items-center overflow-y-auto pb-2 [scrollbar-width:none]"
  data-testid="guild-rail"
>
  <div
    class="group relative flex w-full shrink-0 items-center justify-center py-1"
    role="presentation"
    onmouseenter={positionTooltip}
    onfocusin={positionTooltip}
  >
    {@render pill(homeActive, hasUnreadDms)}
    <button
      type="button"
      class={`relative inline-flex size-10 items-center justify-center rounded-xl transition-colors ${
        homeActive
          ? 'bg-primary text-white'
          : 'bg-white/6 text-foreground hover:bg-primary hover:text-white'
      }`}
      aria-label="Home"
      aria-describedby="guild-tooltip-home"
      aria-current={homeActive ? 'page' : undefined}
      data-testid="guild-rail-home"
      onclick={() => void goHome()}
    >
      <Icon name="chatGroup" class="size-6" />
      {#if hasUnreadDms}
        <span
          class="absolute -right-1 -bottom-1 size-3.5 rounded-full border-[3px] border-rail bg-destructive"
          data-testid="home-dm-unread-badge"
        ></span>
      {/if}
    </button>
    {@render tooltip('guild-tooltip-home', 'Direct Messages')}
  </div>

  <hr class="my-1 w-8 shrink-0 border-t border-white/12" />

  <nav class="flex w-full flex-col items-center" aria-label="Guild navigation">
    <ul class="w-full">
      {#each guilds as guild (guild.slug)}
        {const active = $derived(
          mode === 'channel' && guild.slug === activeGuild,
        )}
        <li
          class="group relative flex w-full items-center justify-center py-1"
          draggable={true}
          ondragstart={(event) => onGuildDragStart(event, guild.slug)}
          ondragover={onGuildDragOver}
          ondrop={(event) => onGuildDrop(event, guild.slug)}
          ondragend={onGuildDragEnd}
          onmouseenter={positionTooltip}
          onfocusin={positionTooltip}
        >
          {@render pill(
            active,
            Boolean(guild.hasUnreadActivity),
            active ? `guild-active-indicator-${guild.slug}` : undefined,
          )}
          <button
            type="button"
            class={`inline-flex size-10 items-center justify-center overflow-hidden rounded-xl text-base font-medium transition-colors ${
              active
                ? 'bg-primary text-white'
                : 'bg-white/6 text-foreground hover:bg-primary hover:text-white'
            }`}
            data-guild-nav-button="true"
            aria-label={guild.name}
            aria-describedby={tooltipIdForGuild(guild.slug)}
            aria-current={active ? 'page' : undefined}
            onclick={() => void goToGuild(guild)}
            onkeydown={(event) => onGuildKeydown(event, guild)}
          >
            {#if guild.iconUrl}
              <MediaImage
                src={guild.iconUrl}
                alt=""
                class="size-full object-cover"
                draggable={false}
              >
                {#snippet fallback()}{initials(guild.name)}{/snippet}
              </MediaImage>
            {:else}
              {initials(guild.name)}
            {/if}
          </button>

          {#if guild.hasUnreadActivity}
            <span
              class="sr-only"
              data-testid={`guild-unread-badge-${guild.slug}`}
            >
              {guild.name} has unread activity
            </span>
          {/if}

          {@render tooltip(tooltipIdForGuild(guild.slug), guild.name)}
        </li>
      {/each}
    </ul>
  </nav>

  <div
    class="group relative flex w-full shrink-0 items-center justify-center py-1"
    role="presentation"
    onmouseenter={positionTooltip}
    onfocusin={positionTooltip}
  >
    <button
      type="button"
      class="inline-flex size-10 items-center justify-center rounded-xl bg-white/6 text-foreground transition-colors hover:bg-positive hover:text-white"
      aria-label="Create guild"
      aria-describedby="guild-tooltip-create"
      onclick={openCreateDialog}
    >
      <Icon name="plusCircle" />
    </button>
    {@render tooltip('guild-tooltip-create', 'Create a guild')}
  </div>
</div>

{#if createDialogOpen}
  <Modal
    title="Create your guild"
    label="Create Guild"
    description="A guild is where you and your friends hang out. Give it a name and an icon; you can change both later."
    closeLabel="Close create guild dialog"
    onclose={closeCreateDialog}
  >
    {#if createError}
      <p class="notice notice-error mb-4" role="alert">{createError}</p>
    {/if}

    <form class="space-y-4" onsubmit={handleCreateSubmit} novalidate>
      <div class="space-y-1.5">
        <label for="guild-create-name" class="text-sm font-medium">
          Guild name
        </label>
        <input
          id="guild-create-name"
          type="text"
          class={`field ${createNameError ? 'field-invalid' : ''}`}
          bind:value={createName}
          onblur={onCreateNameBlur}
          maxlength={64}
          required
        />
        {#if createNameError}
          <p class="text-sm text-danger">{createNameError}</p>
        {/if}
      </div>

      <div class="space-y-1.5">
        <label for="guild-create-icon" class="text-sm font-medium">
          Guild icon (optional)
        </label>
        <input
          id="guild-create-icon"
          type="file"
          accept="image/png,image/jpeg,image/webp"
          class="file-field"
          onchange={onIconChange}
        />
        {#if iconError}
          <p class="text-sm text-danger">{iconError}</p>
        {/if}
      </div>

      <button
        type="submit"
        class="btn btn-primary w-full"
        disabled={createSubmitting}
      >
        {createSubmitting ? 'Creating...' : 'Create Guild'}
      </button>
    </form>
  </Modal>
{/if}
