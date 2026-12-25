<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { untrack } from 'svelte'
import { ApiError } from '$lib/api'
import Avatar from '$lib/components/Avatar.svelte'
import Icon from '$lib/components/Icon.svelte'
import type { IconName } from '$lib/components/icons'
import Modal from '$lib/components/Modal.svelte'
import Popover from '$lib/components/Popover.svelte'
import { guildState } from '$lib/features/guild/guildStore.svelte'
import {
  ALL_ROLE_PERMISSIONS_BITFLAG,
  GUILD_PERMISSION_CATALOG,
} from '$lib/features/guild/permissions'
import type {
  GuildMember,
  GuildRole,
  PresenceStatus,
} from '$lib/features/guild/types'
import { blockState } from '$lib/features/identity/blockStore.svelte'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import ModLogPanel from '$lib/features/moderation/ModLogPanel.svelte'
import {
  type BanDeleteMessageWindow,
  createBan,
  createKick,
  createMute,
  createUserReport,
  type ReportCategory,
} from '$lib/features/moderation/moderationApi'
import ReportDialog from '$lib/features/moderation/ReportDialog.svelte'
import ReportQueuePanel from '$lib/features/moderation/ReportQueuePanel.svelte'
import UserMessageHistoryPanel from '$lib/features/moderation/UserMessageHistoryPanel.svelte'
import { toastState } from '$lib/feedback/toastStore.svelte'
import { presenceState } from './presenceStore.svelte'

type Props = {
  activeGuild: string
}

type ModerationPermission =
  | 'MUTE_MEMBERS'
  | 'KICK_MEMBERS'
  | 'BAN_MEMBERS'
  | 'VIEW_MOD_LOG'
  | 'MANAGE_MESSAGES'

type MuteDurationPreset = '1h' | '24h' | '7d' | 'custom' | 'permanent'
type BanDeletePreset = BanDeleteMessageWindow

type MemberWithPresence = GuildMember & {
  presenceStatus: PresenceStatus
}

type MemberGroup = {
  id: string
  name: string
  color: string
  position: number
  members: MemberWithPresence[]
  onlineCount: number
  idleCount: number
  offlineCount: number
}

type MemberSidebarPanel = 'members' | 'mod-log' | 'report-queue'

type VirtualRow = {
  id: string
  kind: 'group' | 'member'
  top: number
  height: number
  group: MemberGroup
  member?: MemberWithPresence
}

const GROUP_ROW_HEIGHT = 40
const MEMBER_ROW_HEIGHT = 44
const VIRTUAL_OVERSCAN_PX = 240
const OWNER_ROLE_COLOR = '#f59e0b'
const MAX_MUTE_REASON_CHARS = 500
const REPORT_SUBMITTED_TOAST = 'Report submitted. A moderator will review it.'

const MODERATION_ACTIONS: Array<{
  permission: ModerationPermission
  label: string
}> = [
  { permission: 'MUTE_MEMBERS', label: 'Mute member' },
  { permission: 'KICK_MEMBERS', label: 'Kick member' },
  { permission: 'BAN_MEMBERS', label: 'Ban member' },
]

const MUTE_DURATION_PRESET_OPTIONS: Array<{
  value: MuteDurationPreset
  label: string
}> = [
  { value: '1h', label: '1 hour' },
  { value: '24h', label: '24 hours' },
  { value: '7d', label: '7 days' },
  { value: 'custom', label: 'Custom (minutes)' },
  { value: 'permanent', label: 'Permanent' },
]

let { activeGuild }: Props = $props()

let loading = $state(false)
let errorMessage = $state<string | null>(null)
let statusMessage = $state<string | null>(null)
let selectedMemberId = $state<string | null>(null)
let popoverAnchor = $state({ x: 0, y: 0 })
let assignPanelMemberId = $state<string | null>(null)
let pendingMemberId = $state<string | null>(null)
let pendingBlockUserId = $state<string | null>(null)
let muteDialogMemberId = $state<string | null>(null)
let muteDurationPreset = $state<MuteDurationPreset>('24h')
let muteCustomMinutes = $state('60')
let muteReason = $state('')
let muteSubmitting = $state(false)
let kickDialogMemberId = $state<string | null>(null)
let kickReason = $state('')
let kickSubmitting = $state(false)
let banDialogMemberId = $state<string | null>(null)
let banReason = $state('')
let banDeleteWindow = $state<BanDeletePreset>('none')
let banSubmitting = $state(false)
let reportDialogMemberId = $state<string | null>(null)
let reportSubmitting = $state(false)
let reportError = $state<string | null>(null)
let messageHistoryMemberId = $state<string | null>(null)
let roleOverridesByMember = $state<Record<string, string[]>>({})
let scrollTop = $state(0)
let viewportHeight = $state(240)
let listViewport = $state<HTMLDivElement | null>(null)
let activePanel = $state<MemberSidebarPanel>('members')

let memberRoleData = $derived(guildState.memberRoleDataForGuild(activeGuild))
let members = $derived(memberRoleData.members)
let roles = $derived(memberRoleData.roles)
let assignableRoleIdSet = $derived(new Set(memberRoleData.assignableRoleIds))
let assignableRoles = $derived(
  roles.filter((role) => assignableRoleIdSet.has(role.id)),
)

let membersWithPresence = $derived.by(() => {
  const _presenceVersion = presenceState.version
  const _blockVersion = blockState.version
  void _presenceVersion
  void _blockVersion
  return members
    .map((member) => ({
      ...member,
      presenceStatus: presenceState.statusFor(
        member.userId,
        member.presenceStatus,
      ),
    }))
    .filter((member) => !blockState.isBlocked(member.userId))
})

let currentUserId = $derived(identityState.session?.user.id ?? null)
let currentViewer = $derived(
  currentUserId
    ? (membersWithPresence.find((member) => member.userId === currentUserId) ??
        null)
    : null,
)
let viewerPermissionBitflag = $derived(
  currentViewer ? effectivePermissionBitflag(currentViewer) : 0,
)
let moderationActions = $derived(
  MODERATION_ACTIONS.filter((action) => viewerHasPermission(action.permission)),
)
let canViewUserMessageHistory = $derived(
  viewerHasPermission('MANAGE_MESSAGES') || viewerHasPermission('KICK_MEMBERS'),
)
let canViewModerationLog = $derived(viewerHasPermission('VIEW_MOD_LOG'))

let groupedMembers = $derived.by(() => {
  const grouped = new Map<string, MemberGroup>()

  for (const member of membersWithPresence) {
    const groupMeta = groupForMember(member)
    const existing = grouped.get(groupMeta.id)
    if (existing) {
      existing.members.push(member)
      incrementPresenceCount(existing, member.presenceStatus)
      continue
    }

    const created: MemberGroup = {
      ...groupMeta,
      members: [member],
      onlineCount: 0,
      idleCount: 0,
      offlineCount: 0,
    }
    incrementPresenceCount(created, member.presenceStatus)
    grouped.set(groupMeta.id, created)
  }

  const orderedGroups = [...grouped.values()].sort(
    (left, right) =>
      left.position - right.position || left.name.localeCompare(right.name),
  )

  for (const group of orderedGroups) {
    group.members.sort(compareMembers)
  }

  return orderedGroups
})

let virtualRows = $derived.by(() => {
  let top = 0
  const rows: VirtualRow[] = []

  for (const group of groupedMembers) {
    rows.push({
      id: `group-${group.id}`,
      kind: 'group',
      top,
      height: GROUP_ROW_HEIGHT,
      group,
    })
    top += GROUP_ROW_HEIGHT

    for (const member of group.members) {
      rows.push({
        id: `member-${member.userId}`,
        kind: 'member',
        top,
        height: MEMBER_ROW_HEIGHT,
        group,
        member,
      })
      top += MEMBER_ROW_HEIGHT
    }
  }

  return {
    rows,
    totalHeight: top,
  }
})

let visibleRows = $derived.by(() => {
  const start = Math.max(0, scrollTop - VIRTUAL_OVERSCAN_PX)
  const end = scrollTop + viewportHeight + VIRTUAL_OVERSCAN_PX
  return virtualRows.rows.filter(
    (row) => row.top + row.height >= start && row.top <= end,
  )
})

let selectedMember = $derived(
  selectedMemberId
    ? (membersWithPresence.find(
        (member) => member.userId === selectedMemberId,
      ) ?? null)
    : null,
)
let selectedMemberBlocked = $derived(
  selectedMember ? blockState.isBlocked(selectedMember.userId) : false,
)
let muteDialogMember = $derived(
  muteDialogMemberId
    ? (membersWithPresence.find(
        (member) => member.userId === muteDialogMemberId,
      ) ?? null)
    : null,
)
let kickDialogMember = $derived(
  kickDialogMemberId
    ? (membersWithPresence.find(
        (member) => member.userId === kickDialogMemberId,
      ) ?? null)
    : null,
)
let banDialogMember = $derived(
  banDialogMemberId
    ? (membersWithPresence.find(
        (member) => member.userId === banDialogMemberId,
      ) ?? null)
    : null,
)
let messageHistoryMember = $derived(
  messageHistoryMemberId
    ? (membersWithPresence.find(
        (member) => member.userId === messageHistoryMemberId,
      ) ?? null)
    : null,
)
let reportDialogMember = $derived(
  reportDialogMemberId
    ? (membersWithPresence.find(
        (member) => member.userId === reportDialogMemberId,
      ) ?? null)
    : null,
)

function messageFromError(err: unknown, fallback: string): string {
  if (err instanceof ApiError) return err.message
  if (err instanceof Error) return err.message
  return fallback
}

function normalizeRoleIds(roleIds: string[]): string[] {
  const seen = new Set<string>()
  const normalized: string[] = []
  for (const roleId of roleIds) {
    const trimmed = roleId.trim()
    if (!trimmed || seen.has(trimmed)) continue
    seen.add(trimmed)
    normalized.push(trimmed)
  }
  return normalized
}

function roleIdsForMember(member: GuildMember): string[] {
  return roleOverridesByMember[member.userId] ?? member.roleIds
}

function roleName(roleId: string): string {
  const role = roles.find((item) => item.id === roleId)
  return role?.name ?? roleId
}

function roleColor(roleId: string): string {
  return roles.find((item) => item.id === roleId)?.color ?? '#99aab5'
}

function statusLabel(status: PresenceStatus): string {
  if (status === 'online') return 'Online'
  if (status === 'idle') return 'Idle'
  return 'Offline'
}

function statusDotClass(status: PresenceStatus): string {
  if (status === 'online') return 'bg-positive'
  if (status === 'idle') return 'bg-warning'
  return 'bg-[#82838b]'
}

function statusRank(status: PresenceStatus): number {
  if (status === 'online') return 0
  if (status === 'idle') return 1
  return 2
}

function compareMembers(
  left: MemberWithPresence,
  right: MemberWithPresence,
): number {
  const byStatus =
    statusRank(left.presenceStatus) - statusRank(right.presenceStatus)
  if (byStatus !== 0) return byStatus

  const byUsername = left.username.localeCompare(right.username, undefined, {
    sensitivity: 'base',
  })
  if (byUsername !== 0) return byUsername

  return left.userId.localeCompare(right.userId)
}

function incrementPresenceCount(
  group: MemberGroup,
  status: PresenceStatus,
): void {
  if (status === 'online') {
    group.onlineCount += 1
    return
  }
  if (status === 'idle') {
    group.idleCount += 1
    return
  }
  group.offlineCount += 1
}

function groupForMember(member: GuildMember): {
  id: string
  name: string
  color: string
  position: number
} {
  if (member.isOwner) {
    return {
      id: `owner-${member.userId}`,
      name: 'Owner',
      color: OWNER_ROLE_COLOR,
      position: -1,
    }
  }

  const memberRoleIds = roleIdsForMember(member)
  for (const roleId of memberRoleIds) {
    const role = roles.find((candidate) => candidate.id === roleId)
    if (!role || role.isDefault) continue
    return {
      id: role.id,
      name: role.name,
      color: role.color,
      position: role.position,
    }
  }

  const defaultRole =
    roles.find((role) => role.isDefault) ??
    roles.find((role) => role.name === '@everyone')

  if (defaultRole) {
    return {
      id: defaultRole.id,
      name: defaultRole.name,
      color: defaultRole.color,
      position: defaultRole.position,
    }
  }

  return {
    id: 'everyone-fallback',
    name: '@everyone',
    color: '#99aab5',
    position: 2_147_483_647,
  }
}

function effectivePermissionBitflag(member: GuildMember): number {
  if (member.isOwner) return ALL_ROLE_PERMISSIONS_BITFLAG

  const defaultRole =
    roles.find((role) => role.isDefault) ??
    roles.find((role) => role.name === '@everyone')
  let effective = defaultRole?.permissionsBitflag ?? 0

  for (const roleId of member.roleIds) {
    const role = roles.find((candidate) => candidate.id === roleId)
    if (!role) continue
    effective |= role.permissionsBitflag
  }

  return effective
}

function permissionMask(permission: ModerationPermission): number {
  return (
    GUILD_PERMISSION_CATALOG.find((entry) => entry.key === permission)?.mask ??
    0
  )
}

function viewerHasPermission(permission: ModerationPermission): boolean {
  if (currentViewer?.isOwner) return true
  const mask = permissionMask(permission)
  return mask !== 0 && (viewerPermissionBitflag & mask) === mask
}

function canAssignRoles(member: GuildMember): boolean {
  return (
    memberRoleData.canManageRoles &&
    member.canAssignRoles &&
    assignableRoles.length > 0
  )
}

function openMemberPopover(event: Event, member: GuildMember): void {
  const row = event.currentTarget
  if (row instanceof HTMLElement) {
    const { left, top } = row.getBoundingClientRect()
    popoverAnchor = { x: left - 16, y: top }
  }
  selectedMemberId = member.userId
  assignPanelMemberId = null
  statusMessage = null
}

function closeMemberPopover(): void {
  selectedMemberId = null
  assignPanelMemberId = null
}

function setActivePanel(panel: MemberSidebarPanel): void {
  activePanel = panel
  if (panel === 'members') return
  closeMemberPopover()
  closeMuteDialog()
  closeKickDialog()
  closeBanDialog()
  closeMessageHistory()
  closeReportDialog()
  errorMessage = null
  statusMessage = null
}

function toggleAssignPanel(member: GuildMember): void {
  if (!canAssignRoles(member)) return
  assignPanelMemberId =
    assignPanelMemberId === member.userId ? null : member.userId
}

function handleMemberContextMenu(event: MouseEvent, member: GuildMember): void {
  event.preventDefault()
  openMemberPopover(event, member)
}

function handleMemberKeydown(event: KeyboardEvent, member: GuildMember): void {
  if (
    event.key === 'Enter' ||
    event.key === 'ContextMenu' ||
    (event.shiftKey && event.key === 'F10')
  ) {
    event.preventDefault()
    openMemberPopover(event, member)
  }
}

function handleListScroll(event: Event): void {
  const target = event.currentTarget as HTMLDivElement | null
  if (!target) return
  scrollTop = target.scrollTop
  viewportHeight = target.clientHeight || 240
}

function nextRoleIds(
  currentRoleIds: string[],
  roleId: string,
  enabled: boolean,
): string[] {
  const mutableRoleIds = currentRoleIds.filter((id) =>
    assignableRoleIdSet.has(id),
  )
  const immutableRoleIds = currentRoleIds.filter(
    (id) => !assignableRoleIdSet.has(id),
  )
  const nextMutableRoleIds = enabled
    ? [...mutableRoleIds, roleId]
    : mutableRoleIds.filter((id) => id !== roleId)
  return normalizeRoleIds([...immutableRoleIds, ...nextMutableRoleIds])
}

async function applyRoleToggle(
  member: GuildMember,
  roleId: string,
  enabled: boolean,
): Promise<void> {
  if (pendingMemberId || !canAssignRoles(member)) return
  const previousRoleIds = roleIdsForMember(member)
  const updatedRoleIds = nextRoleIds(previousRoleIds, roleId, enabled)
  if (
    previousRoleIds.length === updatedRoleIds.length &&
    previousRoleIds.every((role, index) => role === updatedRoleIds[index])
  ) {
    return
  }

  pendingMemberId = member.userId
  errorMessage = null
  roleOverridesByMember = {
    ...roleOverridesByMember,
    [member.userId]: updatedRoleIds,
  }

  try {
    await guildState.updateMemberRoles(activeGuild, member.userId, {
      roleIds: updatedRoleIds,
    })
    const nextOverrides = { ...roleOverridesByMember }
    delete nextOverrides[member.userId]
    roleOverridesByMember = nextOverrides
    statusMessage = `Roles updated for ${member.displayName}.`
  } catch (err) {
    const nextOverrides = { ...roleOverridesByMember }
    delete nextOverrides[member.userId]
    roleOverridesByMember = nextOverrides
    errorMessage = messageFromError(err, 'Failed to update member roles.')
  } finally {
    pendingMemberId = null
  }
}

async function handleRoleToggle(
  member: GuildMember,
  role: GuildRole,
  event: Event,
): Promise<void> {
  const input = event.currentTarget as HTMLInputElement | null
  if (!input) return
  await applyRoleToggle(member, role.id, input.checked)
}

function triggerSendDm(member: GuildMember): void {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(
      new CustomEvent('discool:open-dm-intent', {
        detail: {
          guildSlug: activeGuild,
          userId: member.userId,
        },
      }),
    )
  }
  closeMemberPopover()
}

function resetMuteDialogState(): void {
  muteDurationPreset = '24h'
  muteCustomMinutes = '60'
  muteReason = ''
  muteSubmitting = false
}

function openModerationDialog(
  permission: ModerationPermission,
  member: GuildMember,
): void {
  closeMemberPopover()
  if (permission === 'MUTE_MEMBERS') openMuteDialog(member)
  else if (permission === 'KICK_MEMBERS') openKickDialog(member)
  else if (permission === 'BAN_MEMBERS') openBanDialog(member)
}

function openMuteDialog(member: GuildMember): void {
  if (member.userId === currentUserId) {
    errorMessage = 'Cannot mute yourself.'
    return
  }
  muteDialogMemberId = member.userId
  resetMuteDialogState()
  errorMessage = null
  statusMessage = null
}

function closeMuteDialog(): void {
  muteDialogMemberId = null
  resetMuteDialogState()
}

function resetKickDialogState(): void {
  kickReason = ''
  kickSubmitting = false
}

function openKickDialog(member: GuildMember): void {
  if (member.userId === currentUserId) {
    errorMessage = 'Cannot kick yourself.'
    return
  }
  kickDialogMemberId = member.userId
  resetKickDialogState()
  errorMessage = null
  statusMessage = null
}

function closeKickDialog(): void {
  kickDialogMemberId = null
  resetKickDialogState()
}

function resetBanDialogState(): void {
  banReason = ''
  banDeleteWindow = 'none'
  banSubmitting = false
}

function openBanDialog(member: GuildMember): void {
  if (member.userId === currentUserId) {
    errorMessage = 'Cannot ban yourself.'
    return
  }
  banDialogMemberId = member.userId
  resetBanDialogState()
  errorMessage = null
  statusMessage = null
}

function closeBanDialog(): void {
  banDialogMemberId = null
  resetBanDialogState()
}

function openMessageHistory(member: GuildMember): void {
  if (!canViewUserMessageHistory) return
  closeMemberPopover()
  messageHistoryMemberId = member.userId
  errorMessage = null
  statusMessage = null
}

function closeMessageHistory(): void {
  messageHistoryMemberId = null
}

function openReportDialog(member: GuildMember): void {
  if (!currentUserId || member.userId === currentUserId) return
  closeMemberPopover()
  reportDialogMemberId = member.userId
  reportError = null
  errorMessage = null
  statusMessage = null
}

function closeReportDialog(): void {
  if (reportSubmitting) return
  reportDialogMemberId = null
  reportError = null
}

function durationSecondsForPreset(preset: MuteDurationPreset): number | null {
  if (preset === '1h') return 60 * 60
  if (preset === '24h') return 24 * 60 * 60
  if (preset === '7d') return 7 * 24 * 60 * 60
  return null
}

function parseCustomDurationSeconds(minutesInput: string): number {
  const parsed = Number.parseInt(minutesInput.trim(), 10)
  if (!Number.isFinite(parsed) || parsed <= 0) {
    throw new ApiError(
      'VALIDATION_ERROR',
      'Custom duration must be a positive number of minutes.',
    )
  }
  return parsed * 60
}

function muteSuccessMessage(member: GuildMember, isPermanent: boolean): string {
  if (isPermanent) {
    return `${member.displayName} was muted permanently.`
  }
  return `${member.displayName} was muted.`
}

async function submitMute(): Promise<void> {
  if (muteSubmitting || !muteDialogMember) return
  const trimmedReason = muteReason.trim()
  if (!trimmedReason) {
    errorMessage = 'Reason is required.'
    return
  }
  if (trimmedReason.length > MAX_MUTE_REASON_CHARS) {
    errorMessage = `Reason must be ${MAX_MUTE_REASON_CHARS} characters or less.`
    return
  }

  let isPermanent = muteDurationPreset === 'permanent'
  let durationSeconds: number | null
  try {
    durationSeconds =
      muteDurationPreset === 'custom'
        ? parseCustomDurationSeconds(muteCustomMinutes)
        : durationSecondsForPreset(muteDurationPreset)
    if (!isPermanent && durationSeconds === null) {
      durationSeconds = 24 * 60 * 60
    }
  } catch (err) {
    errorMessage = messageFromError(err, 'Invalid mute duration.')
    return
  }

  muteSubmitting = true
  errorMessage = null
  try {
    const created = await createMute(activeGuild, {
      targetUserId: muteDialogMember.userId,
      reason: trimmedReason,
      isPermanent,
      durationSeconds,
    })
    const successMessage = muteSuccessMessage(
      muteDialogMember,
      created.isPermanent,
    )
    statusMessage = successMessage
    toastState.show({ variant: 'success', message: successMessage })
    closeMuteDialog()
  } catch (err) {
    errorMessage = messageFromError(err, 'Failed to mute member.')
  } finally {
    muteSubmitting = false
  }
}

async function submitKick(): Promise<void> {
  if (kickSubmitting || !kickDialogMember) return
  const trimmedReason = kickReason.trim()
  if (!trimmedReason) {
    errorMessage = 'Reason is required.'
    return
  }
  if (trimmedReason.length > MAX_MUTE_REASON_CHARS) {
    errorMessage = `Reason must be ${MAX_MUTE_REASON_CHARS} characters or less.`
    return
  }

  kickSubmitting = true
  errorMessage = null
  try {
    await createKick(activeGuild, {
      targetUserId: kickDialogMember.userId,
      reason: trimmedReason,
    })
    const successMessage = 'User kicked from guild'
    statusMessage = successMessage
    toastState.show({ variant: 'success', message: successMessage })
    closeKickDialog()
    await Promise.all([
      guildState.loadMembers(activeGuild, true),
      guildState.loadGuilds(true),
    ])
  } catch (err) {
    errorMessage = messageFromError(err, 'Failed to kick member.')
  } finally {
    kickSubmitting = false
  }
}

async function submitBan(): Promise<void> {
  if (banSubmitting || !banDialogMember) return
  const trimmedReason = banReason.trim()
  if (!trimmedReason) {
    errorMessage = 'Reason is required.'
    return
  }
  if (trimmedReason.length > MAX_MUTE_REASON_CHARS) {
    errorMessage = `Reason must be ${MAX_MUTE_REASON_CHARS} characters or less.`
    return
  }

  banSubmitting = true
  errorMessage = null
  try {
    await createBan(activeGuild, {
      targetUserId: banDialogMember.userId,
      reason: trimmedReason,
      deleteMessageWindow: banDeleteWindow,
    })
    const successMessage = 'User banned from guild'
    statusMessage = successMessage
    toastState.show({ variant: 'success', message: successMessage })
    closeBanDialog()
    await Promise.all([
      guildState.loadMembers(activeGuild, true),
      guildState.loadGuilds(true),
    ])
  } catch (err) {
    errorMessage = messageFromError(err, 'Failed to ban member.')
  } finally {
    banSubmitting = false
  }
}

async function toggleBlockForMember(member: GuildMember): Promise<void> {
  if (pendingBlockUserId || !currentUserId || member.userId === currentUserId) {
    return
  }

  const currentlyBlocked = blockState.isBlocked(member.userId)
  if (!currentlyBlocked && typeof window !== 'undefined') {
    const confirmed = window.confirm(
      `Block ${member.displayName}? Their messages, reactions, typing, and member presence will be erased from your view.`,
    )
    if (!confirmed) return
  }

  pendingBlockUserId = member.userId
  errorMessage = null
  statusMessage = null
  try {
    if (currentlyBlocked) {
      const result = await blockState.unblockUser(member.userId)
      statusMessage = result.synced
        ? `Unblocked ${member.displayName}.`
        : `Unblocked ${member.displayName}. Local change saved, but sync failed: ${result.syncError}`
      return
    }

    const result = await blockState.blockUser(member.userId, {
      displayName: member.displayName,
      username: member.username,
      avatarColor: member.avatarColor ?? null,
    })
    statusMessage = result.synced
      ? `Blocked ${member.displayName}.`
      : `Blocked ${member.displayName}. Local change saved, but sync failed: ${result.syncError}`
  } catch (err) {
    errorMessage = messageFromError(err, 'Failed to update blocked-user state.')
  } finally {
    pendingBlockUserId = null
  }
}

async function submitUserReport(input: {
  reason: string
  category: ReportCategory | null
}): Promise<void> {
  if (reportSubmitting || !reportDialogMember) return
  reportSubmitting = true
  reportError = null
  try {
    await createUserReport(activeGuild, {
      targetUserId: reportDialogMember.userId,
      reason: input.reason,
      category: input.category,
    })
    statusMessage = REPORT_SUBMITTED_TOAST
    toastState.show({ variant: 'success', message: REPORT_SUBMITTED_TOAST })
    closeReportDialog()
  } catch (err) {
    reportError = messageFromError(err, 'Failed to submit report.')
  } finally {
    reportSubmitting = false
  }
}

$effect(() => {
  if (!activeGuild) return
  loading = true
  errorMessage = null
  statusMessage = null
  selectedMemberId = null
  assignPanelMemberId = null
  muteDialogMemberId = null
  resetMuteDialogState()
  kickDialogMemberId = null
  resetKickDialogState()
  banDialogMemberId = null
  resetBanDialogState()
  reportDialogMemberId = null
  reportSubmitting = false
  reportError = null
  messageHistoryMemberId = null
  roleOverridesByMember = {}
  scrollTop = 0
  activePanel = 'members'
  const guildSlug = activeGuild

  // untrack: loadMembers reads guildState.memberRoleDataByGuild (the && left
  // operand of its cache check) and writes it, so tracking it would re-fire
  // this effect on every load completion and continuously reset
  // selectedMemberId/activePanel (member menu vanishing, tabs snapping back).
  untrack(() =>
    guildState
      .loadMembers(guildSlug, true)
      .catch((err: unknown) => {
        if (activeGuild !== guildSlug) return
        errorMessage = messageFromError(err, 'Failed to load members.')
      })
      .finally(() => {
        if (activeGuild !== guildSlug) return
        loading = false
      }),
  )
})

$effect(() => {
  presenceState.seedFromMembers(members)
})

$effect(() => {
  const token = identityState.session?.token ?? null
  presenceState.ensureConnected(token)
})

$effect(() => {
  viewportHeight = listViewport?.clientHeight || 240
})

$effect(() => {
  if (canViewModerationLog || activePanel === 'members') return
  activePanel = 'members'
})

$effect(() => {
  if (!reportDialogMemberId || reportDialogMember) return
  reportDialogMemberId = null
  reportSubmitting = false
  reportError = null
})
</script>

{#snippet panelTab(panel: MemberSidebarPanel, icon: IconName, label: string)}
  <button
    type="button"
    class={`inline-flex h-8 flex-1 items-center justify-center rounded-md ${
      activePanel === panel
        ? 'bg-white/12 text-heading'
        : 'text-muted-foreground hover:bg-white/5 hover:text-foreground'
    }`}
    aria-label={label}
    aria-pressed={activePanel === panel}
    title={label}
    onclick={() => setActivePanel(panel)}
    data-testid={`member-list-tab-${panel}`}
  >
    <Icon name={icon} class="size-4.5" />
  </button>
{/snippet}

<section
  class="flex h-full min-h-0 flex-col"
  data-testid="member-list"
  aria-label="Member list"
>
  <h2 class="sr-only">Members ({membersWithPresence.length})</h2>

  {#if canViewModerationLog}
    <div
      class="mx-2 mt-2 flex gap-0.5 rounded-lg bg-well p-0.5"
      data-testid="member-list-panel-tabs"
    >
      {@render panelTab('members', 'members', 'Members')}
      {@render panelTab('mod-log', 'history', 'Moderation log')}
      {@render panelTab('report-queue', 'flag', 'Report queue')}
    </div>
  {/if}

  {#if statusMessage}
    <p class="notice notice-success mx-2 mt-2">{statusMessage}</p>
  {/if}

  {#if errorMessage}
    <p class="notice notice-error mx-2 mt-2" role="alert">{errorMessage}</p>
  {/if}

  {#if activePanel === 'mod-log'}
    <ModLogPanel activeGuild={activeGuild} />
  {:else if activePanel === 'report-queue'}
    <ReportQueuePanel activeGuild={activeGuild} />
  {:else if loading && membersWithPresence.length === 0}
    <p class="p-4 text-sm text-muted-foreground">Loading members…</p>
  {:else if membersWithPresence.length === 0}
    <p class="p-4 text-sm text-muted-foreground">No members found.</p>
  {:else}
    <div
      class="relative min-h-0 flex-1 overflow-y-auto px-2 pt-2"
      bind:this={listViewport}
      onscroll={handleListScroll}
      data-testid="member-list-scroll"
    >
      <div class="relative" style:height={`${virtualRows.totalHeight}px`}>
        {#each visibleRows as row (row.id)}
          {#if row.kind === 'group'}
            <h3
              class="absolute inset-x-0 flex items-end px-2 pb-1 text-sm font-medium text-muted-foreground"
              style:top={`${row.top}px`}
              style:height={`${row.height}px`}
              aria-label={`${row.group.name}: ${row.group.members.length} members, ${row.group.onlineCount} online, ${row.group.idleCount} idle, ${row.group.offlineCount} offline`}
              data-testid={`role-group-${row.group.id}`}
            >
              <span class="truncate">
                {row.group.name} — {row.group.members.length}
              </span>
            </h3>
          {:else if row.member}
            {const member = $derived(row.member)}
            <div
              class="absolute inset-x-0 pb-0.5"
              style:top={`${row.top}px`}
              style:height={`${row.height}px`}
            >
              <button
                type="button"
                class={`flex h-full w-full items-center gap-3 rounded-lg px-2 text-left hover:bg-white/6 ${
                  selectedMemberId === member.userId ? 'bg-white/8' : ''
                } ${member.presenceStatus === 'offline' ? 'opacity-40 hover:opacity-100' : ''}`}
                onclick={(event) =>
                  selectedMemberId === member.userId
                    ? closeMemberPopover()
                    : openMemberPopover(event, member)}
                oncontextmenu={(event) => handleMemberContextMenu(event, member)}
                onkeydown={(event) => handleMemberKeydown(event, member)}
                aria-label={`Open member profile for ${member.displayName}, ${statusLabel(member.presenceStatus)}`}
                aria-haspopup="menu"
                aria-expanded={selectedMemberId === member.userId}
                title={`@${member.username} · ${statusLabel(member.presenceStatus)}`}
                data-testid={`member-row-${member.userId}`}
              >
                <span class="relative">
                  <Avatar
                    name={member.displayName}
                    color={member.avatarColor ?? member.highestRoleColor}
                    src={member.avatarUrl}
                  />
                  <span
                    class={`absolute -right-0.5 -bottom-0.5 size-3.5 rounded-full border-[3px] border-background ${statusDotClass(member.presenceStatus)}`}
                    data-testid={`member-status-dot-${member.userId}`}
                  ></span>
                </span>
                <span
                  class="min-w-0 flex-1 truncate text-base font-medium"
                  style:color={member.highestRoleColor}
                  data-testid={`member-display-name-${member.userId}`}
                >
                  {member.displayName}
                </span>
                {#if member.isOwner}
                  <Icon name="crown" class="size-4 text-warning" />
                  <span class="sr-only">Guild owner</span>
                {/if}
              </button>
            </div>
          {/if}
        {/each}
      </div>
    </div>
  {/if}
</section>

{#if activePanel === 'members' && selectedMember}
  {const member = $derived(selectedMember)}
  {const isSelf = $derived(member.userId === currentUserId)}
  <Popover
    x={popoverAnchor.x}
    y={popoverAnchor.y}
    align="end"
    label={`Profile actions for ${member.displayName}`}
    class="w-[300px] max-w-[calc(100vw-1rem)]"
    onclose={closeMemberPopover}
  >
    <div
      class="h-16"
      style:background-color={member.avatarColor ?? member.highestRoleColor}
    ></div>
    <div class="px-4 pb-4">
      <span class="relative -mt-10 mb-2 inline-block">
        <Avatar
          name={member.displayName}
          color={member.avatarColor ?? member.highestRoleColor}
          src={member.avatarUrl}
          size="lg"
          class="border-[6px] border-popover bg-clip-padding"
        />
        <span
          class={`absolute right-1 bottom-1 size-5 rounded-full border-4 border-popover ${statusDotClass(member.presenceStatus)}`}
        ></span>
      </span>
      <p class="truncate text-xl font-bold text-heading">{member.displayName}</p>
      <p class="truncate text-sm">
        @{member.username} · {statusLabel(member.presenceStatus)}
      </p>

      <div class="mt-3 flex flex-wrap gap-1" aria-label="Roles" role="group">
        {#each roleIdsForMember(member) as roleId (roleId)}
          <span
            class="inline-flex h-6 items-center gap-1.5 rounded-md bg-white/8 px-2 text-xs font-medium"
          >
            <span
              class="size-3 rounded-full"
              style:background-color={roleColor(roleId)}
            ></span>
            {roleName(roleId)}
          </span>
        {/each}
        {#if roleIdsForMember(member).length === 0}
          <span
            class="inline-flex h-6 items-center rounded-md bg-white/8 px-2 text-xs font-medium"
          >
            @everyone
          </span>
        {/if}
      </div>

      {#if !isSelf}
        <button
          type="button"
          class="btn btn-primary mt-4 w-full"
          onclick={() => triggerSendDm(member)}
        >
          <Icon name="chat" class="size-4.5" /> Send DM
        </button>
      {/if}

      {#if canAssignRoles(member)}
        <button
          type="button"
          class="menu-item mt-2"
          onclick={() => toggleAssignPanel(member)}
          aria-expanded={assignPanelMemberId === member.userId}
        >
          Assign role
          <Icon
            name={assignPanelMemberId === member.userId
              ? 'chevronDown'
              : 'chevronRight'}
            class="size-4"
          />
        </button>

        {#if assignPanelMemberId === member.userId}
          <fieldset
            class="mb-1 rounded-lg bg-well p-1"
            data-testid={`assign-role-panel-${member.userId}`}
          >
            <legend class="sr-only">Toggle member roles</legend>
            {#each assignableRoles as role (role.id)}
              <label class="menu-item cursor-pointer justify-start">
                <input
                  type="checkbox"
                  class="size-4 accent-primary"
                  checked={roleIdsForMember(member).includes(role.id)}
                  disabled={pendingMemberId === member.userId}
                  onchange={(event) => void handleRoleToggle(member, role, event)}
                  aria-label={`Toggle ${role.name} for ${member.displayName}`}
                />
                <span>{role.name}</span>
              </label>
            {/each}
          </fieldset>
        {/if}
      {/if}

      {#if !isSelf}
        <hr class="my-2" />
        {#if canViewUserMessageHistory}
          <button
            type="button"
            class="menu-item"
            onclick={() => openMessageHistory(member)}
            data-testid="view-message-history-button"
          >
            View message history <Icon name="history" class="size-4.5" />
          </button>
        {/if}
        <button
          type="button"
          class="menu-item"
          onclick={() => void toggleBlockForMember(member)}
          disabled={pendingBlockUserId === member.userId}
        >
          {#if pendingBlockUserId === member.userId}
            {selectedMemberBlocked ? 'Unblocking...' : 'Blocking...'}
          {:else}
            {selectedMemberBlocked ? 'Unblock user' : 'Block user'}
          {/if}
          <Icon name="block" class="size-4.5" />
        </button>
        <button
          type="button"
          class="menu-item"
          onclick={() => openReportDialog(member)}
          disabled={reportSubmitting}
          data-testid="report-user-button"
        >
          Report user <Icon name="flag" class="size-4.5" />
        </button>
        {#if moderationActions.length > 0}
          <hr class="my-2" />
          {#each moderationActions as action (action.permission)}
            <button
              type="button"
              class="menu-item menu-item-danger"
              onclick={() => openModerationDialog(action.permission, member)}
            >
              {action.label}
            </button>
          {/each}
        {/if}
      {/if}
    </div>
  </Popover>
{/if}

<ReportDialog
  open={reportDialogMember !== null}
  title={
    reportDialogMember
      ? `Report user ${reportDialogMember.displayName}`
      : 'Report user'
  }
  description="Describe why this member should be reviewed by moderators."
  submitLabel="Submit report"
  submitting={reportSubmitting}
  errorMessage={reportError}
  onCancel={closeReportDialog}
  onSubmit={(payload) => void submitUserReport(payload)}
/>

{#if muteDialogMember}
  <Modal
    title={`Mute ${muteDialogMember.displayName}`}
    testid="mute-dialog"
    onclose={closeMuteDialog}
  >
    <div class="space-y-4">
      <label class="block space-y-1.5">
        <span class="text-sm font-medium">Duration</span>
        <select
          class="field"
          bind:value={muteDurationPreset}
          data-testid="mute-duration-select"
        >
          {#each MUTE_DURATION_PRESET_OPTIONS as option (option.value)}
            <option value={option.value}>{option.label}</option>
          {/each}
        </select>
      </label>

      {#if muteDurationPreset === 'custom'}
        <label class="block space-y-1.5">
          <span class="text-sm font-medium">Custom duration (minutes)</span>
          <input
            type="number"
            min="1"
            step="1"
            class="field"
            bind:value={muteCustomMinutes}
            data-testid="mute-custom-minutes-input"
          />
        </label>
      {/if}

      <label class="block space-y-1.5">
        <span class="text-sm font-medium">Reason</span>
        <textarea
          class="field min-h-24"
          maxlength={MAX_MUTE_REASON_CHARS}
          bind:value={muteReason}
          data-testid="mute-reason-input"
        ></textarea>
      </label>
    </div>
    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeMuteDialog}
        disabled={muteSubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void submitMute()}
        disabled={muteSubmitting}
        data-testid="mute-submit-button"
      >
        {muteSubmitting ? 'Muting...' : 'Mute member'}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if kickDialogMember}
  <Modal
    title={`Kick ${kickDialogMember.displayName}`}
    description={`This will remove ${kickDialogMember.displayName} from the guild.`}
    testid="kick-dialog"
    onclose={closeKickDialog}
  >
    <label class="block space-y-1.5">
      <span class="text-sm font-medium">Reason</span>
      <textarea
        class="field min-h-24"
        maxlength={MAX_MUTE_REASON_CHARS}
        bind:value={kickReason}
        data-testid="kick-reason-input"
      ></textarea>
    </label>
    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeKickDialog}
        disabled={kickSubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void submitKick()}
        disabled={kickSubmitting}
        data-testid="kick-submit-button"
      >
        {kickSubmitting ? 'Kicking...' : 'Kick member'}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if banDialogMember}
  <Modal
    title={`Ban ${banDialogMember.displayName}`}
    description={`This permanently removes ${banDialogMember.displayName} and blocks rejoin while the ban is active.`}
    testid="ban-dialog"
    onclose={closeBanDialog}
  >
    <div class="space-y-4">
      <label class="block space-y-1.5">
        <span class="text-sm font-medium">Delete recent messages</span>
        <select
          class="field"
          bind:value={banDeleteWindow}
          data-testid="ban-delete-window-select"
        >
          <option value="none">None</option>
          <option value="1h">1 hour</option>
          <option value="24h">24 hours</option>
          <option value="7d">7 days</option>
        </select>
      </label>
      <label class="block space-y-1.5">
        <span class="text-sm font-medium">Reason</span>
        <textarea
          class="field min-h-24"
          maxlength={MAX_MUTE_REASON_CHARS}
          bind:value={banReason}
          data-testid="ban-reason-input"
        ></textarea>
      </label>
    </div>
    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeBanDialog}
        disabled={banSubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void submitBan()}
        disabled={banSubmitting}
        data-testid="ban-submit-button"
      >
        {banSubmitting ? 'Banning...' : 'Ban member'}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if messageHistoryMember}
  <UserMessageHistoryPanel
    activeGuild={activeGuild}
    targetUserId={messageHistoryMember.userId}
    targetDisplayName={messageHistoryMember.displayName}
    onClose={closeMessageHistory}
  />
{/if}
