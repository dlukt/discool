<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { goto } from '@mateothegreat/svelte5-router'
import { onMount, tick, untrack } from 'svelte'

import { ApiError } from '$lib/api'
import Avatar from '$lib/components/Avatar.svelte'
import Icon from '$lib/components/Icon.svelte'
import Modal from '$lib/components/Modal.svelte'
import Popover from '$lib/components/Popover.svelte'
import { guildState } from '$lib/features/guild/guildStore.svelte'
import {
  GUILD_PERMISSION_CATALOG,
  hasGuildPermission,
} from '$lib/features/guild/permissions'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import { voiceState } from '$lib/features/voice/voiceStore.svelte'
import { routerLink } from '$lib/routerLink'

import { channelState } from './channelStore.svelte'
import type {
  Channel,
  ChannelCategory,
  ChannelPermissionOverrideRole,
  ChannelType,
} from './types'

type Props = {
  activeGuild: string
  activeChannel: string
  onInvitePeople?: () => void
  onOpenGuildSettings?: () => void
}

type MenuAnchor = { x: number; y: number }

type PermissionOverrideState = 'allow' | 'deny' | 'inherit'

const PERMISSION_CHOICES: Array<{
  state: PermissionOverrideState
  label: string
  selectedClass: string
}> = [
  {
    state: 'deny',
    label: 'Deny',
    selectedClass: 'bg-destructive text-white',
  },
  {
    state: 'inherit',
    label: 'Inherit',
    selectedClass: 'bg-white/15 text-heading',
  },
  {
    state: 'allow',
    label: 'Allow',
    selectedClass: 'bg-[#2d7d46] text-white',
  },
]

let { activeGuild, activeChannel, onInvitePeople, onOpenGuildSettings }: Props =
  $props()

let guild = $derived(guildState.bySlug(activeGuild))
let guildLabel = $derived(guild?.name ?? activeGuild)
const manageChannelsPermission = GUILD_PERMISSION_CATALOG.find(
  (permission) => permission.key === 'MANAGE_CHANNELS',
)
let memberRoleData = $derived(guildState.memberRoleDataForGuild(activeGuild))
let currentUserId = $derived(identityState.session?.user.id ?? null)
let currentMember = $derived(
  currentUserId
    ? (memberRoleData.members.find(
        (member) => member.userId === currentUserId,
      ) ?? null)
    : null,
)
let rolePermissionMaskById = $derived(
  new Map(
    memberRoleData.roles.map((role) => [role.id, role.permissionsBitflag]),
  ),
)
let defaultRolePermissionsBitflag = $derived(
  memberRoleData.roles.find((role) => role.isDefault)?.permissionsBitflag ?? 0,
)
let currentMemberPermissionsBitflag = $derived(
  (currentMember?.roleIds ?? []).reduce(
    (mask, roleId) => mask | (rolePermissionMaskById.get(roleId) ?? 0),
    defaultRolePermissionsBitflag,
  ),
)
let canManageChannels = $derived(
  Boolean(guild?.isOwner) ||
    (manageChannelsPermission !== undefined &&
      hasGuildPermission(
        currentMemberPermissionsBitflag,
        manageChannelsPermission,
      )),
)
let isOwner = $derived(Boolean(guild?.isOwner))
let hasGuildMenu = $derived(isOwner || canManageChannels)
let channels = $derived(channelState.channels)
let categories = $derived(channelState.categories)
let loadingChannels = $derived(
  channelState.loading && channelState.activeGuild === activeGuild,
)

let loadError = $state<string | null>(null)
let reorderError = $state<string | null>(null)

let createDialogOpen = $state(false)
let createName = $state('')
let createType = $state<ChannelType>('text')
let createCategorySlug = $state<string | null>(null)
let createNameError = $state<string | null>(null)
let createError = $state<string | null>(null)
let createSubmitting = $state(false)
let createNameInput = $state<HTMLInputElement | null>(null)

let categoryCreateDialogOpen = $state(false)
let categoryCreateName = $state('')
let categoryCreateNameError = $state<string | null>(null)
let categoryCreateError = $state<string | null>(null)
let categoryCreateSubmitting = $state(false)
let categoryCreateNameInput = $state<HTMLInputElement | null>(null)

let guildMenuAnchor = $state<MenuAnchor | null>(null)
let menuAnchor = $state<MenuAnchor>({ x: 0, y: 0 })
let actionMenuSlug = $state<string | null>(null)
let categoryActionMenuSlug = $state<string | null>(null)

let menuChannel = $derived(
  channels.find((item) => item.slug === actionMenuSlug) ?? null,
)
let menuCategory = $derived(
  categories.find((item) => item.slug === categoryActionMenuSlug) ?? null,
)
let createCategory = $derived(
  categories.find((item) => item.slug === createCategorySlug) ?? null,
)

let renameDialogOpen = $state(false)
let renameTarget = $state<Channel | null>(null)
let renameName = $state('')
let renameNameError = $state<string | null>(null)
let renameError = $state<string | null>(null)
let renameSubmitting = $state(false)
let renameInput = $state<HTMLInputElement | null>(null)

let renameCategoryDialogOpen = $state(false)
let renameCategoryTarget = $state<ChannelCategory | null>(null)
let renameCategoryName = $state('')
let renameCategoryNameError = $state<string | null>(null)
let renameCategoryError = $state<string | null>(null)
let renameCategorySubmitting = $state(false)
let renameCategoryInput = $state<HTMLInputElement | null>(null)

let deleteDialogOpen = $state(false)
let deleteTarget = $state<Channel | null>(null)
let deleteError = $state<string | null>(null)
let deleteSubmitting = $state(false)

let deleteCategoryDialogOpen = $state(false)
let deleteCategoryTarget = $state<ChannelCategory | null>(null)
let deleteCategoryError = $state<string | null>(null)
let deleteCategorySubmitting = $state(false)

let permissionsDialogOpen = $state(false)
let permissionsTarget = $state<Channel | null>(null)
let permissionRoles = $state<ChannelPermissionOverrideRole[]>([])
let permissionOverridesByRoleId = $state<
  Record<string, { allowBitflag: number; denyBitflag: number }>
>({})
let selectedPermissionRoleId = $state<string | null>(null)
let permissionsLoading = $state(false)
let permissionsError = $state<string | null>(null)
let permissionSavingByKey = $state<Record<string, boolean>>({})

let draggedSlug = $state<string | null>(null)

let selectedPermissionRoleEntry = $derived(
  selectedPermissionRoleId
    ? (permissionRoles.find((item) => item.id === selectedPermissionRoleId) ??
        null)
    : null,
)

onMount(() => {
  void guildState.loadGuilds().catch(() => {
    // Shell can still render with fallback labels while guild metadata loads.
  })
})

$effect(() => {
  if (!activeGuild) return
  loadError = null
  // untrack: loadChannels reads/writes channelState (loading, activeGuild,
  // caches) synchronously, which this effect would otherwise subscribe to —
  // causing it to re-fire on every write and spam GET /guilds/:g/channels.
  // We only want to reload when the activeGuild prop changes.
  untrack(() =>
    channelState.loadChannels(activeGuild).catch((err: unknown) => {
      loadError = messageFromError(err, 'Failed to load channels.')
    }),
  )
})

$effect(() => {
  if (!activeGuild || guild?.isOwner) return
  // untrack: same reason as loadChannels above — loadMembers reads/writes
  // guildState and would re-fire this effect (spamming the members endpoint)
  // until the guild is cached, or forever if the guild 404s.
  untrack(() =>
    guildState.loadMembers(activeGuild).catch(() => {
      // Member role data is loaded opportunistically for channel permission gating.
    }),
  )
})

$effect(() => {
  if (!activeGuild || channelState.activeGuild !== activeGuild) return
  if (channels.length === 0) return
  if (channels.some((item) => item.slug === activeChannel)) return

  const fallback =
    channels.find((item) => item.isDefault)?.slug ?? channels[0]?.slug ?? null
  if (!fallback || fallback === activeChannel) return

  void goto(`/${activeGuild}/${fallback}`)
})

$effect(() => {
  if (!actionMenuSlug) return
  if (channels.some((item) => item.slug === actionMenuSlug)) return
  actionMenuSlug = null
})

$effect(() => {
  if (!categoryActionMenuSlug) return
  if (categories.some((item) => item.slug === categoryActionMenuSlug)) return
  categoryActionMenuSlug = null
})

function messageFromError(err: unknown, fallback: string): string {
  if (err instanceof ApiError) return err.message
  if (err instanceof Error) return err.message
  return fallback
}

function validateName(value: string, label: string): string | null {
  const trimmed = value.trim()
  if (!trimmed) return `${label} is required.`
  if (trimmed.length > 64) return `${label} must be 64 characters or less.`
  return null
}

function sortedCategories(): ChannelCategory[] {
  return [...categories].sort((a, b) => a.position - b.position)
}

function channelsForCategory(categorySlug: string | null): Channel[] {
  return channels
    .filter((channel) => channel.categorySlug === categorySlug)
    .sort((a, b) => a.position - b.position)
}

function uncategorizedChannels(): Channel[] {
  return channelsForCategory(null)
}

function voiceParticipantsForChannel(channel: Channel) {
  if (!activeGuild || channel.channelType !== 'voice') return []
  return voiceState.participantsForChannel(activeGuild, channel.slug)
}

function voiceParticipantCountForChannel(channel: Channel): number {
  if (!activeGuild || channel.channelType !== 'voice') return 0
  return voiceState.participantCountForChannel(activeGuild, channel.slug)
}

function voiceOverflowCountForChannel(channel: Channel): number {
  const count = voiceParticipantCountForChannel(channel)
  return Math.max(0, count - 3)
}

function participantDisplayName(participant: {
  displayName: string | null
  username: string
}): string {
  const displayName = participant.displayName?.trim()
  if (displayName) return displayName
  return participant.username
}

function voiceOccupancyLabel(channel: Channel): string {
  const count = voiceParticipantCountForChannel(channel)
  const noun = count === 1 ? 'user' : 'users'
  return `${count} ${noun} in voice channel ${channel.name}`
}

function channelAriaLabel(channel: Channel): string {
  const unreadPrefix = channel.hasUnreadActivity ? 'Unread. ' : ''
  if (channel.channelType !== 'voice') {
    return `${unreadPrefix}Open channel ${channel.name}`
  }
  return `${unreadPrefix}Open channel ${channel.name}. ${voiceOccupancyLabel(channel)}`
}

async function openCreateDialog(categorySlug: string | null = null) {
  createDialogOpen = true
  createName = ''
  createType = 'text'
  createCategorySlug = categorySlug
  createNameError = null
  createError = null
  await tick()
  createNameInput?.focus()
}

function closeCreateDialog() {
  createDialogOpen = false
  createCategorySlug = null
}

function onCreateNameBlur() {
  createNameError = validateName(createName, 'Channel name')
}

async function handleCreateSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (createSubmitting || !activeGuild) return

  createError = null
  createNameError = validateName(createName, 'Channel name')
  if (createNameError) return

  createSubmitting = true
  try {
    await channelState.createChannel(activeGuild, {
      name: createName.trim(),
      channelType: createType,
      categorySlug: createCategorySlug,
    })
    closeCreateDialog()
  } catch (err) {
    createError = messageFromError(err, 'Failed to create channel.')
  } finally {
    createSubmitting = false
  }
}

async function openCategoryCreateDialog() {
  categoryCreateDialogOpen = true
  categoryCreateName = ''
  categoryCreateNameError = null
  categoryCreateError = null
  await tick()
  categoryCreateNameInput?.focus()
}

function closeCategoryCreateDialog() {
  categoryCreateDialogOpen = false
}

function onCategoryCreateNameBlur() {
  categoryCreateNameError = validateName(categoryCreateName, 'Category name')
}

async function handleCategoryCreateSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (categoryCreateSubmitting || !activeGuild) return

  categoryCreateError = null
  categoryCreateNameError = validateName(categoryCreateName, 'Category name')
  if (categoryCreateNameError) return

  categoryCreateSubmitting = true
  try {
    await channelState.createCategory(activeGuild, {
      name: categoryCreateName.trim(),
    })
    closeCategoryCreateDialog()
  } catch (err) {
    categoryCreateError = messageFromError(err, 'Failed to create category.')
  } finally {
    categoryCreateSubmitting = false
  }
}

function anchorBelow(event: Event): MenuAnchor {
  const target = event.currentTarget
  if (!(target instanceof HTMLElement)) return { x: 0, y: 0 }
  const { left, bottom } = target.getBoundingClientRect()
  return { x: left, y: bottom + 4 }
}

function openChannelMenu(channelSlug: string, anchor: MenuAnchor) {
  menuAnchor = anchor
  actionMenuSlug = channelSlug
  categoryActionMenuSlug = null
}

function openCategoryMenu(categorySlug: string, anchor: MenuAnchor) {
  menuAnchor = anchor
  categoryActionMenuSlug = categorySlug
  actionMenuSlug = null
}

function toggleActionMenu(event: MouseEvent, channelSlug: string) {
  if (actionMenuSlug === channelSlug) {
    closeActionMenu()
    return
  }
  openChannelMenu(channelSlug, anchorBelow(event))
}

function toggleGuildMenu(event: MouseEvent) {
  guildMenuAnchor = guildMenuAnchor ? null : anchorBelow(event)
}

function closeGuildMenu() {
  guildMenuAnchor = null
}

/** Runs a menu entry's action after its menu is gone. */
function fromGuildMenu(action?: () => void) {
  closeGuildMenu()
  action?.()
}

function closeActionMenu() {
  actionMenuSlug = null
}

function closeCategoryActionMenu() {
  categoryActionMenuSlug = null
}

function handleChannelContextMenu(event: MouseEvent, channelSlug: string) {
  if (!canManageChannels) return
  event.preventDefault()
  event.stopPropagation()
  openChannelMenu(channelSlug, { x: event.clientX, y: event.clientY })
}

function handleCategoryContextMenu(event: MouseEvent, categorySlug: string) {
  if (!canManageChannels) return
  event.preventDefault()
  openCategoryMenu(categorySlug, { x: event.clientX, y: event.clientY })
}

async function openRenameDialog(channel: Channel) {
  closeActionMenu()
  renameTarget = channel
  renameName = channel.name
  renameNameError = null
  renameError = null
  renameDialogOpen = true
  await tick()
  renameInput?.focus()
}

function closeRenameDialog() {
  renameDialogOpen = false
  renameTarget = null
  renameName = ''
  renameNameError = null
  renameError = null
}

function onRenameNameBlur() {
  renameNameError = validateName(renameName, 'Channel name')
}

async function handleRenameSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (renameSubmitting || !renameTarget || !activeGuild) return

  renameError = null
  renameNameError = validateName(renameName, 'Channel name')
  if (renameNameError) return

  renameSubmitting = true
  try {
    const guildSlug = activeGuild
    const previousSlug = renameTarget.slug
    const inCall =
      voiceState.activeGuildSlug === guildSlug &&
      voiceState.activeChannelSlug === previousSlug
    const updated = await channelState.updateChannel(guildSlug, previousSlug, {
      name: renameName.trim(),
    })
    closeRenameDialog()
    // Calls go by slug, so a renamed channel has to be joined again.
    if (inCall && updated.slug !== previousSlug) {
      voiceState.activateVoiceChannel(guildSlug, updated.slug)
    }
    const stillOpen =
      guildSlug === activeGuild && previousSlug === activeChannel
    if (stillOpen && updated.slug !== previousSlug) {
      await goto(`/${guildSlug}/${updated.slug}`)
    }
  } catch (err) {
    renameError = messageFromError(err, 'Failed to rename channel.')
  } finally {
    renameSubmitting = false
  }
}

async function openCategoryRenameDialog(category: ChannelCategory) {
  closeCategoryActionMenu()
  renameCategoryTarget = category
  renameCategoryName = category.name
  renameCategoryNameError = null
  renameCategoryError = null
  renameCategoryDialogOpen = true
  await tick()
  renameCategoryInput?.focus()
}

function closeCategoryRenameDialog() {
  renameCategoryDialogOpen = false
  renameCategoryTarget = null
  renameCategoryName = ''
  renameCategoryNameError = null
  renameCategoryError = null
}

function onRenameCategoryNameBlur() {
  renameCategoryNameError = validateName(renameCategoryName, 'Category name')
}

async function handleCategoryRenameSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (renameCategorySubmitting || !renameCategoryTarget || !activeGuild) return

  renameCategoryError = null
  renameCategoryNameError = validateName(renameCategoryName, 'Category name')
  if (renameCategoryNameError) return

  renameCategorySubmitting = true
  try {
    await channelState.updateCategory(activeGuild, renameCategoryTarget.slug, {
      name: renameCategoryName.trim(),
    })
    closeCategoryRenameDialog()
  } catch (err) {
    renameCategoryError = messageFromError(err, 'Failed to rename category.')
  } finally {
    renameCategorySubmitting = false
  }
}

function openDeleteDialog(channel: Channel) {
  closeActionMenu()
  deleteTarget = channel
  deleteError = null
  deleteDialogOpen = true
}

function closeDeleteDialog() {
  deleteDialogOpen = false
  deleteTarget = null
  deleteError = null
}

async function confirmDeleteChannel() {
  if (deleteSubmitting || !deleteTarget || !activeGuild) return

  deleteSubmitting = true
  deleteError = null
  try {
    const guildSlug = activeGuild
    const deletingSlug = deleteTarget.slug
    const deleted = await channelState.deleteChannel(guildSlug, deletingSlug)
    closeDeleteDialog()
    if (guildSlug === activeGuild && deletingSlug === activeChannel) {
      await goto(`/${guildSlug}/${deleted.fallbackChannelSlug}`)
    }
  } catch (err) {
    deleteError = messageFromError(err, 'Failed to delete channel.')
  } finally {
    deleteSubmitting = false
  }
}

function openDeleteCategoryDialog(category: ChannelCategory) {
  closeCategoryActionMenu()
  deleteCategoryTarget = category
  deleteCategoryError = null
  deleteCategoryDialogOpen = true
}

function closeDeleteCategoryDialog() {
  deleteCategoryDialogOpen = false
  deleteCategoryTarget = null
  deleteCategoryError = null
}

async function confirmDeleteCategory() {
  if (deleteCategorySubmitting || !deleteCategoryTarget || !activeGuild) return

  deleteCategorySubmitting = true
  deleteCategoryError = null
  try {
    await channelState.deleteCategory(activeGuild, deleteCategoryTarget.slug)
    closeDeleteCategoryDialog()
  } catch (err) {
    deleteCategoryError = messageFromError(err, 'Failed to delete category.')
  } finally {
    deleteCategorySubmitting = false
  }
}

function sortPermissionRoles(
  roles: ChannelPermissionOverrideRole[],
): ChannelPermissionOverrideRole[] {
  return [...roles].sort((left, right) => left.position - right.position)
}

function applyPermissionOverrides(
  overrides: Array<{
    roleId: string
    allowBitflag: number
    denyBitflag: number
  }>,
) {
  const byRoleId: Record<
    string,
    { allowBitflag: number; denyBitflag: number }
  > = {}
  for (const item of overrides) {
    byRoleId[item.roleId] = {
      allowBitflag: item.allowBitflag,
      denyBitflag: item.denyBitflag,
    }
  }
  permissionOverridesByRoleId = byRoleId
}

async function openPermissionsDialog(channel: Channel) {
  closeActionMenu()
  permissionsDialogOpen = true
  permissionsTarget = channel
  permissionsLoading = true
  permissionsError = null
  permissionSavingByKey = {}
  permissionRoles = []
  permissionOverridesByRoleId = {}
  selectedPermissionRoleId = null
  try {
    const data = await channelState.loadChannelPermissionOverrides(
      activeGuild,
      channel.slug,
      true,
    )
    permissionRoles = sortPermissionRoles(data.roles)
    applyPermissionOverrides(data.overrides)
    selectedPermissionRoleId = permissionRoles[0]?.id ?? null
  } catch (err) {
    permissionsError = messageFromError(
      err,
      'Failed to load channel permission overrides.',
    )
  } finally {
    permissionsLoading = false
  }
}

function closePermissionsDialog() {
  permissionsDialogOpen = false
  permissionsTarget = null
  permissionsLoading = false
  permissionsError = null
  permissionSavingByKey = {}
  permissionRoles = []
  permissionOverridesByRoleId = {}
  selectedPermissionRoleId = null
}

function permissionCellKey(roleId: string, permissionMask: number): string {
  return `${roleId}:${permissionMask}`
}

function channelPermissionState(
  roleId: string,
  permissionMask: number,
): PermissionOverrideState {
  const existing = permissionOverridesByRoleId[roleId]
  if (existing && (existing.allowBitflag & permissionMask) === permissionMask) {
    return 'allow'
  }
  if (existing && (existing.denyBitflag & permissionMask) === permissionMask) {
    return 'deny'
  }
  return 'inherit'
}

function replaceRolePermissionOverride(
  roleId: string,
  allowBitflag: number,
  denyBitflag: number,
) {
  if (allowBitflag === 0 && denyBitflag === 0) {
    const { [roleId]: _removed, ...remaining } = permissionOverridesByRoleId
    permissionOverridesByRoleId = remaining
    return
  }
  permissionOverridesByRoleId = {
    ...permissionOverridesByRoleId,
    [roleId]: { allowBitflag, denyBitflag },
  }
}

async function setPermissionOverrideState(
  roleId: string,
  permissionMask: number,
  nextState: PermissionOverrideState,
) {
  if (!activeGuild || !permissionsTarget) return
  const previous = permissionOverridesByRoleId[roleId] ?? {
    allowBitflag: 0,
    denyBitflag: 0,
  }
  const nextAllow = previous.allowBitflag & ~permissionMask
  const nextDeny = previous.denyBitflag & ~permissionMask
  const allowBitflag =
    nextState === 'allow' ? nextAllow | permissionMask : nextAllow
  const denyBitflag =
    nextState === 'deny' ? nextDeny | permissionMask : nextDeny

  replaceRolePermissionOverride(roleId, allowBitflag, denyBitflag)
  permissionsError = null
  const key = permissionCellKey(roleId, permissionMask)
  permissionSavingByKey = { ...permissionSavingByKey, [key]: true }
  try {
    if (allowBitflag === 0 && denyBitflag === 0) {
      await channelState.deleteChannelPermissionOverride(
        activeGuild,
        permissionsTarget.slug,
        roleId,
      )
      replaceRolePermissionOverride(roleId, 0, 0)
      return
    }
    const saved = await channelState.upsertChannelPermissionOverride(
      activeGuild,
      permissionsTarget.slug,
      roleId,
      { allowBitflag, denyBitflag },
    )
    replaceRolePermissionOverride(roleId, saved.allowBitflag, saved.denyBitflag)
  } catch (err) {
    replaceRolePermissionOverride(
      roleId,
      previous.allowBitflag,
      previous.denyBitflag,
    )
    permissionsError = messageFromError(
      err,
      'Failed to save channel permission override.',
    )
  } finally {
    const { [key]: _ignored, ...rest } = permissionSavingByKey
    permissionSavingByKey = rest
  }
}

async function moveChannelWithinCategory(
  channelSlug: string,
  categorySlug: string | null,
  offset: number,
) {
  if (!canManageChannels || !activeGuild) return
  const bucket = channelsForCategory(categorySlug)
  const index = bucket.findIndex((item) => item.slug === channelSlug)
  if (index < 0) return
  const nextIndex = index + offset
  if (nextIndex < 0 || nextIndex >= bucket.length) return

  reorderError = null
  try {
    await channelState.moveChannel(
      activeGuild,
      channelSlug,
      categorySlug,
      nextIndex,
    )
  } catch (err) {
    reorderError = messageFromError(err, 'Failed to reorder channels.')
  }
}

async function moveCategoryByOffset(categorySlug: string, offset: number) {
  if (!canManageChannels || !activeGuild) return
  const ordered = sortedCategories()
  const index = ordered.findIndex((item) => item.slug === categorySlug)
  if (index < 0) return
  const nextIndex = index + offset
  if (nextIndex < 0 || nextIndex >= ordered.length) return

  const slugs = ordered.map((item) => item.slug)
  const [moved] = slugs.splice(index, 1)
  slugs.splice(nextIndex, 0, moved)

  reorderError = null
  try {
    await channelState.reorderCategories(activeGuild, slugs)
  } catch (err) {
    reorderError = messageFromError(err, 'Failed to reorder categories.')
  }
}

async function persistCategoryCollapsed(
  category: ChannelCategory,
  collapsed: boolean,
) {
  if (!activeGuild) return
  reorderError = null
  try {
    await channelState.setCategoryCollapsed(
      activeGuild,
      category.slug,
      collapsed,
    )
  } catch (err) {
    reorderError = messageFromError(err, 'Failed to persist category state.')
  }
}

async function toggleCategory(category: ChannelCategory) {
  await persistCategoryCollapsed(category, !category.collapsed)
}

function resolveDraggedSlug(event: DragEvent): string | null {
  return draggedSlug ?? event.dataTransfer?.getData('text/plain') ?? null
}

function handleDragStart(event: DragEvent, channelSlug: string) {
  if (!canManageChannels) return
  draggedSlug = channelSlug
  event.dataTransfer?.setData('text/plain', channelSlug)
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move'
  }
}

function handleDragOver(event: DragEvent) {
  if (!canManageChannels) return
  const sourceSlug = resolveDraggedSlug(event)
  if (!sourceSlug) return
  event.preventDefault()
  if (event.dataTransfer) {
    event.dataTransfer.dropEffect = 'move'
  }
}

async function handleDropOnChannel(event: DragEvent, target: Channel) {
  if (!canManageChannels || !activeGuild) return
  event.preventDefault()
  // The surrounding category is a drop target too and would append the channel.
  event.stopPropagation()

  const sourceSlug = resolveDraggedSlug(event)
  draggedSlug = null
  if (!sourceSlug || sourceSlug === target.slug) return
  const targetBucket = channelsForCategory(target.categorySlug)
  const sourceIndex = targetBucket.findIndex((item) => item.slug === sourceSlug)
  const targetIndex = targetBucket.findIndex(
    (item) => item.slug === target.slug,
  )
  if (targetIndex < 0) return
  const targetPosition =
    sourceIndex >= 0 && sourceIndex < targetIndex
      ? targetIndex - 1
      : targetIndex

  reorderError = null
  try {
    await channelState.moveChannel(
      activeGuild,
      sourceSlug,
      target.categorySlug,
      targetPosition,
    )
  } catch (err) {
    reorderError = messageFromError(err, 'Failed to move channel.')
  }
}

async function handleDropOnCategory(
  event: DragEvent,
  categorySlug: string | null,
) {
  if (!canManageChannels || !activeGuild) return
  event.preventDefault()

  const sourceSlug = resolveDraggedSlug(event)
  draggedSlug = null
  if (!sourceSlug) return

  const targetPosition = channelsForCategory(categorySlug).length
  reorderError = null
  try {
    await channelState.moveChannel(
      activeGuild,
      sourceSlug,
      categorySlug,
      targetPosition,
    )
  } catch (err) {
    reorderError = messageFromError(err, 'Failed to move channel.')
  }
}

function handleDragEnd() {
  draggedSlug = null
}

function focusByDelta(source: HTMLElement, delta: number) {
  if (typeof document === 'undefined') return
  const nodes = Array.from(
    document.querySelectorAll<HTMLElement>('[data-channel-nav="true"]'),
  ).filter((node) => !node.hasAttribute('disabled'))
  const index = nodes.indexOf(source)
  if (index < 0) return
  const next = nodes[index + delta]
  next?.focus()
}

function handleArrowNavigation(event: KeyboardEvent) {
  if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
  event.preventDefault()
  const source = event.currentTarget
  if (!(source instanceof HTMLElement)) return
  focusByDelta(source, event.key === 'ArrowDown' ? 1 : -1)
}

// Joining takes a click. Just ending up on a voice channel (a reload, the back
// button, opening its guild) must not switch the microphone on, nor pull the
// user out of the call they are in.
function handleChannelClick(channel: Channel) {
  if (channel.channelType !== 'voice') return
  voiceState.activateVoiceChannel(activeGuild, channel.slug)
}

function handleChannelKeydown(event: KeyboardEvent, channelSlug: string) {
  if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
    if (!canManageChannels) return
    event.preventDefault()
    openChannelMenu(channelSlug, anchorBelow(event))
    return
  }
  handleArrowNavigation(event)
}

function handleCategoryHeaderKeydown(
  event: KeyboardEvent,
  category: ChannelCategory,
) {
  if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
    if (!canManageChannels) return
    event.preventDefault()
    openCategoryMenu(category.slug, anchorBelow(event))
    return
  }
  if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    void toggleCategory(category)
    return
  }
  if (event.key === 'ArrowRight' && category.collapsed) {
    event.preventDefault()
    void persistCategoryCollapsed(category, false)
    return
  }
  if (event.key === 'ArrowLeft' && !category.collapsed) {
    event.preventDefault()
    void persistCategoryCollapsed(category, true)
    return
  }
  handleArrowNavigation(event)
}
</script>

{#snippet channelRow(channel: Channel)}
  {const active = $derived(channel.slug === activeChannel)}
  {const isVoice = $derived(channel.channelType === 'voice')}
  {const participants = $derived(voiceParticipantsForChannel(channel))}
  {const overflow = $derived(voiceOverflowCountForChannel(channel))}
  <li
    class="group/channel relative"
    draggable={canManageChannels}
    ondragstart={(event) => handleDragStart(event, channel.slug)}
    ondragover={handleDragOver}
    ondrop={(event) => void handleDropOnChannel(event, channel)}
    ondragend={handleDragEnd}
    oncontextmenu={(event) => handleChannelContextMenu(event, channel.slug)}
    data-testid={`channel-item-${channel.slug}`}
  >
    {#if channel.hasUnreadActivity && !active}
      <span
        class="absolute top-1/2 -left-2 h-2 w-1 -translate-y-1/2 rounded-r-full bg-heading"
        aria-hidden="true"
        data-testid={`channel-unread-dot-${channel.slug}`}
      ></span>
    {/if}
    <div
      class={`flex h-8 items-center rounded-lg pr-1 ${
        active
          ? 'bg-selected text-heading'
          : channel.hasUnreadActivity
            ? 'text-heading hover:bg-white/5'
            : 'text-muted-foreground hover:bg-white/5 hover:text-foreground'
      }`}
    >
      <a
        class="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-lg pl-2"
        href={`/${activeGuild}/${channel.slug}`}
        {@attach routerLink}
        draggable={false}
        aria-label={channelAriaLabel(channel)}
        aria-current={active ? 'page' : undefined}
        data-has-unread-activity={channel.hasUnreadActivity ? 'true' : 'false'}
        data-channel-nav="true"
        onclick={() => handleChannelClick(channel)}
        onkeydown={(event) => handleChannelKeydown(event, channel.slug)}
        data-testid={`channel-link-${channel.slug}`}
      >
        <span
          class="text-muted-foreground"
          data-testid={`channel-icon-${channel.slug}`}
          data-icon={isVoice ? 'volume' : 'hash'}
        >
          <Icon name={isVoice ? 'volume' : 'hash'} />
        </span>
        <span class="truncate text-base font-medium">{channel.name}</span>
        {#if isVoice}
          <span class="ml-auto inline-flex items-center gap-1 pl-1">
            <span
              class="inline-flex -space-x-1.5"
              data-testid={`channel-voice-avatars-${channel.slug}`}
            >
              {#each participants.slice(0, 3) as participant (participant.userId)}
                <Avatar
                  name={participantDisplayName(participant)}
                  color={participant.avatarColor}
                  size="xs"
                  class="ring-2 ring-sidebar"
                  data-testid={`channel-voice-avatar-${channel.slug}-${participant.userId}`}
                  title={participantDisplayName(participant)}
                />
              {/each}
            </span>
            {#if overflow > 0}
              <span
                class="text-xs"
                data-testid={`channel-voice-overflow-${channel.slug}`}
                aria-hidden="true"
              >
                +{overflow}
              </span>
            {/if}
            <span
              class={participants.length > 0
                ? 'rounded-md bg-well px-1.5 text-xs/5 tabular-nums'
                : 'sr-only'}
              data-testid={`channel-voice-count-${channel.slug}`}
              aria-hidden="true"
            >
              {voiceParticipantCountForChannel(channel)}
            </span>
            <span
              class="sr-only"
              aria-live="polite"
              aria-atomic="true"
              data-testid={`channel-voice-occupancy-${channel.slug}`}
            >
              {voiceOccupancyLabel(channel)}
            </span>
          </span>
        {/if}
      </a>

      {#if canManageChannels}
        <button
          type="button"
          class={`size-6 items-center justify-center rounded-md hover:text-heading ${
            active || actionMenuSlug === channel.slug
              ? 'inline-flex'
              : 'sr-only group-focus-within/channel:not-sr-only group-focus-within/channel:inline-flex group-hover/channel:not-sr-only group-hover/channel:inline-flex'
          }`}
          aria-label={`Open channel actions for ${channel.name}`}
          title="Channel actions"
          aria-haspopup="menu"
          aria-expanded={actionMenuSlug === channel.slug}
          onclick={(event) => toggleActionMenu(event, channel.slug)}
        >
          <Icon name="cog" class="size-4" />
        </button>
      {/if}
    </div>
  </li>
{/snippet}

<section
  class="flex h-full min-h-0 flex-col"
  data-testid="channel-list"
  aria-label="Channel navigation"
>
  <header class="flex h-12 shrink-0 items-center gap-1 border-b px-2">
    {#if hasGuildMenu}
      <button
        type="button"
        class="flex h-8 min-w-0 items-center gap-1 rounded-lg px-2 hover:bg-white/8"
        aria-haspopup="menu"
        aria-expanded={guildMenuAnchor !== null}
        aria-label={`Guild menu for ${guildLabel}`}
        onclick={toggleGuildMenu}
      >
        <h2 class="truncate text-base font-semibold text-heading">
          {guildLabel}
        </h2>
        <Icon name="chevronDown" class="size-4" />
      </button>
    {:else}
      <h2 class="truncate px-2 text-base font-semibold text-heading">
        {guildLabel}
      </h2>
    {/if}
    {#if isOwner && onInvitePeople}
      <button
        type="button"
        class="icon-btn ml-auto"
        aria-label="Invite people"
        title="Invite people"
        onclick={onInvitePeople}
      >
        <Icon name="userPlus" />
      </button>
    {/if}
  </header>

  {#if loadError}
    <p class="notice notice-error mx-2 mt-2" role="alert">{loadError}</p>
  {/if}
  {#if reorderError}
    <p class="notice notice-error mx-2 mt-2" role="alert">{reorderError}</p>
  {/if}

  <div
    class="min-h-0 flex-1 overflow-y-auto px-2 pb-4"
    data-testid="channel-list-scroll-area"
  >
    {#if loadingChannels && channels.length === 0}
      <p class="px-2 py-4 text-sm text-muted-foreground">Loading channels...</p>
    {:else if channels.length === 0 && categories.length === 0}
      <p class="px-2 py-4 text-sm text-muted-foreground">No channels yet.</p>
    {:else}
      <div aria-label="Guild channels" role="group">
        <section
          class="pt-3"
          aria-label="Uncategorized"
          data-testid="uncategorized-section"
          ondragover={handleDragOver}
          ondrop={(event) => void handleDropOnCategory(event, null)}
        >
          {#if uncategorizedChannels().length > 0}
            <ul class="space-y-0.5" aria-label="Uncategorized channels">
              {#each uncategorizedChannels() as channel (channel.slug)}
                {@render channelRow(channel)}
              {/each}
            </ul>
          {:else if draggedSlug}
            <p
              class="rounded-lg border border-dashed border-white/20 px-2 py-1.5 text-center text-xs text-muted-foreground"
            >
              Drop here to remove from category
            </p>
          {/if}
        </section>

        {#each sortedCategories() as category (category.slug)}
          <section
            class="group/category pt-4"
            role="group"
            aria-label={category.name}
            data-testid={`category-section-${category.slug}`}
            ondragover={handleDragOver}
            ondrop={(event) => void handleDropOnCategory(event, category.slug)}
            oncontextmenu={(event) => handleCategoryContextMenu(event, category.slug)}
          >
            <div class="mb-0.5 flex h-6 items-center pr-1 text-muted-foreground">
              <button
                type="button"
                class="flex h-full min-w-0 items-center gap-1 rounded-md pl-2 text-sm font-medium hover:text-foreground"
                aria-label={`Toggle category ${category.name}`}
                aria-expanded={!category.collapsed}
                data-channel-nav="true"
                onkeydown={(event) => handleCategoryHeaderKeydown(event, category)}
                onclick={() => void toggleCategory(category)}
              >
                <span class="truncate">{category.name}</span>
                <Icon
                  name={category.collapsed ? 'chevronRight' : 'chevronDown'}
                  class="size-3.5"
                />
              </button>

              {#if canManageChannels}
                <button
                  type="button"
                  class="ml-auto inline-flex size-6 items-center justify-center rounded-md hover:text-heading"
                  aria-label={`Create channel in ${category.name}`}
                  title="Create channel"
                  onclick={() => void openCreateDialog(category.slug)}
                >
                  <Icon name="plus" class="size-4.5" />
                </button>
              {/if}
            </div>

            {#if !category.collapsed}
              <ul class="space-y-0.5" aria-label={`Channels in ${category.name}`}>
                {#each channelsForCategory(category.slug) as channel (channel.slug)}
                  {@render channelRow(channel)}
                {/each}
              </ul>
            {/if}
          </section>
        {/each}
      </div>
    {/if}
  </div>
</section>

{#if guildMenuAnchor}
  <Popover
    x={guildMenuAnchor.x}
    y={guildMenuAnchor.y}
    label={`${guildLabel} actions`}
    class="w-56 p-2"
    onclose={closeGuildMenu}
  >
    {#if isOwner && onInvitePeople}
      <button
        type="button"
        role="menuitem"
        class="menu-item text-mention"
        onclick={() => fromGuildMenu(onInvitePeople)}
      >
        Invite people <Icon name="userPlus" class="size-4.5" />
      </button>
    {/if}
    {#if isOwner && onOpenGuildSettings}
      <button
        type="button"
        role="menuitem"
        class="menu-item"
        onclick={() => fromGuildMenu(onOpenGuildSettings)}
      >
        Guild settings <Icon name="cog" class="size-4.5" />
      </button>
    {/if}
    {#if canManageChannels}
      <button
        type="button"
        role="menuitem"
        class="menu-item"
        onclick={() => fromGuildMenu(() => void openCreateDialog(null))}
      >
        Create channel <Icon name="plusCircle" class="size-4.5" />
      </button>
      <button
        type="button"
        role="menuitem"
        class="menu-item"
        onclick={() => fromGuildMenu(() => void openCategoryCreateDialog())}
      >
        Create category <Icon name="folderPlus" class="size-4.5" />
      </button>
    {/if}
  </Popover>
{/if}

{#if canManageChannels && menuCategory}
  {const category = $derived(menuCategory)}
  {const index = $derived(
    sortedCategories().findIndex((item) => item.slug === category.slug),
  )}
  <Popover
    x={menuAnchor.x}
    y={menuAnchor.y}
    label={`Category actions for ${category.name}`}
    onclose={closeCategoryActionMenu}
  >
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void openCategoryRenameDialog(category)}
    >
      Rename category
    </button>
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void moveCategoryByOffset(category.slug, -1)}
      disabled={index <= 0}
    >
      Move up
    </button>
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void moveCategoryByOffset(category.slug, 1)}
      disabled={index === sortedCategories().length - 1}
    >
      Move down
    </button>
    <hr class="my-1" />
    <button
      type="button"
      class="menu-item menu-item-danger"
      role="menuitem"
      onclick={() => openDeleteCategoryDialog(category)}
    >
      Delete category
    </button>
  </Popover>
{/if}

{#if canManageChannels && menuChannel}
  {const channel = $derived(menuChannel)}
  <Popover
    x={menuAnchor.x}
    y={menuAnchor.y}
    label={`Actions for ${channel.name}`}
    onclose={closeActionMenu}
  >
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void openRenameDialog(channel)}
    >
      Edit channel
    </button>
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void openPermissionsDialog(channel)}
    >
      Permission overrides
    </button>
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void moveChannelWithinCategory(channel.slug, channel.categorySlug, -1)}
      disabled={channel.position === 0}
    >
      Move up
    </button>
    <button
      type="button"
      class="menu-item"
      role="menuitem"
      onclick={() => void moveChannelWithinCategory(channel.slug, channel.categorySlug, 1)}
      disabled={channel.position >=
        channelsForCategory(channel.categorySlug).length - 1}
    >
      Move down
    </button>
    <hr class="my-1" />
    <button
      type="button"
      class="menu-item menu-item-danger"
      role="menuitem"
      onclick={() => openDeleteDialog(channel)}
    >
      Delete channel
    </button>
  </Popover>
{/if}

{#if createDialogOpen}
  <Modal
    title="Create channel"
    description={createCategory ? `in ${createCategory.name}` : undefined}
    closeLabel="Close create channel dialog"
    onclose={closeCreateDialog}
  >
    {#if createError}
      <p class="notice notice-error mb-4" role="alert">{createError}</p>
    {/if}

    <form
      class="space-y-5"
      onsubmit={handleCreateSubmit}
      novalidate
      data-testid="create-channel-form"
    >
      <div class="space-y-1.5">
        <label for="channel-create-type" class="text-sm font-medium">
          Channel type
        </label>
        <select id="channel-create-type" class="field" bind:value={createType}>
          <option value="text">Text</option>
          <option value="voice">Voice</option>
        </select>
      </div>

      <div class="space-y-1.5">
        <label for="channel-create-name" class="text-sm font-medium">
          Channel name
        </label>
        <input
          bind:this={createNameInput}
          id="channel-create-name"
          type="text"
          class={`field ${createNameError ? 'field-invalid' : ''}`}
          placeholder="new-channel"
          bind:value={createName}
          onblur={onCreateNameBlur}
          maxlength={64}
          required
        />
        {#if createNameError}
          <p class="text-sm text-danger">{createNameError}</p>
        {/if}
      </div>

      <button
        type="submit"
        class="btn btn-primary w-full"
        disabled={createSubmitting}
      >
        {createSubmitting ? 'Creating...' : 'Create channel'}
      </button>
    </form>
  </Modal>
{/if}

{#if categoryCreateDialogOpen}
  <Modal
    title="Create category"
    closeLabel="Close create category dialog"
    onclose={closeCategoryCreateDialog}
  >
    {#if categoryCreateError}
      <p class="notice notice-error mb-4" role="alert">{categoryCreateError}</p>
    {/if}

    <form class="space-y-5" onsubmit={handleCategoryCreateSubmit} novalidate>
      <div class="space-y-1.5">
        <label for="category-create-name" class="text-sm font-medium">
          Category name
        </label>
        <input
          bind:this={categoryCreateNameInput}
          id="category-create-name"
          type="text"
          class={`field ${categoryCreateNameError ? 'field-invalid' : ''}`}
          bind:value={categoryCreateName}
          onblur={onCategoryCreateNameBlur}
          maxlength={64}
          required
        />
        {#if categoryCreateNameError}
          <p class="text-sm text-danger">{categoryCreateNameError}</p>
        {/if}
      </div>

      <button
        type="submit"
        class="btn btn-primary w-full"
        disabled={categoryCreateSubmitting}
      >
        {categoryCreateSubmitting ? 'Creating...' : 'Create category'}
      </button>
    </form>
  </Modal>
{/if}

{#if renameDialogOpen && renameTarget}
  <Modal
    title="Edit channel"
    closeLabel="Close edit channel dialog"
    onclose={closeRenameDialog}
  >
    {#if renameError}
      <p class="notice notice-error mb-4" role="alert">{renameError}</p>
    {/if}

    <form
      class="space-y-5"
      onsubmit={handleRenameSubmit}
      novalidate
      data-testid="rename-channel-form"
    >
      <div class="space-y-1.5">
        <label for="channel-rename-name" class="text-sm font-medium">
          Channel name
        </label>
        <input
          bind:this={renameInput}
          id="channel-rename-name"
          type="text"
          class={`field ${renameNameError ? 'field-invalid' : ''}`}
          bind:value={renameName}
          onblur={onRenameNameBlur}
          maxlength={64}
          required
        />
        {#if renameNameError}
          <p class="text-sm text-danger">{renameNameError}</p>
        {/if}
      </div>

      <button
        type="submit"
        class="btn btn-primary w-full"
        disabled={renameSubmitting}
      >
        {renameSubmitting ? 'Saving...' : 'Save channel'}
      </button>
    </form>
  </Modal>
{/if}

{#if renameCategoryDialogOpen && renameCategoryTarget}
  <Modal
    title="Edit category"
    closeLabel="Close edit category dialog"
    onclose={closeCategoryRenameDialog}
  >
    {#if renameCategoryError}
      <p class="notice notice-error mb-4" role="alert">{renameCategoryError}</p>
    {/if}

    <form class="space-y-5" onsubmit={handleCategoryRenameSubmit} novalidate>
      <div class="space-y-1.5">
        <label for="category-rename-name" class="text-sm font-medium">
          Category name
        </label>
        <input
          bind:this={renameCategoryInput}
          id="category-rename-name"
          type="text"
          class={`field ${renameCategoryNameError ? 'field-invalid' : ''}`}
          bind:value={renameCategoryName}
          onblur={onRenameCategoryNameBlur}
          maxlength={64}
          required
        />
        {#if renameCategoryNameError}
          <p class="text-sm text-danger">{renameCategoryNameError}</p>
        {/if}
      </div>

      <button
        type="submit"
        class="btn btn-primary w-full"
        disabled={renameCategorySubmitting}
      >
        {renameCategorySubmitting ? 'Saving...' : 'Save category'}
      </button>
    </form>
  </Modal>
{/if}

{#if deleteDialogOpen && deleteTarget}
  <Modal
    title="Delete channel"
    closeLabel="Close delete channel dialog"
    onclose={closeDeleteDialog}
  >
    <p class="text-base">
      You are about to delete <strong>{deleteTarget.name}</strong>.
    </p>
    <p class="notice notice-error mt-4">
      This will permanently delete all messages in this channel
    </p>
    {#if deleteError}
      <p class="notice notice-error mt-4" role="alert">{deleteError}</p>
    {/if}

    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeDeleteDialog}
        disabled={deleteSubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void confirmDeleteChannel()}
        disabled={deleteSubmitting}
      >
        {deleteSubmitting ? 'Deleting...' : 'Delete channel'}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if deleteCategoryDialogOpen && deleteCategoryTarget}
  <Modal
    title="Delete category"
    closeLabel="Close delete category dialog"
    onclose={closeDeleteCategoryDialog}
  >
    <p class="text-base">
      You are about to delete <strong>{deleteCategoryTarget.name}</strong>.
    </p>
    <p class="mt-2 text-sm text-muted-foreground">
      Channels in this category will be moved to Uncategorized. No channels or
      messages are deleted.
    </p>
    {#if deleteCategoryError}
      <p class="notice notice-error mt-4" role="alert">{deleteCategoryError}</p>
    {/if}

    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeDeleteCategoryDialog}
        disabled={deleteCategorySubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void confirmDeleteCategory()}
        disabled={deleteCategorySubmitting}
      >
        {deleteCategorySubmitting ? 'Deleting...' : 'Delete category'}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if permissionsDialogOpen && permissionsTarget}
  <Modal
    title="Permission overrides"
    label="Channel permissions"
    description={`Channel: ${permissionsTarget.name}`}
    size="lg"
    closeLabel="Close channel permissions dialog"
    onclose={closePermissionsDialog}
  >
    {#if permissionsError}
      <p class="notice notice-error mb-4" role="alert">{permissionsError}</p>
    {/if}

    {#if permissionsLoading}
      <p class="text-sm text-muted-foreground">
        Loading permission overrides...
      </p>
    {:else if permissionRoles.length === 0}
      <p class="text-sm text-muted-foreground">
        No roles available for channel permission overrides.
      </p>
    {:else}
      <div class="grid gap-6 md:grid-cols-[180px_1fr]">
        <section aria-label="Roles">
          <h3 class="mb-1 px-2 text-sm font-medium text-muted-foreground">
            Roles
          </h3>
          <div class="grid gap-0.5">
            {#each permissionRoles as role (role.id)}
              <button
                type="button"
                class={`h-8 truncate rounded-lg px-2 text-left text-sm font-medium ${
                  selectedPermissionRoleId === role.id
                    ? 'bg-white/12 text-heading'
                    : 'text-muted-foreground hover:bg-white/5 hover:text-foreground'
                }`}
                aria-pressed={selectedPermissionRoleId === role.id}
                onclick={() => {
                  selectedPermissionRoleId = role.id
                }}
              >
                {role.name}
              </button>
            {/each}
          </div>
        </section>

        <section aria-label="Permission overrides">
          {#if selectedPermissionRoleEntry}
            {const selectedRole = $derived(selectedPermissionRoleEntry)}
            <h3 class="mb-2 text-sm font-medium text-muted-foreground">
              Permissions for {selectedRole.name}
            </h3>
            <div class="divide-y divide-border">
              {#each GUILD_PERMISSION_CATALOG as permission (permission.key)}
                {const currentState = $derived(
                  channelPermissionState(selectedRole.id, permission.mask),
                )}
                {const saving = $derived(
                  Boolean(
                    permissionSavingByKey[
                      permissionCellKey(selectedRole.id, permission.mask)
                    ],
                  ),
                )}
                <div class="flex items-start justify-between gap-6 py-3">
                  <div class="min-w-0">
                    <p class="text-base font-medium text-heading">
                      {permission.label}
                    </p>
                    <p class="text-sm text-muted-foreground">
                      {permission.description}
                    </p>
                  </div>
                  <fieldset
                    class="flex shrink-0 overflow-hidden rounded-lg border border-input"
                    disabled={saving}
                  >
                    <legend class="sr-only">
                      Override state for {permission.label}
                    </legend>
                    {#each PERMISSION_CHOICES as choice (choice.state)}
                      <label
                        class={`cursor-pointer px-3 py-1.5 text-xs font-medium has-focus-visible:outline-2 has-focus-visible:-outline-offset-2 has-focus-visible:outline-ring ${
                          currentState === choice.state
                            ? choice.selectedClass
                            : 'text-muted-foreground hover:bg-white/5'
                        }`}
                      >
                        <input
                          type="radio"
                          class="sr-only"
                          name={`permission-${selectedRole.id}-${permission.key}`}
                          checked={currentState === choice.state}
                          onchange={() =>
                            void setPermissionOverrideState(
                              selectedRole.id,
                              permission.mask,
                              choice.state,
                            )}
                          disabled={saving}
                          aria-label={`${choice.label} ${permission.label} for ${selectedRole.name}`}
                        />
                        {choice.label}
                      </label>
                    {/each}
                  </fieldset>
                </div>
              {/each}
            </div>
          {/if}
        </section>
      </div>
    {/if}
  </Modal>
{/if}
