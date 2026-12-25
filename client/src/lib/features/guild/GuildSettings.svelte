<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.

import { goto, replace } from '@mateothegreat/svelte5-router'
import { ApiError } from '$lib/api'
import Modal from '$lib/components/Modal.svelte'
import { toastState } from '$lib/feedback/toastStore.svelte'

import { guildState } from './guildStore.svelte'
import {
  ALL_ROLE_PERMISSIONS_BITFLAG,
  GUILD_PERMISSION_CATALOG,
  type GuildPermissionDefinition,
  hasGuildPermission,
  toggleGuildPermission,
} from './permissions'
import type { GuildBan, GuildRole } from './types'

const MAX_ICON_BYTES = 2 * 1024 * 1024
const allowedIconTypes = new Set(['image/png', 'image/jpeg', 'image/webp'])

type Props = {
  open: boolean
  guildSlug: string
  activeChannel?: string
  onClose?: () => void | Promise<void>
}

let { open, guildSlug, activeChannel = '', onClose }: Props = $props()
let guild = $derived(guildState.bySlug(guildSlug))
let isOwner = $derived(Boolean(guild?.isOwner))
let canEditGuild = $derived(guildState.can(guildSlug, 'MANAGE_GUILD'))
let canManageBans = $derived(guildState.can(guildSlug, 'BAN_MEMBERS'))
let roles = $derived(guildState.rolesForGuild(guildSlug))
let bans = $derived(guildState.bansForGuild(guildSlug))
let roleDragPreview = $state<GuildRole[] | null>(null)
let roleList = $derived(roleDragPreview ?? roles)

let initializedForSlug = $state<string | null>(null)
let rolesInitializedForSlug = $state<string | null>(null)
let bansInitializedForSlug = $state<string | null>(null)
let name = $state('')
let description = $state('')
let selectedIcon = $state<File | null>(null)
let nameError = $state<string | null>(null)
let iconError = $state<string | null>(null)
let errorMessage = $state<string | null>(null)
let statusMessage = $state<string | null>(null)
let saving = $state(false)

let rolesErrorMessage = $state<string | null>(null)
let rolesStatusMessage = $state<string | null>(null)
let draggedRoleId = $state<string | null>(null)
let roleReorderSubmitting = $state(false)
let bansErrorMessage = $state<string | null>(null)
let bansStatusMessage = $state<string | null>(null)
let unbanSubmittingBanId = $state<string | null>(null)

let createRoleDialogOpen = $state(false)
let createRoleName = $state('')
let createRoleColor = $state('#3366ff')
let createRoleNameError = $state<string | null>(null)
let createRoleColorError = $state<string | null>(null)
let createRoleError = $state<string | null>(null)
let createRoleSubmitting = $state(false)

let editRoleDialogOpen = $state(false)
let editRoleTarget = $state<GuildRole | null>(null)
let editRoleName = $state('')
let editRoleColor = $state('#3366ff')
let editRoleNameError = $state<string | null>(null)
let editRoleColorError = $state<string | null>(null)
let editRoleError = $state<string | null>(null)
let editRoleSubmitting = $state(false)

let deleteRoleDialogOpen = $state(false)
let deleteRoleTarget = $state<GuildRole | null>(null)
let deleteRoleError = $state<string | null>(null)
let deleteRoleSubmitting = $state(false)

let deleteGuildDialogOpen = $state(false)
let deleteGuildConfirmInput = $state('')
let deleteGuildError = $state<string | null>(null)
let deleteGuildSubmitting = $state(false)
let deleteGuildConfirmed = $derived(
  guild !== null && deleteGuildConfirmInput.trim() === guild.name,
)

let permissionsDialogOpen = $state(false)
let permissionsRoleTarget = $state<GuildRole | null>(null)
let permissionsBitflag = $state(0)
let permissionsSavingKey = $state<string | null>(null)
let permissionsError = $state<string | null>(null)
const permissionCatalog = GUILD_PERMISSION_CATALOG

function validateName(value: string): string | null {
  const trimmed = value.trim()
  if (!trimmed) return 'Guild name is required.'
  if (trimmed.length > 64) return 'Guild name must be 64 characters or less.'
  return null
}

function validateRoleName(value: string): string | null {
  const trimmed = value.trim()
  if (!trimmed) return 'Role name is required.'
  if (trimmed.length > 64) return 'Role name must be 64 characters or less.'
  return null
}

function validateRoleColor(value: string): string | null {
  const normalized = value.trim()
  if (!/^#[0-9a-fA-F]{6}$/.test(normalized)) {
    return 'Role color must be a hex color like #3366ff.'
  }
  return null
}

function messageFromError(err: unknown, fallback: string): string {
  if (err instanceof ApiError) return err.message
  if (err instanceof Error) return err.message
  return fallback
}

function resetForm() {
  if (!guild) return
  name = guild.name
  description = guild.description ?? ''
  selectedIcon = null
  nameError = null
  iconError = null
  errorMessage = null
  statusMessage = null
}

function resetRoleDialogs() {
  roleDragPreview = null
  draggedRoleId = null
  roleReorderSubmitting = false

  createRoleDialogOpen = false
  createRoleName = ''
  createRoleColor = '#3366ff'
  createRoleNameError = null
  createRoleColorError = null
  createRoleError = null

  editRoleDialogOpen = false
  editRoleTarget = null
  editRoleName = ''
  editRoleColor = '#3366ff'
  editRoleNameError = null
  editRoleColorError = null
  editRoleError = null

  deleteRoleDialogOpen = false
  deleteRoleTarget = null
  deleteRoleError = null

  deleteGuildDialogOpen = false
  deleteGuildConfirmInput = ''
  deleteGuildError = null

  permissionsDialogOpen = false
  permissionsRoleTarget = null
  permissionsBitflag = 0
  permissionsSavingKey = null
  permissionsError = null
}

$effect(() => {
  if (!open || !guild) return
  if (initializedForSlug === guild.slug) return
  initializedForSlug = guild.slug
  resetForm()
})

$effect(() => {
  if (!open || !guild || !isOwner) return
  if (rolesInitializedForSlug === guild.slug) return
  rolesInitializedForSlug = guild.slug
  rolesErrorMessage = null
  rolesStatusMessage = null
  void guildState.loadRoles(guild.slug).catch((err: unknown) => {
    rolesErrorMessage = messageFromError(err, 'Failed to load roles.')
  })
})

$effect(() => {
  if (!open || !guild || !canManageBans) return
  if (bansInitializedForSlug === guild.slug) return
  bansInitializedForSlug = guild.slug
  bansErrorMessage = null
  bansStatusMessage = null
  void guildState.loadBans(guild.slug).catch((err: unknown) => {
    bansErrorMessage = messageFromError(err, 'Failed to load ban list.')
  })
})

$effect(() => {
  if (open) return
  initializedForSlug = null
  rolesInitializedForSlug = null
  bansInitializedForSlug = null
  resetRoleDialogs()
  bansErrorMessage = null
  bansStatusMessage = null
  unbanSubmittingBanId = null
})

function onNameBlur() {
  nameError = validateName(name)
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

async function handleSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (saving || !guild || !canEditGuild) return
  const previousSlug = guild.slug

  errorMessage = null
  statusMessage = null
  nameError = validateName(name)
  if (nameError || iconError) return

  saving = true
  try {
    const updated = await guildState.updateGuild(
      previousSlug,
      {
        name: name.trim(),
        description: description.trim() ? description.trim() : null,
      },
      selectedIcon,
    )
    selectedIcon = null
    statusMessage = 'Guild settings saved.'
    // Renaming changes the slug, so the /:guild/:channel URL must follow it or
    // the shell would treat the old slug as unknown and bounce to home. It has
    // already replaced the old URL by now, so replace that one in turn.
    if (updated.slug !== previousSlug && activeChannel) {
      replace(`/${updated.slug}/${activeChannel}`)
    }
  } catch (err) {
    errorMessage = messageFromError(err, 'Failed to save guild settings.')
  } finally {
    saving = false
  }
}

function openCreateRoleDialog() {
  if (!isOwner) return
  createRoleDialogOpen = true
  createRoleName = ''
  createRoleColor = '#3366ff'
  createRoleNameError = null
  createRoleColorError = null
  createRoleError = null
}

function closeCreateRoleDialog() {
  createRoleDialogOpen = false
  createRoleName = ''
  createRoleColor = '#3366ff'
  createRoleNameError = null
  createRoleColorError = null
  createRoleError = null
}

function onCreateRoleNameBlur() {
  createRoleNameError = validateRoleName(createRoleName)
}

function onCreateRoleColorBlur() {
  createRoleColorError = validateRoleColor(createRoleColor)
}

async function handleCreateRoleSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (createRoleSubmitting || !guild || !isOwner) return

  createRoleError = null
  createRoleNameError = validateRoleName(createRoleName)
  createRoleColorError = validateRoleColor(createRoleColor)
  if (createRoleNameError || createRoleColorError) return

  createRoleSubmitting = true
  try {
    await guildState.createRole(guild.slug, {
      name: createRoleName.trim(),
      color: createRoleColor.trim().toLowerCase(),
    })
    closeCreateRoleDialog()
    rolesStatusMessage = 'Role created.'
  } catch (err) {
    createRoleError = messageFromError(err, 'Failed to create role.')
  } finally {
    createRoleSubmitting = false
  }
}

function openEditRoleDialog(role: GuildRole) {
  if (!isOwner || !role.canEdit) return
  editRoleTarget = role
  editRoleName = role.name
  editRoleColor = role.color
  editRoleNameError = null
  editRoleColorError = null
  editRoleError = null
  editRoleDialogOpen = true
}

function closeEditRoleDialog() {
  editRoleDialogOpen = false
  editRoleTarget = null
  editRoleName = ''
  editRoleColor = '#3366ff'
  editRoleNameError = null
  editRoleColorError = null
  editRoleError = null
}

function onEditRoleNameBlur() {
  editRoleNameError = validateRoleName(editRoleName)
}

function onEditRoleColorBlur() {
  editRoleColorError = validateRoleColor(editRoleColor)
}

async function handleEditRoleSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (editRoleSubmitting || !guild || !editRoleTarget || !isOwner) return

  editRoleError = null
  editRoleNameError = validateRoleName(editRoleName)
  editRoleColorError = validateRoleColor(editRoleColor)
  if (editRoleNameError || editRoleColorError) return

  editRoleSubmitting = true
  try {
    await guildState.updateRole(guild.slug, editRoleTarget.id, {
      name: editRoleName.trim(),
      color: editRoleColor.trim().toLowerCase(),
    })
    closeEditRoleDialog()
    rolesStatusMessage = 'Role saved.'
  } catch (err) {
    editRoleError = messageFromError(err, 'Failed to save role.')
  } finally {
    editRoleSubmitting = false
  }
}

function isOwnerPseudoRole(role: GuildRole): boolean {
  return role.id.startsWith('owner:')
}

function openPermissionsDialog(role: GuildRole) {
  if (!isOwner) return
  permissionsRoleTarget = role
  permissionsBitflag = isOwnerPseudoRole(role)
    ? ALL_ROLE_PERMISSIONS_BITFLAG
    : role.permissionsBitflag
  permissionsSavingKey = null
  permissionsError = null
  permissionsDialogOpen = true
}

function closePermissionsDialog() {
  permissionsDialogOpen = false
  permissionsRoleTarget = null
  permissionsBitflag = 0
  permissionsSavingKey = null
  permissionsError = null
}

async function handlePermissionToggle(
  permission: GuildPermissionDefinition,
  event: Event,
) {
  if (!guild || !isOwner || !permissionsRoleTarget) return
  if (permissionsSavingKey || !permissionsRoleTarget.canEdit) return

  const input = event.currentTarget as HTMLInputElement | null
  if (!input) return

  const previousBitflag = permissionsBitflag
  const nextBitflag = toggleGuildPermission(
    previousBitflag,
    permission.mask,
    input.checked,
  )
  if (nextBitflag === previousBitflag) return

  permissionsBitflag = nextBitflag
  permissionsSavingKey = permission.key
  permissionsError = null

  try {
    const updated = await guildState.updateRole(
      guild.slug,
      permissionsRoleTarget.id,
      {
        permissionsBitflag: nextBitflag,
      },
    )
    permissionsRoleTarget = updated
    permissionsBitflag = updated.permissionsBitflag
    rolesStatusMessage = `Permissions saved for ${updated.name}.`
  } catch (err) {
    permissionsBitflag = previousBitflag
    permissionsError = messageFromError(err, 'Failed to save role permissions.')
  } finally {
    permissionsSavingKey = null
  }
}

function permissionIsEnabled(permission: GuildPermissionDefinition): boolean {
  return hasGuildPermission(permissionsBitflag, permission)
}

function openDeleteRoleDialog(role: GuildRole) {
  if (!isOwner || !role.canDelete) return
  deleteRoleTarget = role
  deleteRoleError = null
  deleteRoleDialogOpen = true
}

function closeDeleteRoleDialog() {
  deleteRoleDialogOpen = false
  deleteRoleTarget = null
  deleteRoleError = null
}

async function confirmDeleteRole() {
  if (deleteRoleSubmitting || !guild || !deleteRoleTarget || !isOwner) return

  deleteRoleSubmitting = true
  deleteRoleError = null
  try {
    await guildState.deleteRole(guild.slug, deleteRoleTarget.id)
    closeDeleteRoleDialog()
    rolesStatusMessage = 'Role deleted.'
  } catch (err) {
    deleteRoleError = messageFromError(err, 'Failed to delete role.')
  } finally {
    deleteRoleSubmitting = false
  }
}

function openDeleteGuildDialog() {
  if (!isOwner) return
  deleteGuildConfirmInput = ''
  deleteGuildError = null
  deleteGuildDialogOpen = true
}

function closeDeleteGuildDialog() {
  deleteGuildDialogOpen = false
  deleteGuildConfirmInput = ''
  deleteGuildError = null
}

async function confirmDeleteGuild() {
  if (deleteGuildSubmitting || !guild || !isOwner || !deleteGuildConfirmed)
    return

  const deletedSlug = guild.slug
  deleteGuildSubmitting = true
  deleteGuildError = null
  try {
    await guildState.deleteGuild(deletedSlug)
    closeDeleteGuildDialog()
    await onClose?.()
    toastState.show({ variant: 'success', message: 'Guild deleted.' })
    await goto('/')
  } catch (err) {
    deleteGuildError = messageFromError(err, 'Failed to delete guild.')
  } finally {
    deleteGuildSubmitting = false
  }
}

function isFixedRole(role: GuildRole): boolean {
  return !role.canEdit || !role.canDelete
}

function isRoleReorderable(role: GuildRole): boolean {
  return isOwner && !isFixedRole(role) && !roleReorderSubmitting
}

function resolveDraggedRoleId(event: DragEvent): string | null {
  return draggedRoleId ?? event.dataTransfer?.getData('text/plain') ?? null
}

function reorderCustomRoles(
  currentRoles: GuildRole[],
  sourceRoleId: string,
  targetRoleId: string,
): GuildRole[] | null {
  const customRoles = currentRoles.filter((role) => !isFixedRole(role))
  const sourceIndex = customRoles.findIndex((role) => role.id === sourceRoleId)
  const targetIndex = customRoles.findIndex((role) => role.id === targetRoleId)
  if (sourceIndex < 0 || targetIndex < 0 || sourceIndex === targetIndex) {
    return null
  }

  const reorderedCustom = [...customRoles]
  const [moved] = reorderedCustom.splice(sourceIndex, 1)
  reorderedCustom.splice(targetIndex, 0, moved)

  let customIndex = 0
  return currentRoles.map((role) => {
    if (isFixedRole(role)) return role
    const next = reorderedCustom[customIndex]
    customIndex += 1
    return next
  })
}

async function persistRoleReorder(nextRoles: GuildRole[]) {
  if (!guild || roleReorderSubmitting) return
  roleReorderSubmitting = true
  rolesStatusMessage = null
  rolesErrorMessage = null
  roleDragPreview = nextRoles

  const roleIds = nextRoles
    .filter((role) => !isFixedRole(role))
    .map((role) => role.id)

  try {
    await guildState.reorderRoles(guild.slug, roleIds)
    roleDragPreview = null
    rolesStatusMessage = 'Role order updated.'
  } catch (err) {
    roleDragPreview = null
    rolesErrorMessage = messageFromError(err, 'Failed to reorder roles.')
  } finally {
    roleReorderSubmitting = false
  }
}

function handleRoleDragStart(event: DragEvent, role: GuildRole) {
  if (!isRoleReorderable(role)) return
  draggedRoleId = role.id
  event.dataTransfer?.setData('text/plain', role.id)
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move'
  }
}

function handleRoleDragOver(event: DragEvent, targetRole: GuildRole) {
  if (!isRoleReorderable(targetRole)) return
  const sourceRoleId = resolveDraggedRoleId(event)
  if (!sourceRoleId || sourceRoleId === targetRole.id) return
  event.preventDefault()
  if (event.dataTransfer) {
    event.dataTransfer.dropEffect = 'move'
  }
}

async function handleRoleDrop(event: DragEvent, targetRole: GuildRole) {
  if (!isRoleReorderable(targetRole)) return
  event.preventDefault()
  const sourceRoleId = resolveDraggedRoleId(event)
  draggedRoleId = null
  if (!sourceRoleId || sourceRoleId === targetRole.id) return

  const nextRoles = reorderCustomRoles(roleList, sourceRoleId, targetRole.id)
  if (!nextRoles) return
  await persistRoleReorder(nextRoles)
}

function handleRoleDragEnd() {
  draggedRoleId = null
}

function formatBanTimestamp(value: string): string {
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) {
    return value
  }
  return date.toLocaleString()
}

function banTargetLabel(ban: GuildBan): string {
  return ban.targetDisplayName ?? `@${ban.targetUsername}`
}

function banActorLabel(ban: GuildBan): string {
  return ban.actorDisplayName ?? `@${ban.actorUsername}`
}

async function confirmUnban(ban: GuildBan) {
  if (!guild || !canManageBans || unbanSubmittingBanId) return
  if (typeof window !== 'undefined') {
    const confirmed = window.confirm(
      `Unban ${banTargetLabel(ban)}? They will be allowed to rejoin with new invites.`,
    )
    if (!confirmed) return
  }

  unbanSubmittingBanId = ban.id
  bansErrorMessage = null
  bansStatusMessage = null
  try {
    await guildState.unban(guild.slug, ban.id)
    await guildState.loadBans(guild.slug, true)
    bansStatusMessage = `${banTargetLabel(ban)} was unbanned.`
  } catch (err) {
    bansErrorMessage = messageFromError(err, 'Failed to unban user.')
  } finally {
    unbanSubmittingBanId = null
  }
}

async function handleClose() {
  await onClose?.()
}
</script>

{#if open}
  <Modal
    title="Guild settings"
    label="Guild settings"
    size="lg"
    closeLabel="Close guild settings"
    onclose={() => void handleClose()}
  >
    {#if !guild}
      <p class="notice notice-error">
        Guild not found.
      </p>
    {:else if !canEditGuild && !canManageBans && !isOwner}
      <p class="notice notice-error">
        You need the Manage guild or Ban members permission to access guild settings.
      </p>
    {:else}
      {#if canEditGuild}
        {#if statusMessage}
          <p class="notice notice-success mb-4">
            {statusMessage}
          </p>
        {/if}
        {#if errorMessage}
          <p class="notice notice-error mb-4" role="alert">
            {errorMessage}
          </p>
        {/if}

        <form class="space-y-4" onsubmit={handleSubmit} novalidate>
          <div class="space-y-1">
            <label for="guild-settings-name" class="text-sm font-medium">Guild name</label>
            <input
              id="guild-settings-name"
              type="text"
              class={`field ${nameError ? 'field-invalid' : ''}`}
              bind:value={name}
              onblur={onNameBlur}
              maxlength={64}
              required
            />
            {#if nameError}
              <p class="text-sm text-danger">{nameError}</p>
            {/if}
          </div>

          <div class="space-y-1">
            <label for="guild-settings-description" class="text-sm font-medium">Description</label>
            <textarea
              id="guild-settings-description"
              class="field h-24"
              bind:value={description}
              maxlength={512}
            ></textarea>
          </div>

          <div class="space-y-1">
            <label for="guild-settings-icon" class="text-sm font-medium">Guild icon (optional)</label>
            <input
              id="guild-settings-icon"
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
            disabled={saving}
          >
            {saving ? 'Saving...' : 'Save Guild'}
          </button>
        </form>
      {/if}

      {#if isOwner}
        <section class="mt-8 border-t pt-6" aria-labelledby="guild-roles-heading">
          <div class="mb-3 flex items-center justify-between gap-2">
            <div>
              <h3 id="guild-roles-heading" class="text-lg font-bold text-heading">Roles</h3>
              <p class="text-sm text-muted-foreground">
                Owner role appears first, custom roles in hierarchy order, and @everyone remains last.
              </p>
            </div>
            <button
              type="button"
              class="btn btn-secondary"
              onclick={openCreateRoleDialog}
            >
              Create role
            </button>
          </div>

          {#if rolesStatusMessage}
            <p class="notice notice-success mb-3">
              {rolesStatusMessage}
            </p>
          {/if}
          {#if rolesErrorMessage}
            <p class="notice notice-error mb-3" role="alert">
              {rolesErrorMessage}
            </p>
          {/if}

          {#if roleList.length === 0}
            <p class="text-sm text-muted-foreground">
              No roles available.
            </p>
          {:else}
            <ul class="space-y-2">
              {#each roleList as role (role.id)}
                <li
                  class={`flex items-center justify-between gap-3 rounded-lg p-3 ${
                    role.isSystem
                      ? 'bg-background'
                      : 'bg-background'
                  }`}
                  data-testid={`guild-role-item-${role.id}`}
                  draggable={isRoleReorderable(role)}
                  ondragstart={(event) => handleRoleDragStart(event, role)}
                  ondragover={(event) => handleRoleDragOver(event, role)}
                  ondrop={(event) => void handleRoleDrop(event, role)}
                  ondragend={handleRoleDragEnd}
                >
                  <div class="min-w-0">
                    <div class="flex items-center gap-2">
                      <span
                        class="inline-block h-3 w-3 shrink-0 rounded-full border border-border"
                        style={`background-color: ${role.color}`}
                        aria-hidden="true"
                      ></span>
                      <p
                        class="truncate text-sm font-medium text-foreground"
                        data-testid="guild-role-name"
                      >
                        {role.name}
                      </p>
                    </div>
                    <div class="mt-1 flex items-center gap-2 text-xs text-muted-foreground">
                      {#if role.isSystem}
                        <span class="rounded-md bg-white/8 px-1.5 py-0.5">System role</span>
                      {/if}
                      {#if isFixedRole(role)}
                        <span class="rounded-md bg-white/8 px-1.5 py-0.5">Fixed position</span>
                      {:else}
                        <span class="rounded-md bg-white/8 px-1.5 py-0.5">Drag to reorder</span>
                      {/if}
                      <span>Color: {role.color}</span>
                    </div>
                  </div>

                  <div class="flex shrink-0 items-center gap-2">
                    <button
                      type="button"
                      class="btn btn-secondary btn-sm"
                      onclick={() => openPermissionsDialog(role)}
                      aria-label={`Edit permissions for ${role.name}`}
                    >
                      Permissions
                    </button>
                    {#if role.canEdit}
                      <button
                        type="button"
                        class="btn btn-secondary btn-sm"
                        onclick={() => openEditRoleDialog(role)}
                        aria-label={`Edit role ${role.name}`}
                      >
                        Edit
                      </button>
                    {/if}
                    {#if role.canDelete}
                      <button
                        type="button"
                        class="btn btn-danger btn-sm"
                        onclick={() => openDeleteRoleDialog(role)}
                        aria-label={`Delete role ${role.name}`}
                      >
                        Delete
                      </button>
                    {/if}
                  </div>
                </li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}

      {#if canManageBans}
        <section class={canEditGuild || isOwner ? 'mt-8 border-t pt-6' : ''} aria-labelledby="guild-ban-list-heading">
          <div class="mb-3">
            <h3 id="guild-ban-list-heading" class="text-lg font-bold text-heading">Ban list</h3>
            <p class="text-sm text-muted-foreground">
              Active guild bans can be reviewed here and revoked when needed.
            </p>
          </div>

          {#if bansStatusMessage}
            <p class="notice notice-success mb-3">
              {bansStatusMessage}
            </p>
          {/if}
          {#if bansErrorMessage}
            <p class="notice notice-error mb-3" role="alert">
              {bansErrorMessage}
            </p>
          {/if}

          {#if bans.length === 0}
            <p class="text-sm text-muted-foreground">
              No active bans.
            </p>
          {:else}
            <ul class="space-y-2">
              {#each bans as ban (ban.id)}
                <li class="flex items-start justify-between gap-6 rounded-lg px-3 py-2.5 hover:bg-white/4">
                  <div class="min-w-0 space-y-1">
                    <p class="text-sm font-medium text-foreground">
                      {banTargetLabel(ban)} <span class="text-xs text-muted-foreground">(@{ban.targetUsername})</span>
                    </p>
                    <p class="text-xs text-muted-foreground">
                      Reason: {ban.reason}
                    </p>
                    <p class="text-xs text-muted-foreground">
                      Banned by {banActorLabel(ban)} on {formatBanTimestamp(ban.createdAt)}
                    </p>
                  </div>
                  <button
                    type="button"
                    class="btn btn-danger btn-sm"
                    onclick={() => void confirmUnban(ban)}
                    disabled={unbanSubmittingBanId !== null}
                    aria-label={`Unban user ${ban.targetUsername}`}
                  >
                    {#if unbanSubmittingBanId === ban.id}
                      Unbanning...
                    {:else}
                      Unban
                    {/if}
                  </button>
                </li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}

      {#if isOwner}
        <section
          class="mt-8 border-t pt-6"
          aria-labelledby="guild-danger-zone-heading"
        >
          <h3
            id="guild-danger-zone-heading"
            class="text-base font-semibold text-danger"
          >
            Danger Zone
          </h3>
          <div
            class="mt-3 flex flex-col gap-3 rounded-md border border-destructive/30 bg-destructive/5 p-4 sm:flex-row sm:items-center sm:justify-between"
          >
            <div>
              <p class="text-sm font-medium text-foreground">Delete guild</p>
              <p class="text-sm text-muted-foreground">
                Permanently deletes this guild and all of its channels,
                messages, roles, and members. This cannot be undone.
              </p>
            </div>
            <button
              type="button"
              class="btn btn-danger"
              onclick={openDeleteGuildDialog}
            >
              Delete guild
            </button>
          </div>
        </section>
      {/if}
    {/if}
  </Modal>

  {#if isOwner && createRoleDialogOpen}
    <Modal
      title="Create role"
      label="Create role"
      onclose={closeCreateRoleDialog}
    >
      <form class="space-y-4" onsubmit={handleCreateRoleSubmit} data-testid="create-role-form">
        <div class="space-y-1">
          <label for="guild-role-create-name" class="text-sm font-medium">Role name</label>
          <input
            id="guild-role-create-name"
            type="text"
            class={`field ${createRoleNameError ? 'field-invalid' : ''}`}
            bind:value={createRoleName}
            onblur={onCreateRoleNameBlur}
            maxlength={64}
            required
          />
          {#if createRoleNameError}
            <p class="text-sm text-danger">{createRoleNameError}</p>
          {/if}
        </div>

        <div class="space-y-1">
          <label for="guild-role-create-color" class="text-sm font-medium">Role color</label>
          <input
            id="guild-role-create-color"
            type="color"
            class="h-10 w-20 rounded-lg border border-input bg-well p-1"
            bind:value={createRoleColor}
            onblur={onCreateRoleColorBlur}
          />
          {#if createRoleColorError}
            <p class="text-sm text-danger">{createRoleColorError}</p>
          {/if}
        </div>

        {#if createRoleError}
          <p class="notice notice-error" role="alert">
            {createRoleError}
          </p>
        {/if}

        <button
          type="submit"
          class="btn btn-primary w-full"
          disabled={createRoleSubmitting}
        >
          {createRoleSubmitting ? 'Creating...' : 'Create role'}
        </button>
      </form>
    </Modal>
  {/if}

  {#if isOwner && editRoleDialogOpen && editRoleTarget}
    <Modal
      title="Edit role"
      label="Edit role"
      onclose={closeEditRoleDialog}
    >
      <form class="space-y-4" onsubmit={handleEditRoleSubmit} data-testid="edit-role-form">
        <div class="space-y-1">
          <label for="guild-role-edit-name" class="text-sm font-medium">Role name</label>
          <input
            id="guild-role-edit-name"
            type="text"
            class={`field ${editRoleNameError ? 'field-invalid' : ''}`}
            bind:value={editRoleName}
            onblur={onEditRoleNameBlur}
            maxlength={64}
            required
          />
          {#if editRoleNameError}
            <p class="text-sm text-danger">{editRoleNameError}</p>
          {/if}
        </div>

        <div class="space-y-1">
          <label for="guild-role-edit-color" class="text-sm font-medium">Role color</label>
          <input
            id="guild-role-edit-color"
            type="color"
            class="h-10 w-20 rounded-lg border border-input bg-well p-1"
            bind:value={editRoleColor}
            onblur={onEditRoleColorBlur}
          />
          {#if editRoleColorError}
            <p class="text-sm text-danger">{editRoleColorError}</p>
          {/if}
        </div>

        {#if editRoleError}
          <p class="notice notice-error" role="alert">
            {editRoleError}
          </p>
        {/if}

        <button
          type="submit"
          class="btn btn-primary w-full"
          disabled={editRoleSubmitting}
        >
          {editRoleSubmitting ? 'Saving...' : 'Save role'}
        </button>
      </form>
    </Modal>
  {/if}

  {#if isOwner && permissionsDialogOpen && permissionsRoleTarget}
    <Modal
      title="Role permissions"
      label="Role permissions"
      description={`Managing permissions for ${permissionsRoleTarget.name}`}
      size="md"
      onclose={closePermissionsDialog}
    >

      {#if isOwnerPseudoRole(permissionsRoleTarget)}
        <p class="mb-3 rounded-lg bg-primary/20 px-3 py-2 text-sm text-mention">
          The Owner role always has all permissions implicitly and cannot be modified.
        </p>
      {/if}

      {#if permissionsError}
        <p class="notice notice-error mb-3" role="alert">
          {permissionsError}
        </p>
      {/if}

      <ul class="space-y-2">
        {#each permissionCatalog as permission (permission.key)}
          <li class="flex items-start justify-between gap-6 rounded-lg px-3 py-2.5 hover:bg-white/4">
            <div class="min-w-0">
              <p class="text-sm font-medium text-foreground">{permission.label}</p>
              <p class="text-xs text-muted-foreground">{permission.description}</p>
            </div>
            <label class="flex shrink-0 items-center gap-2">
              <input
                type="checkbox"
                class="h-4 w-4 accent-primary"
                checked={permissionIsEnabled(permission)}
                onchange={(event) => void handlePermissionToggle(permission, event)}
                disabled={!permissionsRoleTarget.canEdit || permissionsSavingKey !== null}
                aria-label={permission.label}
              />
              <span class="text-xs text-muted-foreground">
                {permissionIsEnabled(permission) ? 'On' : 'Off'}
              </span>
            </label>
          </li>
        {/each}
      </ul>

      {#if permissionsSavingKey}
        <p class="mt-3 text-xs text-muted-foreground" aria-live="polite">
          Saving permission change...
        </p>
      {/if}
    </Modal>
  {/if}

  {#if isOwner && deleteRoleDialogOpen && deleteRoleTarget}
    <Modal
      title="Delete role"
      label="Delete role"
      onclose={closeDeleteRoleDialog}
    >
      <p class="mb-3 text-sm text-foreground">
        You are about to delete <strong>{deleteRoleTarget.name}</strong>.
      </p>
      <p class="notice notice-error mb-4">
        This action is irreversible and removes this role from all assigned members.
      </p>

      {#if deleteRoleError}
        <p class="notice notice-error mb-4" role="alert">
          {deleteRoleError}
        </p>
      {/if}

      {#snippet footer()}
        <button
          type="button"
          class="btn btn-secondary"
          onclick={closeDeleteRoleDialog}
          disabled={deleteRoleSubmitting}
        >
          Cancel
        </button>
        <button
          type="button"
          class="btn btn-danger"
          onclick={() => void confirmDeleteRole()}
          disabled={deleteRoleSubmitting}
        >
          {deleteRoleSubmitting ? 'Deleting...' : 'Delete role'}
        </button>
      {/snippet}
    </Modal>
  {/if}

  {#if isOwner && deleteGuildDialogOpen && guild}
    <Modal
      title={`Delete ${guild.name}`}
      label="Delete guild"
      onclose={closeDeleteGuildDialog}
    >
      <p class="mb-3 text-sm text-foreground">
        This permanently deletes <strong>{guild.name}</strong> and all of its
        channels, messages, roles, and members.
      </p>
      <p class="notice notice-error mb-4">
        This action is irreversible.
      </p>

      <p class="mb-2 text-sm text-foreground">
        Type <strong>{guild.name}</strong> to confirm:
      </p>
      <input
        type="text"
        class="field"
        bind:value={deleteGuildConfirmInput}
        placeholder={guild.name}
        aria-label={`Type ${guild.name} to confirm`}
        autocomplete="off"
        disabled={deleteGuildSubmitting}
      />

      {#if deleteGuildError}
        <p
          class="notice notice-error mb-4"
          role="alert"
        >
          {deleteGuildError}
        </p>
      {/if}

      {#snippet footer()}
        <button
          type="button"
          class="btn btn-secondary"
          onclick={closeDeleteGuildDialog}
          disabled={deleteGuildSubmitting}
        >
          Cancel
        </button>
        <button
          type="button"
          class="btn btn-danger"
          onclick={() => void confirmDeleteGuild()}
          disabled={deleteGuildSubmitting || !deleteGuildConfirmed}
        >
          {deleteGuildSubmitting ? 'Deleting...' : 'Delete guild'}
        </button>
      {/snippet}
    </Modal>
  {/if}
{/if}
