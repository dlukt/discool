<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { onMount, tick, untrack } from 'svelte'
import type { Attachment } from 'svelte/attachments'
import AdminPanel from '$lib/components/AdminPanel.svelte'
import Icon from '$lib/components/Icon.svelte'
import type { IconName } from '$lib/components/icons'
import Modal from '$lib/components/Modal.svelte'
import { channelState } from '$lib/features/channel/channelStore.svelte'
import { dmState } from '$lib/features/dm/dmStore.svelte'
import { guildState } from '$lib/features/guild/guildStore.svelte'
import {
  GUILD_PERMISSION_CATALOG,
  hasGuildPermission,
} from '$lib/features/guild/permissions'
import { blockState } from '$lib/features/identity/blockStore.svelte'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import ProfileSettingsView from '$lib/features/identity/ProfileSettingsView.svelte'
import {
  createMessageDelete,
  createMessageReport,
  createVoiceKick,
  type MuteStatus,
  type ReportCategory,
} from '$lib/features/moderation/moderationApi'
import { muteStatusState } from '$lib/features/moderation/muteStatusStore.svelte'
import ReportDialog from '$lib/features/moderation/ReportDialog.svelte'
import type { VoiceParticipant } from '$lib/features/voice/types'
import VoiceBar from '$lib/features/voice/VoiceBar.svelte'
import VoicePanel from '$lib/features/voice/VoicePanel.svelte'
import {
  VOICE_CONNECTION_LOST_MESSAGE,
  voiceState,
} from '$lib/features/voice/voiceStore.svelte'
import { toastState } from '$lib/feedback/toastStore.svelte'
import {
  connectionStatusText,
  PERMISSION_DENIED_MESSAGE,
  parseWsErrorEnvelope,
  toUserFacingError,
} from '$lib/feedback/userFacingError'
import { wsClient } from '$lib/ws/client'
import type { WsLifecycleState } from '$lib/ws/protocol'
import { drafts } from './drafts'
import MessageBubble from './MessageBubble.svelte'
import { renderMessageMarkdown } from './messageMarkdown'
import { type ChatAuthorInput, messageState } from './messageStore.svelte'
import { formatDayDivider, isSameDay } from './messageTime'
import type { ChatMessage } from './types'

type Props = {
  mode: 'home' | 'channel' | 'dm' | 'settings' | 'admin'
  activeGuild: string
  activeChannel: string
  activeDm?: string | null
  displayName: string
  isAdmin: boolean
  showRecoveryNudge: boolean
  showVoiceControls?: boolean
  /** False while the shell shows another panel instead (mobile). */
  visible?: boolean
  onOpenSettings?: () => void | Promise<void>
  onDismissRecoveryNudge?: () => void | Promise<void>
}

type VirtualTimelineRow = {
  id: string
  top: number
  height: number
  compact: boolean
  /** Set on the first message of a calendar day. */
  dayLabel: string | null
  message: ChatMessage
}

type ComposerEditState = {
  messageId: string
}

// Rows are measured once rendered; these only size the ones that haven't been.
const MESSAGE_ROW_HEIGHT = 66
const COMPACT_MESSAGE_ROW_HEIGHT = 26
const SYSTEM_ROW_HEIGHT = 28
const DAY_DIVIDER_HEIGHT = 38
const IMAGE_ATTACHMENT_HEIGHT = 220
const FILE_ATTACHMENT_ROW_HEIGHT = 66
const EMBED_CARD_HEIGHT = 110
const REACTION_ROW_HEIGHT = 34
const ATTACHMENT_ROW_GAP = 4
const MARKDOWN_LINE_HEIGHT = 22
const ESTIMATED_CHARS_PER_LINE = 110
const GROUPING_WINDOW_MS = 7 * 60_000
const AT_BOTTOM_THRESHOLD_PX = 24
const VIRTUAL_OVERSCAN_PX = 320
const HISTORY_LOAD_TRIGGER_PX = 120
const JUMP_TO_PRESENT_THRESHOLD_PX = 320
const HISTORY_SKELETON_COUNT = 4
const TYPING_START_THROTTLE_MS = 1_500
const OPERATION_STATUS_AUTO_CLEAR_MS = 1_500
const MAX_TIMEOUT_MS = 2_147_483_647
const MAX_MODERATION_REASON_CHARS = 500
const REPORT_SUBMITTED_TOAST = 'Report submitted. A moderator will review it.'

let {
  mode,
  activeGuild,
  activeChannel,
  activeDm,
  displayName,
  isAdmin,
  showRecoveryNudge,
  showVoiceControls = true,
  visible = true,
  onOpenSettings,
  onDismissRecoveryNudge,
}: Props = $props()

let isChannelMode = $derived(mode === 'channel')
let isDmMode = $derived(mode === 'dm')
let isConversationMode = $derived(isChannelMode || isDmMode)
let canShowAdminPanel = $derived(mode === 'admin' && isAdmin)
let shouldShowRecoveryNudge = $derived(
  showRecoveryNudge && (mode === 'home' || mode === 'channel' || mode === 'dm'),
)
let wsLifecycleState = $state<WsLifecycleState>(wsClient.getLifecycleState())
let connectionStatusMessage = $derived(connectionStatusText(wsLifecycleState))
let voiceStatusMessage = $derived(
  isChannelMode
    ? voiceState.statusMessageForChannel(activeGuild, activeChannel)
    : null,
)
let voiceConnectionState = $derived(
  isChannelMode
    ? voiceState.statusForChannel(activeGuild, activeChannel)
    : 'idle',
)
let participantsOpen = $state(false)
let voiceControlsEnabled = $derived(showVoiceControls)
let showVoiceBar = $derived(
  voiceControlsEnabled &&
    isChannelMode &&
    (voiceConnectionState === 'connected' ||
      voiceConnectionState === 'retrying' ||
      (voiceConnectionState === 'failed' &&
        voiceStatusMessage === VOICE_CONNECTION_LOST_MESSAGE)),
)
let activeVoiceParticipants = $derived(
  isChannelMode ? voiceState.activeChannelParticipants() : [],
)
let showVoicePanel = $derived(showVoiceBar && participantsOpen)
let composerInput = $state<HTMLTextAreaElement | null>(null)
let composerValue = $state('')
let composerSelection = $state({ start: 0, end: 0 })
let composerEdit = $state<ComposerEditState | null>(null)
let timelineViewport = $state<HTMLDivElement | null>(null)
let timelineRows = $state<HTMLDivElement | null>(null)
let timelineRowsTop = $state(0)
let measuredRowHeights = $state<Record<string, number>>({})
// Whether the timeline follows new content. Not derived from the scroll offset:
// content that grows (an image loading) also moves us away from the bottom.
let pinnedToBottom = true
let lastScrollTop = 0
let scrollTop = $state(0)
let viewportHeight = $state(320)
let distanceFromBottomPx = $state(0)
let loadHistoryInFlight = $state(false)
let lastTailMessageId = $state<string | null>(null)
let skipNextTailChange = $state(false)
let pendingDeleteMessage = $state<ChatMessage | null>(null)
let pendingDeleteRequiresReason = $state(false)
let deleteReason = $state('')
let deleteError = $state<string | null>(null)
let deleteSubmitting = $state(false)
let pendingMessageReport = $state<ChatMessage | null>(null)
let reportError = $state<string | null>(null)
let reportSubmitting = $state(false)
let attachmentInput = $state<HTMLInputElement | null>(null)
let selectedAttachment = $state<File | null>(null)
let attachmentUploadProgress = $state<number | null>(null)
let attachmentUploadInFlight = $state(false)
let attachmentError = $state<string | null>(null)
let dragDepth = $state(0)
let dragActive = $state(false)
let attachmentContextKey = $state<string | null>(null)
let lastTypingStartSentAt = $state(0)
let typingStartChannelKey = $state<string | null>(null)
let restoringTimelineKey = $state<string | null>(null)
let operationStatusText = $state<string | null>(null)
let operationStatusTone = $state<'default' | 'error'>('default')
let operationStatusResetTimer: ReturnType<typeof setTimeout> | null = null
let muteStatusRefreshTimer: ReturnType<typeof setTimeout> | null = null
let highlightResetTimer: ReturnType<typeof setTimeout> | null = null
let highlightedMessageId = $state<string | null>(null)
let voiceKickDialogParticipant = $state<VoiceParticipant | null>(null)
let voiceKickReason = $state('')
let voiceKickSubmitting = $state(false)
let voiceKickError = $state<string | null>(null)

let channelKey = $derived(
  mode === 'channel'
    ? `${activeGuild}:${activeChannel}`
    : mode === 'dm' && activeDm
      ? `dm:${activeDm}`
      : null,
)
let activeDmSlug = $derived(mode === 'dm' ? activeDm?.trim() || null : null)

// This component stays mounted while the conversation changes, so unsent text
// has to be put away with the conversation it was written for. Otherwise Enter
// would send it to whoever is on screen next.
let composerKey: string | null = null
// The upload the composer is waiting for. Leaving the conversation lets go of
// it, so when it finishes it no longer touches what was typed since.
let activeUpload: symbol | null = null

/** Hands text that could not be sent back to its conversation. */
function restoreDraft(key: string | null, text: string): void {
  if (!key || !text) return
  if (composerKey !== key) {
    if (!drafts.has(key)) drafts.set(key, text)
  } else if (!composerValue && !composerEdit) {
    composerValue = text
  }
}

/**
 * Mirrors the composer into the draft store. Done while typing, not on the way
 * out: when the layout changes, the replacement reads the store before this
 * instance is torn down.
 */
function syncDraft(): void {
  // Text of a message being edited is not a draft; leave the real one alone.
  if (!composerKey || composerEdit) return
  // Neither is text that is already on its way with an upload.
  if (composerValue && !activeUpload) drafts.set(composerKey, composerValue)
  else drafts.delete(composerKey)
}

$effect(() => {
  void composerValue
  untrack(syncDraft)
})

$effect.pre(() => {
  const nextKey = channelKey
  untrack(() => {
    if (nextKey === composerKey) return
    syncDraft()
    activeUpload = null
    composerKey = nextKey
    composerEdit = null
    composerValue = nextKey ? (drafts.get(nextKey) ?? '') : ''
    composerSelection = { start: 0, end: 0 }
    clearOperationStatusTimer()
    operationStatusText = null
    operationStatusTone = 'default'
  })
})

$effect(() => {
  if (showVoiceBar) return
  participantsOpen = false
})

$effect(() => {
  void voiceState.initializeParticipantVolumes(currentSessionUserId)
})

let timelineMessages = $derived.by(() => {
  const _messageVersion = messageState.version
  const _blockVersion = blockState.version
  void _messageVersion
  void _blockVersion
  if (isChannelMode) return messageState.timeline(activeGuild, activeChannel)
  if (isDmMode && activeDmSlug) return messageState.timelineForDm(activeDmSlug)
  return []
})

let channelHistory = $derived.by(() => {
  const _messageVersion = messageState.version
  const _blockVersion = blockState.version
  void _messageVersion
  void _blockVersion
  if (!isConversationMode) {
    return {
      initialized: false,
      loadingHistory: false,
      hasMoreHistory: false,
      cursor: null,
      scrollTop: 0,
      pendingNewCount: 0,
    }
  }
  if (isChannelMode) {
    return messageState.historyStateForChannel(activeGuild, activeChannel)
  }
  if (isDmMode && activeDmSlug) {
    return messageState.historyStateForDm(activeDmSlug)
  }
  return {
    initialized: false,
    loadingHistory: false,
    hasMoreHistory: false,
    cursor: null,
    scrollTop: 0,
    pendingNewCount: 0,
  }
})

function estimateMessageRowHeight(
  message: ChatMessage,
  compact: boolean,
): number {
  if (message.isSystem) return SYSTEM_ROW_HEIGHT

  const base = compact ? COMPACT_MESSAGE_ROW_HEIGHT : MESSAGE_ROW_HEIGHT
  let extra = 0

  const contentLineEstimate = message.content
    .split('\n')
    .reduce(
      (lines, segment) =>
        lines +
        Math.max(1, Math.ceil(segment.length / ESTIMATED_CHARS_PER_LINE)),
      0,
    )
  if (contentLineEstimate > 1) {
    extra += (contentLineEstimate - 1) * MARKDOWN_LINE_HEIGHT
  }
  if (message.content.includes('```')) {
    extra += 96
  }
  if (message.content.includes('\n>') || message.content.startsWith('&gt;')) {
    extra += 20
  }
  if (message.embeds.length > 0) {
    extra += message.embeds.length * EMBED_CARD_HEIGHT
    extra += Math.max(0, message.embeds.length - 1) * ATTACHMENT_ROW_GAP
    extra += 12
  }

  const imageCount = message.attachments.filter(
    (attachment) => attachment.isImage,
  ).length
  const fileCount = message.attachments.length - imageCount

  if (imageCount > 0) {
    extra += imageCount * IMAGE_ATTACHMENT_HEIGHT
    extra += Math.max(0, imageCount - 1) * ATTACHMENT_ROW_GAP
    extra += 12
  }
  if (fileCount > 0) {
    extra += fileCount * FILE_ATTACHMENT_ROW_HEIGHT
    extra += Math.max(0, fileCount - 1) * ATTACHMENT_ROW_GAP
    extra += 12
  }

  if (message.reactions.length > 0) extra += REACTION_ROW_HEIGHT

  return base + extra
}

/** Consecutive messages by one author share a single avatar and name. */
function continuesPrevious(
  message: ChatMessage,
  previous: ChatMessage | null,
): boolean {
  if (!previous || previous.isSystem || message.isSystem) return false
  if (previous.authorUserId !== message.authorUserId) return false
  if (!isSameDay(previous.createdAt, message.createdAt)) return false
  const gap = Date.parse(message.createdAt) - Date.parse(previous.createdAt)
  return gap < GROUPING_WINDOW_MS
}

let virtualRows = $derived.by(() => {
  let top = 0
  const rows: VirtualTimelineRow[] = []

  for (const [index, message] of timelineMessages.entries()) {
    const previous = index > 0 ? timelineMessages[index - 1] : null
    const compact = continuesPrevious(message, previous)
    const dayLabel =
      previous && isSameDay(previous.createdAt, message.createdAt)
        ? null
        : formatDayDivider(message.createdAt)
    const height =
      measuredRowHeights[message.id] ??
      estimateMessageRowHeight(message, compact) +
        (dayLabel ? DAY_DIVIDER_HEIGHT : 0)

    rows.push({
      id: message.id,
      top,
      height,
      compact,
      dayLabel,
      message,
    })
    top += height
  }

  return {
    rows,
    totalHeight: top,
  }
})

let visibleRows = $derived.by(() => {
  const offset = scrollTop - timelineRowsTop
  const start = Math.max(0, offset - VIRTUAL_OVERSCAN_PX)
  const end = offset + viewportHeight + VIRTUAL_OVERSCAN_PX
  return virtualRows.rows.filter(
    (row) => row.top + row.height >= start && row.top <= end,
  )
})

let currentSessionUser = $derived(identityState.session?.user ?? null)
let currentSessionUserId = $derived(currentSessionUser?.id ?? null)
let activeGuildRecord = $derived(
  isChannelMode ? guildState.bySlug(activeGuild) : null,
)
const attachFilesPermission = GUILD_PERMISSION_CATALOG.find(
  (permission) => permission.key === 'ATTACH_FILES',
)
const muteMembersPermission = GUILD_PERMISSION_CATALOG.find(
  (permission) => permission.key === 'MUTE_MEMBERS',
)
const manageMessagesPermission = GUILD_PERMISSION_CATALOG.find(
  (permission) => permission.key === 'MANAGE_MESSAGES',
)
let memberRoleData = $derived(
  isChannelMode
    ? guildState.memberRoleDataForGuild(activeGuild)
    : {
        members: [],
        roles: [],
        assignableRoleIds: [],
        canManageRoles: false,
      },
)
let currentMember = $derived(
  currentSessionUser
    ? (memberRoleData.members.find(
        (member) => member.userId === currentSessionUser.id,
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
let activeMuteStatus = $derived(
  isChannelMode ? muteStatusState.statusForGuild(activeGuild) : null,
)
let isMuted = $derived(Boolean(activeMuteStatus?.active))
let muteStatusMessage = $derived(
  isChannelMode ? buildMuteStatusMessage(activeMuteStatus) : null,
)
let canAttachFiles = $derived(
  isChannelMode &&
    !isMuted &&
    (Boolean(activeGuildRecord?.isOwner) ||
      (attachFilesPermission !== undefined &&
        hasGuildPermission(
          currentMemberPermissionsBitflag,
          attachFilesPermission,
        ))),
)
let canModerateVoiceParticipants = $derived(
  isChannelMode &&
    (Boolean(activeGuildRecord?.isOwner) ||
      (muteMembersPermission !== undefined &&
        hasGuildPermission(
          currentMemberPermissionsBitflag,
          muteMembersPermission,
        ))),
)
let canModerateMessages = $derived(
  isChannelMode &&
    (Boolean(activeGuildRecord?.isOwner) ||
      (manageMessagesPermission !== undefined &&
        hasGuildPermission(
          currentMemberPermissionsBitflag,
          manageMessagesPermission,
        ))),
)
let currentRoleColor = $derived(
  isChannelMode
    ? (currentMember?.highestRoleColor ??
        currentSessionUser?.avatarColor ??
        '#99aab5')
    : (currentSessionUser?.avatarColor ?? '#99aab5'),
)
let canSubmitComposer = $derived(
  Boolean(currentSessionUser) &&
    !attachmentUploadInFlight &&
    !isMuted &&
    (composerEdit
      ? composerValue.trim().length > 0
      : composerValue.trim().length > 0 || selectedAttachment !== null),
)
let hasComposerSelection = $derived(
  composerSelection.end > composerSelection.start,
)
let activeChannelRecord = $derived(
  isChannelMode
    ? (channelState.channels.find(
        (channel) => channel.slug === activeChannel,
      ) ?? null)
    : null,
)
let channelName = $derived(
  isChannelMode ? (activeChannelRecord?.name ?? activeChannel) : '',
)
let introIcon = $derived.by((): IconName => {
  if (!isChannelMode) return 'at'
  return activeChannelRecord?.channelType === 'voice' ? 'volume' : 'hash'
})
let dmParticipantName = $derived(
  dmState.conversations.find((entry) => entry.dmSlug === activeDmSlug)
    ?.participant.displayName ?? null,
)
let introTitle = $derived(
  isChannelMode
    ? `Welcome to #${channelName}!`
    : (dmParticipantName ?? 'Direct message'),
)
let introCopy = $derived(
  isChannelMode
    ? `This is the beginning of #${channelName}. Say something!`
    : 'This is the beginning of your direct conversation. Say something!',
)
let composerPlaceholder = $derived.by(() => {
  if (isChannelMode && isMuted) return 'You are muted in this channel'
  if (isChannelMode) return `Message #${channelName}`
  return dmParticipantName ? `Message @${dmParticipantName}` : 'Message'
})

let typingUserDisplayNames = $derived.by(() => {
  const _messageVersion = messageState.version
  const _blockVersion = blockState.version
  void _messageVersion
  void _blockVersion
  if (!isChannelMode) return []
  const typingUserIds = messageState.typingUserIdsForChannel(
    activeGuild,
    activeChannel,
  )
  if (typingUserIds.length === 0) return []
  const memberNameById = new Map(
    memberRoleData.members.map((member) => [
      member.userId,
      member.displayName || member.username,
    ]),
  )
  return typingUserIds.map((userId) => memberNameById.get(userId) ?? 'Someone')
})

let typingIndicatorText = $derived.by(() => {
  if (typingUserDisplayNames.length === 0) return null
  if (typingUserDisplayNames.length === 1) {
    return `${typingUserDisplayNames[0]} is typing...`
  }
  if (typingUserDisplayNames.length === 2) {
    return `${typingUserDisplayNames[0]} and ${typingUserDisplayNames[1]} are typing...`
  }
  if (typingUserDisplayNames.length === 3) {
    return `${typingUserDisplayNames[0]}, ${typingUserDisplayNames[1]}, and ${typingUserDisplayNames[2]} are typing...`
  }
  return 'Several people are typing...'
})

let showJumpToPresent = $derived(
  isConversationMode &&
    (distanceFromBottomPx > JUMP_TO_PRESENT_THRESHOLD_PX ||
      channelHistory.pendingNewCount > 0),
)

async function handleOpenSettings() {
  await onOpenSettings?.()
}

async function handleDismissRecoveryNudge() {
  await onDismissRecoveryNudge?.()
}

function buildCurrentAuthor(): ChatAuthorInput | null {
  if (!currentSessionUser) return null
  return {
    userId: currentSessionUser.id,
    username: currentSessionUser.username,
    displayName: currentSessionUser.displayName,
    avatarColor: currentSessionUser.avatarColor,
    roleColor: currentRoleColor,
  }
}

function clearOperationStatusTimer(): void {
  if (operationStatusResetTimer === null) return
  clearTimeout(operationStatusResetTimer)
  operationStatusResetTimer = null
}

function clearMuteStatusRefreshTimer(): void {
  if (muteStatusRefreshTimer === null) return
  clearTimeout(muteStatusRefreshTimer)
  muteStatusRefreshTimer = null
}

function clearHighlightResetTimer(): void {
  if (highlightResetTimer === null) return
  clearTimeout(highlightResetTimer)
  highlightResetTimer = null
}

function setOperationStatus(
  text: string,
  tone: 'default' | 'error' = 'default',
  autoClearMs?: number,
): void {
  operationStatusText = text
  operationStatusTone = tone
  clearOperationStatusTimer()
  if (typeof autoClearMs === 'number' && autoClearMs > 0) {
    operationStatusResetTimer = setTimeout(() => {
      operationStatusText = null
      operationStatusTone = 'default'
      operationStatusResetTimer = null
    }, autoClearMs)
  }
}

function messageFromError(error: unknown, fallback: string): string {
  return toUserFacingError(error, fallback).message
}

function formatMuteExpiry(value: string | null): string {
  if (!value) return 'an unknown time'
  const parsed = Date.parse(value)
  if (!Number.isFinite(parsed)) return value
  return new Date(parsed).toLocaleString()
}

function buildMuteStatusMessage(status: MuteStatus | null): string | null {
  if (!status?.active) return null
  const reason = status.reason?.trim()
  if (status.isPermanent) {
    return reason
      ? `You are muted in this guild permanently. Reason: ${reason}`
      : 'You are muted in this guild permanently.'
  }
  const expiry = formatMuteExpiry(status.expiresAt)
  return reason
    ? `You are muted in this guild until ${expiry}. Reason: ${reason}`
    : `You are muted in this guild until ${expiry}.`
}

function formatFileSize(sizeBytes: number): string {
  if (!Number.isFinite(sizeBytes) || sizeBytes <= 0) return '0 B'
  if (sizeBytes < 1024) return `${Math.round(sizeBytes)} B`
  if (sizeBytes < 1024 * 1024) return `${(sizeBytes / 1024).toFixed(1)} KB`
  return `${(sizeBytes / (1024 * 1024)).toFixed(1)} MB`
}

function clearSelectedAttachment(clearInput = true): void {
  selectedAttachment = null
  attachmentUploadProgress = null
  dragDepth = 0
  dragActive = false
  if (clearInput && attachmentInput) {
    attachmentInput.value = ''
  }
}

function selectAttachment(file: File): void {
  selectedAttachment = file
  attachmentError = null
}

function updateComposerSelection(target: HTMLTextAreaElement | null): void {
  if (!target) {
    composerSelection = { start: 0, end: 0 }
    return
  }
  const start = Math.max(0, target.selectionStart ?? 0)
  const end = Math.max(0, target.selectionEnd ?? start)
  composerSelection = { start, end }
}

function resetTypingStartThrottle(): void {
  lastTypingStartSentAt = 0
  typingStartChannelKey = null
}

function maybeEmitTypingStart(rawValue: string): void {
  if (mode !== 'channel' || composerEdit) return
  if (isMuted) return
  if (!rawValue.trim()) return
  const nextChannelKey = `${activeGuild}:${activeChannel}`
  if (typingStartChannelKey !== nextChannelKey) {
    typingStartChannelKey = nextChannelKey
    lastTypingStartSentAt = 0
  }
  const now = Date.now()
  if (now - lastTypingStartSentAt < TYPING_START_THROTTLE_MS) return
  const sent = messageState.sendTypingStart(activeGuild, activeChannel)
  if (!sent) return
  typingStartChannelKey = nextChannelKey
  lastTypingStartSentAt = now
}

function handleComposerInput(event: Event): void {
  const target = event.currentTarget as HTMLTextAreaElement | null
  updateComposerSelection(target)
  maybeEmitTypingStart(target?.value ?? composerValue)
}

function applyMarkdownWrap(prefix: string, suffix = prefix): void {
  const target = composerInput
  if (!target) return
  const start = target.selectionStart ?? 0
  const end = target.selectionEnd ?? start
  if (end <= start) return

  const selected = composerValue.slice(start, end)
  composerValue = `${composerValue.slice(0, start)}${prefix}${selected}${suffix}${composerValue.slice(end)}`

  const nextStart = start + prefix.length
  const nextEnd = nextStart + selected.length
  void tick().then(() => {
    if (!composerInput) return
    composerInput.focus()
    composerInput.selectionStart = nextStart
    composerInput.selectionEnd = nextEnd
    updateComposerSelection(composerInput)
  })
}

function formatSelectionBold(): void {
  applyMarkdownWrap('**')
}

function formatSelectionItalic(): void {
  applyMarkdownWrap('*')
}

function formatSelectionCode(): void {
  applyMarkdownWrap('`')
}

function openAttachmentPicker(): void {
  if (!canAttachFiles || attachmentUploadInFlight || isMuted) return
  attachmentInput?.click()
}

function handleAttachmentInputChange(event: Event): void {
  if (isMuted) return
  const target = event.currentTarget as HTMLInputElement | null
  const nextFile = target?.files?.[0] ?? null
  if (!nextFile) return
  selectAttachment(nextFile)
}

function eventHasFiles(event: DragEvent): boolean {
  const types = event.dataTransfer?.types
  if (!types) return false
  return Array.from(types).includes('Files')
}

function handleTimelineDragEnter(event: DragEvent): void {
  if (mode !== 'channel' || !canAttachFiles || isMuted || !eventHasFiles(event))
    return
  event.preventDefault()
  dragDepth += 1
  dragActive = true
}

function handleTimelineDragOver(event: DragEvent): void {
  if (mode !== 'channel' || !canAttachFiles || isMuted || !eventHasFiles(event))
    return
  event.preventDefault()
  if (event.dataTransfer) {
    event.dataTransfer.dropEffect = 'copy'
  }
  dragActive = true
}

function handleTimelineDragLeave(event: DragEvent): void {
  if (mode !== 'channel' || !canAttachFiles || isMuted || !eventHasFiles(event))
    return
  event.preventDefault()
  dragDepth = Math.max(0, dragDepth - 1)
  if (dragDepth === 0) {
    dragActive = false
  }
}

function handleTimelineDrop(event: DragEvent): void {
  if (mode !== 'channel' || !canAttachFiles || isMuted) return
  event.preventDefault()
  dragDepth = 0
  dragActive = false
  const dropped = event.dataTransfer?.files?.[0] ?? null
  if (!dropped) return
  selectAttachment(dropped)
}

async function sendComposerMessage() {
  const author = buildCurrentAuthor()
  if (!author || !isConversationMode) return
  attachmentError = null
  if (isChannelMode && isMuted && muteStatusMessage) {
    setOperationStatus(muteStatusMessage, 'error')
    return
  }
  // Enter on an empty composer is not a failed message.
  if (!composerValue.trim() && !selectedAttachment) return

  if (composerEdit && isChannelMode) {
    setOperationStatus('Saving...')
    const sent = messageState.sendMessageUpdate(
      activeGuild,
      activeChannel,
      composerEdit.messageId,
      composerValue,
    )
    if (sent) {
      leaveEditMode()
      composerSelection = { start: 0, end: 0 }
      resetTypingStartThrottle()
      setOperationStatus('Saved.', 'default', OPERATION_STATUS_AUTO_CLEAR_MS)
    } else {
      const message =
        connectionStatusText(wsLifecycleState) ?? 'Could not save message.'
      setOperationStatus(message, 'error')
      toastState.show({ variant: 'error', message })
    }
    return
  }

  if (selectedAttachment && isChannelMode) {
    if (!canAttachFiles) {
      attachmentError = PERMISSION_DENIED_MESSAGE
      setOperationStatus(PERMISSION_DENIED_MESSAGE, 'error')
      return
    }
    setOperationStatus('Uploading attachment...')
    const uploadKey = channelKey
    const caption = composerValue
    const upload = Symbol('upload')
    const isCurrent = () => activeUpload === upload
    activeUpload = upload
    syncDraft()
    attachmentUploadInFlight = true
    attachmentUploadProgress = 0
    try {
      await messageState.uploadAttachment(activeGuild, activeChannel, {
        file: selectedAttachment,
        content: caption,
        onProgress: (percentage) => {
          if (!isCurrent()) return
          attachmentUploadProgress = Math.max(0, Math.min(100, percentage))
        },
      })
      if (!isCurrent()) return
      composerValue = ''
      composerSelection = { start: 0, end: 0 }
      clearSelectedAttachment()
      resetTypingStartThrottle()
      setOperationStatus(
        'Upload complete.',
        'default',
        OPERATION_STATUS_AUTO_CLEAR_MS,
      )
    } catch (error) {
      const message = messageFromError(error, 'Failed to upload attachment')
      toastState.show({ variant: 'error', message })
      if (!isCurrent()) {
        restoreDraft(uploadKey, caption)
        return
      }
      attachmentError = message
      setOperationStatus(message, 'error')
    } finally {
      if (isCurrent()) {
        activeUpload = null
        syncDraft()
        attachmentUploadInFlight = false
        attachmentUploadProgress = null
      }
    }
    return
  }

  setOperationStatus('Sending...')
  const contentToSend = composerValue
  // Captured, because a retry can happen after moving to another conversation.
  const target = {
    key: channelKey,
    isChannel: isChannelMode,
    guild: activeGuild,
    channel: activeChannel,
    dm: activeDmSlug,
  }
  const send = (): boolean => {
    if (target.isChannel) {
      return messageState.sendMessage(
        target.guild,
        target.channel,
        contentToSend,
        author,
      )
    }
    if (!target.dm) return false
    return messageState.sendDmMessage(target.dm, contentToSend, author)
  }
  const settle = (): void => {
    if (composerKey !== target.key) {
      if (target.key && drafts.get(target.key) === contentToSend) {
        drafts.delete(target.key)
      }
      return
    }
    if (composerValue === contentToSend) composerValue = ''
    composerSelection = { start: 0, end: 0 }
    resetTypingStartThrottle()
    setOperationStatus('Sent.', 'default', OPERATION_STATUS_AUTO_CLEAR_MS)
  }

  if (send()) {
    settle()
    return
  }

  const sendFailureMessage =
    connectionStatusText(wsLifecycleState) ?? 'Message failed to send.'
  setOperationStatus(sendFailureMessage, 'error')
  toastState.show({
    variant: 'error',
    message: sendFailureMessage,
    actionLabel: 'Retry?',
    onAction: () => {
      if (send()) settle()
    },
  })
}

function findLatestOwnMessage(): ChatMessage | null {
  const currentUserId = currentSessionUser?.id
  if (!currentUserId || mode !== 'channel') return null
  for (let index = timelineMessages.length - 1; index >= 0; index -= 1) {
    const message = timelineMessages[index]
    if (!message || message.isSystem) continue
    if (message.authorUserId !== currentUserId) continue
    return message
  }
  return null
}

function startEditingMessage(message: ChatMessage): void {
  const currentUserId = currentSessionUser?.id
  if (!currentUserId || mode !== 'channel') return
  if (message.isSystem || message.authorUserId !== currentUserId) return
  if (
    message.guildSlug !== activeGuild ||
    message.channelSlug !== activeChannel
  )
    return
  clearSelectedAttachment()
  attachmentError = null
  composerEdit = { messageId: message.id }
  composerValue = message.content
  void tick().then(() => {
    if (!composerInput) return
    composerInput.focus()
    const end = composerValue.length
    composerInput.selectionStart = end
    composerInput.selectionEnd = end
    updateComposerSelection(composerInput)
  })
}

/** Back to whatever was being written before the edit began. */
function leaveEditMode(): void {
  composerEdit = null
  composerValue = (composerKey && drafts.get(composerKey)) || ''
}

function cancelComposerEdit(): void {
  leaveEditMode()
  composerSelection = { start: 0, end: 0 }
  resetTypingStartThrottle()
  composerInput?.focus()
}

function requestDeleteMessage(message: ChatMessage): void {
  const currentUserId = currentSessionUser?.id
  if (!currentUserId || mode !== 'channel') return
  if (message.isSystem) return
  const isOwnMessage = message.authorUserId === currentUserId
  if (!isOwnMessage && !canModerateMessages) return
  pendingDeleteMessage = message
  pendingDeleteRequiresReason = !isOwnMessage
  deleteReason = ''
  deleteError = null
}

function requestMessageReport(message: ChatMessage): void {
  const currentUserId = currentSessionUser?.id
  if (!currentUserId || mode !== 'channel') return
  if (message.isSystem || message.authorUserId === currentUserId) return
  pendingMessageReport = message
  reportError = null
}

function closeDeleteDialog(): void {
  if (deleteSubmitting) return
  pendingDeleteMessage = null
  pendingDeleteRequiresReason = false
  deleteReason = ''
  deleteError = null
}

function closeMessageReportDialog(): void {
  if (reportSubmitting) return
  pendingMessageReport = null
  reportError = null
}

function openVoiceKickDialog(participant: VoiceParticipant): void {
  if (!isChannelMode || !canModerateVoiceParticipants || voiceKickSubmitting)
    return
  voiceKickDialogParticipant = participant
  voiceKickReason = ''
  voiceKickError = null
}

function closeVoiceKickDialog(): void {
  if (voiceKickSubmitting) return
  voiceKickDialogParticipant = null
  voiceKickReason = ''
  voiceKickError = null
}

async function submitVoiceKick(): Promise<void> {
  if (!isChannelMode || !voiceKickDialogParticipant || voiceKickSubmitting)
    return
  const participant = voiceKickDialogParticipant
  const trimmedReason = voiceKickReason.trim()
  if (!trimmedReason) {
    voiceKickError = 'Reason is required.'
    return
  }
  if (trimmedReason.length > MAX_MODERATION_REASON_CHARS) {
    voiceKickError = `Reason must be ${MAX_MODERATION_REASON_CHARS} characters or less.`
    return
  }

  voiceKickSubmitting = true
  voiceKickError = null
  try {
    await createVoiceKick(activeGuild, {
      targetUserId: participant.userId,
      channelSlug: activeChannel,
      reason: trimmedReason,
    })
    const successMessage = 'User kicked from voice'
    setOperationStatus(
      successMessage,
      'default',
      OPERATION_STATUS_AUTO_CLEAR_MS,
    )
    toastState.show({ variant: 'success', message: successMessage })
    voiceKickDialogParticipant = null
    voiceKickReason = ''
  } catch (error) {
    voiceKickError = messageFromError(error, 'Failed to kick user from voice.')
  } finally {
    voiceKickSubmitting = false
  }
}

async function confirmDeleteMessage(): Promise<void> {
  if (!pendingDeleteMessage || mode !== 'channel') return
  if (pendingDeleteRequiresReason) {
    const trimmedReason = deleteReason.trim()
    if (!trimmedReason) {
      deleteError = 'Reason is required.'
      return
    }
    if (trimmedReason.length > MAX_MODERATION_REASON_CHARS) {
      deleteError = `Reason must be ${MAX_MODERATION_REASON_CHARS} characters or less.`
      return
    }

    deleteSubmitting = true
    deleteError = null
    setOperationStatus('Deleting...')
    try {
      await createMessageDelete(activeGuild, {
        messageId: pendingDeleteMessage.id,
        channelSlug: pendingDeleteMessage.channelSlug,
        reason: trimmedReason,
      })
      const successMessage = 'Message deleted'
      setOperationStatus(
        successMessage,
        'default',
        OPERATION_STATUS_AUTO_CLEAR_MS,
      )
      toastState.show({ variant: 'success', message: successMessage })
      pendingDeleteMessage = null
      pendingDeleteRequiresReason = false
      deleteReason = ''
      deleteError = null
    } catch (error) {
      const message = messageFromError(error, 'Could not delete message.')
      deleteError = message
      setOperationStatus(message, 'error')
      toastState.show({ variant: 'error', message })
    } finally {
      deleteSubmitting = false
    }
    return
  }

  setOperationStatus('Deleting...')
  const sent = messageState.sendMessageDelete(
    pendingDeleteMessage.guildSlug,
    pendingDeleteMessage.channelSlug,
    pendingDeleteMessage.id,
  )
  if (!sent) {
    const message =
      connectionStatusText(wsLifecycleState) ?? 'Could not delete message.'
    setOperationStatus(message, 'error')
    toastState.show({ variant: 'error', message })
    return
  }
  setOperationStatus('Deleted.', 'default', OPERATION_STATUS_AUTO_CLEAR_MS)
  closeDeleteDialog()
}

async function submitMessageReport(input: {
  reason: string
  category: ReportCategory | null
}): Promise<void> {
  if (!pendingMessageReport || mode !== 'channel') return
  reportSubmitting = true
  reportError = null
  try {
    await createMessageReport(activeGuild, {
      messageId: pendingMessageReport.id,
      reason: input.reason,
      category: input.category,
    })
    toastState.show({
      variant: 'success',
      message: REPORT_SUBMITTED_TOAST,
    })
    pendingMessageReport = null
  } catch (error) {
    reportError = messageFromError(error, 'Failed to submit report.')
  } finally {
    reportSubmitting = false
  }
}

function handleReactionRequest(message: ChatMessage, emoji: string): void {
  if (mode !== 'channel') return
  const normalizedEmoji = emoji.trim()
  if (!normalizedEmoji) return
  if (
    message.guildSlug !== activeGuild ||
    message.channelSlug !== activeChannel
  ) {
    return
  }
  messageState.sendMessageReactionToggle(
    message.guildSlug,
    message.channelSlug,
    message.id,
    normalizedEmoji,
  )
}

function handleComposerSelectionEvent(event: Event): void {
  const target = event.currentTarget as HTMLTextAreaElement | null
  updateComposerSelection(target)
}

function handleComposerKeydown(event: KeyboardEvent) {
  const isShortcutModifier = event.ctrlKey || event.metaKey
  if (isShortcutModifier && !event.shiftKey && !event.altKey) {
    const key = event.key.toLowerCase()
    if (key === 'b') {
      event.preventDefault()
      formatSelectionBold()
      return
    }
    if (key === 'i') {
      event.preventDefault()
      formatSelectionItalic()
      return
    }
    if (key === 'e') {
      event.preventDefault()
      formatSelectionCode()
      return
    }
  }

  if (
    event.key === 'ArrowUp' &&
    !event.altKey &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.shiftKey
  ) {
    const target = event.currentTarget as HTMLTextAreaElement | null
    const selectionStart = target?.selectionStart ?? 0
    const selectionEnd = target?.selectionEnd ?? 0
    if (
      !selectedAttachment &&
      composerValue.trim().length === 0 &&
      selectionStart === 0 &&
      selectionEnd === 0
    ) {
      const latestOwn = findLatestOwnMessage()
      if (latestOwn) {
        event.preventDefault()
        startEditingMessage(latestOwn)
      }
    }
    return
  }

  if (event.key === 'Escape' && composerEdit) {
    event.preventDefault()
    cancelComposerEdit()
    return
  }

  if (event.key !== 'Enter') return

  if (event.shiftKey) {
    event.preventDefault()
    const target = event.currentTarget as HTMLTextAreaElement | null
    const start = target?.selectionStart ?? composerValue.length
    const end = target?.selectionEnd ?? composerValue.length
    composerValue = `${composerValue.slice(0, start)}\n${composerValue.slice(end)}`
    if (target) {
      void tick().then(() => {
        target.selectionStart = start + 1
        target.selectionEnd = start + 1
      })
    }
    return
  }

  event.preventDefault()
  void sendComposerMessage()
}

function updateViewportMetrics(
  target: HTMLDivElement | null,
  guildSlug = activeGuild,
  channelSlug = activeChannel,
): void {
  if (!target) {
    scrollTop = 0
    viewportHeight = 320
    distanceFromBottomPx = 0
    return
  }

  scrollTop = target.scrollTop
  timelineRowsTop = timelineRows?.offsetTop ?? 0
  viewportHeight = target.clientHeight || 320
  distanceFromBottomPx = Math.max(
    0,
    target.scrollHeight - (target.scrollTop + target.clientHeight),
  )

  if (isNearBottom()) pinnedToBottom = true
  else if (target.scrollTop < lastScrollTop) pinnedToBottom = false
  lastScrollTop = target.scrollTop

  // Zero means "follow the newest message", so a timeline left at the bottom
  // reopens at the bottom even if messages arrived in the meantime.
  const canScroll = target.scrollHeight > target.clientHeight
  const savedScrollTop = canScroll && pinnedToBottom ? 0 : target.scrollTop

  if (isChannelMode) {
    messageState.setScrollTop(guildSlug, channelSlug, savedScrollTop)
    if (isNearBottom()) {
      messageState.clearPendingNew(guildSlug, channelSlug)
    }
  } else if (isDmMode && activeDmSlug) {
    messageState.setScrollTopForDm(activeDmSlug, savedScrollTop)
    if (isNearBottom()) {
      messageState.clearPendingNewForDm(activeDmSlug)
    }
  }
}

function isNearBottom(threshold = AT_BOTTOM_THRESHOLD_PX): boolean {
  return distanceFromBottomPx <= threshold
}

function scrollToBottom(): void {
  const viewport = timelineViewport
  if (!viewport) return
  viewport.scrollTop = viewport.scrollHeight
  pinnedToBottom = true
  updateViewportMetrics(viewport)
}

/**
 * Applies measured heights without the content jumping: stay pinned to the
 * bottom if we were there, otherwise absorb growth above the visible area.
 */
function applyRowHeights(changes: Map<string, number>): void {
  const next = { ...measuredRowHeights }
  let shiftAbove = 0
  let changed = false
  for (const row of virtualRows.rows) {
    const height = changes.get(row.id)
    if (height === undefined || Math.abs(height - row.height) < 0.5) continue
    changed = true
    next[row.id] = height
    if (timelineRowsTop + row.top + row.height <= scrollTop) {
      shiftAbove += height - row.height
    }
  }
  if (!changed) return
  measuredRowHeights = next

  void tick().then(() => {
    const viewport = timelineViewport
    if (!viewport) return
    if (pinnedToBottom) {
      scrollToBottom()
    } else if (shiftAbove !== 0) {
      viewport.scrollTop += shiftAbove
      updateViewportMetrics(viewport)
    }
  })
}

let pendingRowHeights = new Map<string, number>()

function queueRowHeight(
  node: HTMLElement,
  height: number,
  schedule: (flush: () => void) => void,
): void {
  const id = node.dataset.rowId
  if (!id || height <= 0) return
  if (pendingRowHeights.size === 0) {
    schedule(() => {
      const heights = pendingRowHeights
      pendingRowHeights = new Map()
      applyRowHeights(heights)
    })
  }
  pendingRowHeights.set(id, height)
}

const rowObserver =
  typeof ResizeObserver === 'undefined'
    ? null
    : new ResizeObserver((entries) => {
        for (const entry of entries) {
          queueRowHeight(
            entry.target as HTMLElement,
            entry.borderBoxSize[0]?.blockSize ?? 0,
            // Relayout inside the callback would trip the observer's loop guard.
            requestAnimationFrame,
          )
        }
      })

// Measure on mount so the first paint is already laid out correctly; the
// observer then only reports real changes such as an image loading.
const observeRow: Attachment<HTMLElement> = (node) => {
  queueRowHeight(node, node.getBoundingClientRect().height, queueMicrotask)
  rowObserver?.observe(node)
  return () => rowObserver?.unobserve(node)
}

// The viewport shrinks when the composer grows or a banner appears.
const observeViewport: Attachment<HTMLDivElement> = (node) => {
  if (typeof ResizeObserver === 'undefined') return
  const observer = new ResizeObserver(() => {
    requestAnimationFrame(() => {
      // Hidden elements measure 0, which would look like being at the bottom.
      if (!visible) return
      if (pinnedToBottom) scrollToBottom()
      else updateViewportMetrics(node)
    })
  })
  observer.observe(node)
  return () => observer.disconnect()
}

async function loadOlderHistoryIfNeeded(): Promise<void> {
  if (!isConversationMode || loadHistoryInFlight) return
  if (!channelHistory.hasMoreHistory || channelHistory.loadingHistory) return
  if (scrollTop > HISTORY_LOAD_TRIGGER_PX) return

  const viewport = timelineViewport
  if (!viewport) return
  const loadGuild = activeGuild
  const loadChannel = activeChannel
  const loadDm = activeDmSlug
  const loadKey = isChannelMode
    ? `${loadGuild}:${loadChannel}`
    : loadDm
      ? `dm:${loadDm}`
      : null
  if (!loadKey) return

  loadHistoryInFlight = true
  const beforeHeight = viewport.scrollHeight
  const beforeTop = viewport.scrollTop

  try {
    if (isChannelMode) {
      await messageState.loadOlderHistory(loadGuild, loadChannel)
    } else if (loadDm) {
      await messageState.loadOlderDmHistory(loadDm)
    }
  } finally {
    await tick()
    const nextViewport = timelineViewport
    const currentKey = isChannelMode
      ? `${activeGuild}:${activeChannel}`
      : activeDmSlug
        ? `dm:${activeDmSlug}`
        : null
    if (nextViewport && currentKey === loadKey) {
      const delta = Math.max(0, nextViewport.scrollHeight - beforeHeight)
      nextViewport.scrollTop = beforeTop + delta
      updateViewportMetrics(nextViewport, loadGuild, loadChannel)
    }
    loadHistoryInFlight = false
  }
}

function handleTimelineScroll(event: Event): void {
  const target = event.currentTarget as HTMLDivElement | null
  if (!target || !visible) return
  updateViewportMetrics(target, activeGuild, activeChannel)
  if (target.scrollTop <= HISTORY_LOAD_TRIGGER_PX) {
    void loadOlderHistoryIfNeeded()
  }
}

function jumpToPresent(): void {
  const target = timelineViewport
  if (!target) return
  target.scrollTop = target.scrollHeight
  updateViewportMetrics(target, activeGuild, activeChannel)
  if (isChannelMode) {
    messageState.clearPendingNew(activeGuild, activeChannel)
  } else if (isDmMode && activeDmSlug) {
    messageState.clearPendingNewForDm(activeDmSlug)
  }
  // On touch devices this would open the keyboard over the messages.
  if (window.matchMedia?.('(pointer: fine)').matches) composerInput?.focus()
}

async function jumpToChannelMessage(messageId: string): Promise<void> {
  if (!isChannelMode) return
  const normalizedMessageId = messageId.trim()
  if (!normalizedMessageId) return

  const jumpGuild = activeGuild
  const jumpChannel = activeChannel
  await messageState.ensureHistoryLoaded(jumpGuild, jumpChannel)
  for (let attempt = 0; attempt < 200; attempt += 1) {
    const hasMessage = messageState
      .timeline(jumpGuild, jumpChannel)
      .some((entry) => entry.id === normalizedMessageId)
    if (hasMessage) break
    const historyState = messageState.historyStateForChannel(
      jumpGuild,
      jumpChannel,
    )
    if (!historyState.hasMoreHistory || historyState.loadingHistory) break
    await messageState.loadOlderHistory(jumpGuild, jumpChannel)
  }

  await tick()
  if (
    !isChannelMode ||
    activeGuild !== jumpGuild ||
    activeChannel !== jumpChannel
  )
    return
  const viewport = timelineViewport
  const row = virtualRows.rows.find((entry) => entry.id === normalizedMessageId)
  if (!viewport || !row) {
    setOperationStatus('Message not found in this channel history.', 'error')
    return
  }

  const centeredTop = Math.max(
    0,
    (timelineRows?.offsetTop ?? 0) +
      row.top -
      Math.max(0, Math.round((viewport.clientHeight - row.height) / 2)),
  )
  viewport.scrollTop = centeredTop
  updateViewportMetrics(viewport, jumpGuild, jumpChannel)
  clearHighlightResetTimer()
  highlightedMessageId = normalizedMessageId
  highlightResetTimer = setTimeout(() => {
    highlightedMessageId = null
    highlightResetTimer = null
  }, 2_500)
}

$effect(() => {
  if (!isConversationMode) return
  activeGuild
  activeChannel
  activeDmSlug
  void tick().then(() => {
    composerInput?.focus()
  })
})

$effect(() => {
  messageState.setCurrentUser(currentSessionUser?.id ?? null)
})

$effect(() => {
  if (!isChannelMode || !activeGuild || activeGuildRecord?.isOwner) return
  // untrack: loadMembers reads/writes guildState.memberRoleDataByGuild, which
  // would re-fire this effect (member data loop) for non-owners.
  untrack(() =>
    guildState.loadMembers(activeGuild).catch(() => {
      // Member role data is loaded opportunistically for attachment permission gating.
    }),
  )
})

$effect(() => {
  if (!isChannelMode || !activeGuild) return
  // untrack: refresh reads/writes muteStatusState (loading/status/version),
  // which would re-fire this effect in a loop.
  untrack(() => muteStatusState.refresh(activeGuild).catch(() => {}))
})

$effect(() => {
  clearMuteStatusRefreshTimer()
  if (!isChannelMode || !activeGuild) return
  if (
    !activeMuteStatus?.active ||
    activeMuteStatus.isPermanent ||
    !activeMuteStatus.expiresAt
  ) {
    return
  }
  const expiresAtMs = Date.parse(activeMuteStatus.expiresAt)
  if (!Number.isFinite(expiresAtMs)) return
  const delayMs = Math.max(
    250,
    Math.min(MAX_TIMEOUT_MS, Math.round(expiresAtMs - Date.now() + 250)),
  )
  muteStatusRefreshTimer = setTimeout(() => {
    void muteStatusState.refresh(activeGuild).catch(() => {})
  }, delayMs)
})

$effect(() => {
  if (!isConversationMode) {
    composerEdit = null
    composerSelection = { start: 0, end: 0 }
    pendingDeleteMessage = null
    pendingDeleteRequiresReason = false
    deleteReason = ''
    deleteError = null
    deleteSubmitting = false
    pendingMessageReport = null
    reportError = null
    reportSubmitting = false
    voiceKickDialogParticipant = null
    voiceKickReason = ''
    voiceKickError = null
    voiceKickSubmitting = false
    attachmentContextKey = null
    resetTypingStartThrottle()
    clearSelectedAttachment()
    attachmentError = null
    attachmentUploadInFlight = false
    highlightedMessageId = null
    clearHighlightResetTimer()
    return
  }
  if (!isChannelMode) {
    composerEdit = null
    pendingDeleteMessage = null
    pendingDeleteRequiresReason = false
    deleteReason = ''
    deleteError = null
    deleteSubmitting = false
    pendingMessageReport = null
    reportError = null
    reportSubmitting = false
    voiceKickDialogParticipant = null
    voiceKickReason = ''
    voiceKickError = null
    voiceKickSubmitting = false
    resetTypingStartThrottle()
    clearSelectedAttachment()
    attachmentError = null
    attachmentUploadInFlight = false
    return
  }
  if (
    pendingDeleteMessage &&
    (pendingDeleteMessage.guildSlug !== activeGuild ||
      pendingDeleteMessage.channelSlug !== activeChannel)
  ) {
    pendingDeleteMessage = null
    pendingDeleteRequiresReason = false
    deleteReason = ''
    deleteError = null
    deleteSubmitting = false
  }
  if (
    pendingMessageReport &&
    (pendingMessageReport.guildSlug !== activeGuild ||
      pendingMessageReport.channelSlug !== activeChannel)
  ) {
    pendingMessageReport = null
    reportError = null
    reportSubmitting = false
  }
  if (
    voiceKickDialogParticipant &&
    !activeVoiceParticipants.some(
      (participant) =>
        participant.userId === voiceKickDialogParticipant?.userId,
    )
  ) {
    voiceKickDialogParticipant = null
    voiceKickReason = ''
    voiceKickError = null
  }
  if (!composerEdit) return
  const exists = timelineMessages.some(
    (message) => message.id === composerEdit?.messageId,
  )
  if (!exists) {
    composerEdit = null
  }
})

$effect(() => {
  if (!isChannelMode) return
  const _messageVersion = messageState.version
  void _messageVersion
  const pendingMessageId = messageState.consumePendingChannelMessageJump(
    activeGuild,
    activeChannel,
  )
  if (!pendingMessageId) return
  void jumpToChannelMessage(pendingMessageId)
})

$effect(() => {
  if (!isChannelMode || !isMuted) return
  clearSelectedAttachment()
})

$effect(() => {
  if (!isChannelMode) return
  const key = `${activeGuild}:${activeChannel}`
  if (attachmentContextKey === key) return
  attachmentContextKey = key
  attachmentError = null
  attachmentUploadInFlight = false
  resetTypingStartThrottle()
  clearSelectedAttachment()
})

$effect(() => {
  viewportHeight = timelineViewport?.clientHeight || 320
})

$effect(() => {
  void composerValue
  if (!composerInput) return
  composerInput.style.height = 'auto'
  composerInput.style.height = `${composerInput.scrollHeight}px`
})

$effect(() => {
  if (!isConversationMode || !visible) {
    // Not on screen, so not "active": new messages have to count as unread.
    // Forgetting the key restores the scroll position when it is shown again.
    restoringTimelineKey = null
    lastTailMessageId = null
    skipNextTailChange = false
    messageState.setActiveDm(null)
    if (!isConversationMode) wsClient.setDmSubscription?.(null)
    return
  }

  const currentKey =
    isChannelMode && activeGuild && activeChannel
      ? `${activeGuild}:${activeChannel}`
      : isDmMode && activeDmSlug
        ? `dm:${activeDmSlug}`
        : null
  if (!currentKey) return

  let currentHistory = channelHistory
  let restoreGuild = activeGuild
  let restoreChannel = activeChannel
  let restoreDm = activeDmSlug
  if (isChannelMode) {
    currentHistory = messageState.historyStateForChannel(
      activeGuild,
      activeChannel,
    )
    messageState.setActiveChannel(activeGuild, activeChannel)
    wsClient.setDmSubscription?.(null)
    void messageState
      .ensureHistoryLoaded(activeGuild, activeChannel)
      .catch(() => {})
  } else if (isDmMode && activeDmSlug) {
    currentHistory = messageState.historyStateForDm(activeDmSlug)
    messageState.setActiveDm(activeDmSlug)
    wsClient.setDmSubscription?.(activeDmSlug)
    void messageState.ensureDmHistoryLoaded(activeDmSlug).catch(() => {})
  }

  if (restoringTimelineKey === currentKey) return

  restoringTimelineKey = currentKey
  skipNextTailChange = !currentHistory.initialized
  lastTailMessageId = timelineMessages.at(-1)?.id ?? null

  void tick().then(() => {
    const liveKey =
      isChannelMode && activeGuild && activeChannel
        ? `${activeGuild}:${activeChannel}`
        : isDmMode && activeDmSlug
          ? `dm:${activeDmSlug}`
          : null
    if (liveKey !== currentKey) {
      return
    }
    const viewport = timelineViewport
    if (!viewport) return

    const savedTop = isChannelMode
      ? messageState.scrollTopForChannel(restoreGuild, restoreChannel)
      : restoreDm
        ? messageState.scrollTopForDm(restoreDm)
        : 0
    pinnedToBottom = savedTop <= 0
    if (savedTop > 0) {
      viewport.scrollTop = savedTop
      lastScrollTop = savedTop
    } else {
      viewport.scrollTop = viewport.scrollHeight
      if (isChannelMode) {
        messageState.clearPendingNew(restoreGuild, restoreChannel)
      } else if (restoreDm) {
        messageState.clearPendingNewForDm(restoreDm)
      }
    }
    updateViewportMetrics(viewport, restoreGuild, restoreChannel)

    if (viewport.scrollTop <= HISTORY_LOAD_TRIGGER_PX) {
      void loadOlderHistoryIfNeeded()
    }
  })
})

$effect(() => {
  if (!isConversationMode || !visible) return

  const _messageVersion = messageState.version
  const _blockVersion = blockState.version
  void _messageVersion
  void _blockVersion
  const contextKey = isChannelMode
    ? `${activeGuild}:${activeChannel}`
    : activeDmSlug
      ? `dm:${activeDmSlug}`
      : null
  if (!contextKey) return
  const currentTail = timelineMessages.at(-1)?.id ?? null
  if (!currentTail || currentTail === lastTailMessageId) return

  if (skipNextTailChange) {
    // First page of history just arrived: open on the newest message unless
    // the user had scrolled away the last time they were here.
    skipNextTailChange = false
    lastTailMessageId = currentTail
    if (pinnedToBottom) void tick().then(scrollToBottom)
    return
  }

  lastTailMessageId = currentTail

  if (isNearBottom(JUMP_TO_PRESENT_THRESHOLD_PX)) {
    const tailGuild = activeGuild
    const tailChannel = activeChannel
    const tailDm = activeDmSlug
    const tailKey = contextKey
    void tick().then(() => {
      const liveKey = isChannelMode
        ? `${activeGuild}:${activeChannel}`
        : activeDmSlug
          ? `dm:${activeDmSlug}`
          : null
      if (liveKey !== tailKey) {
        return
      }
      const viewport = timelineViewport
      if (!viewport) return
      viewport.scrollTop = viewport.scrollHeight
      updateViewportMetrics(viewport, tailGuild, tailChannel)
      if (isChannelMode) {
        messageState.clearPendingNew(tailGuild, tailChannel)
      } else if (tailDm) {
        messageState.clearPendingNewForDm(tailDm)
      }
    })
    return
  }

  if (isChannelMode) {
    messageState.addPendingNew(activeGuild, activeChannel, 1)
  } else if (activeDmSlug) {
    messageState.addPendingNewForDm(activeDmSlug, 1)
  }
})

onMount(() => {
  const unsubscribeLifecycle = wsClient.subscribeLifecycle((state) => {
    wsLifecycleState = state
  })
  const unsubscribeEnvelopes = wsClient.subscribe((envelope) => {
    const wsError = parseWsErrorEnvelope(envelope)
    if (!wsError) return
    const userFacing = toUserFacingError(wsError, 'Message operation failed.')
    setOperationStatus(userFacing.message, 'error')
    toastState.show({ variant: 'error', message: userFacing.message })
  })
  return () => {
    clearOperationStatusTimer()
    clearMuteStatusRefreshTimer()
    clearHighlightResetTimer()
    rowObserver?.disconnect()
    composerKey = null
    activeUpload = null
    unsubscribeLifecycle()
    unsubscribeEnvelopes()
  }
})
</script>

{#if mode === 'admin' || mode === 'settings'}
  <div class="h-full overflow-y-auto px-4 py-10 md:px-10">
    <div class="mx-auto max-w-[740px]">
      {#if mode === 'settings'}
        <ProfileSettingsView />
      {:else if canShowAdminPanel}
        <AdminPanel />
      {:else}
        <p class="notice notice-error">
          Admin access is only available to the instance administrator.
        </p>
      {/if}
    </div>
  </div>
{:else}
  <section class="flex h-full min-h-0 flex-col">
    {#if shouldShowRecoveryNudge}
      <div
        class="flex min-h-9 shrink-0 flex-wrap items-center justify-center gap-x-3 gap-y-1 bg-primary px-3 py-1 text-sm font-medium text-white"
        role="status"
      >
        <span>Add a recovery email to protect this identity.</span>
        <button
          type="button"
          class="h-6 rounded-md border border-white/80 px-2 text-sm hover:bg-white hover:text-primary"
          onclick={() => void handleOpenSettings()}
        >
          Set up recovery email
        </button>
        <button
          type="button"
          class="inline-flex size-6 items-center justify-center rounded-md hover:bg-white/20"
          aria-label="Not now"
          title="Not now"
          onclick={() => void handleDismissRecoveryNudge()}
        >
          <Icon name="close" class="size-4.5" />
        </button>
      </div>
    {/if}

    {#if connectionStatusMessage}
      <p
        class="shrink-0 bg-warning px-3 py-1.5 text-center text-sm font-medium text-black"
        data-testid="connection-status"
        aria-live="polite"
      >
        {connectionStatusMessage}
      </p>
    {/if}

    {#if voiceStatusMessage}
      <p
        class="shrink-0 bg-destructive px-3 py-1.5 text-center text-sm font-medium text-white"
        data-testid="voice-connection-status"
        aria-live={voiceConnectionState === 'failed' ? 'assertive' : 'polite'}
      >
        {voiceStatusMessage}
      </p>
    {/if}

    {#if !isConversationMode}
      <div
        class="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 px-6 text-center"
        data-testid="home-empty-state"
      >
        <Icon name="chatGroup" class="size-16 text-white/15" />
        <h2 class="text-xl font-bold text-heading">Pick up a conversation</h2>
        <p class="max-w-sm text-base text-muted-foreground">
          Choose a direct message on the left, or open one of your guilds.
          Press <kbd class="rounded-sm bg-well px-1.5 font-sans text-sm">Ctrl K</kbd>
          to jump anywhere.
        </p>
      </div>
    {:else}
      <div
        class="relative min-h-0 flex-1"
        ondragenter={handleTimelineDragEnter}
        ondragover={handleTimelineDragOver}
        ondragleave={handleTimelineDragLeave}
        ondrop={handleTimelineDrop}
        role="region"
        aria-label={isChannelMode ? 'Channel timeline' : 'Direct message timeline'}
        data-testid="channel-timeline"
      >
        <div
          class="relative h-full overflow-y-auto"
          bind:this={timelineViewport}
          {@attach observeViewport}
          onscroll={handleTimelineScroll}
          role="log"
          aria-live="polite"
          aria-relevant="additions text"
          data-testid="channel-timeline-scroll"
        >
          <div class="flex min-h-full flex-col justify-end pb-4">
            {#if channelHistory.loadingHistory}
              <div
                class="space-y-5 px-4 py-4 motion-safe:animate-pulse"
                data-testid="history-loading-skeletons"
              >
                {#each Array.from({ length: HISTORY_SKELETON_COUNT }) as _, index (`skeleton-${index}`)}
                  <div class="flex gap-4">
                    <span class="size-10 shrink-0 rounded-full bg-white/8"></span>
                    <span class="min-w-0 flex-1 space-y-2 pt-1">
                      <span class="block h-4 w-28 rounded-full bg-white/10"></span>
                      <span class="block h-4 w-3/5 rounded-full bg-white/6"></span>
                    </span>
                  </div>
                {/each}
              </div>
            {:else if !channelHistory.hasMoreHistory}
              <div class="px-4 pt-6 pb-2">
                <span
                  class="mb-2 inline-flex size-[68px] items-center justify-center rounded-full bg-white/10 text-heading"
                >
                  <Icon name={introIcon} class="size-11" />
                </span>
                <h2 class="text-3xl font-bold break-words text-heading">
                  {introTitle}
                </h2>
                <p
                  class="mt-1 text-base text-muted-foreground"
                  data-testid={timelineMessages.length === 0
                    ? 'message-empty-state'
                    : undefined}
                >
                  {introCopy}
                </p>
              </div>
            {/if}

            {#if timelineMessages.length > 0}
              <div
                class="relative shrink-0"
                style:height={`${virtualRows.totalHeight}px`}
                bind:this={timelineRows}
              >
                {#each visibleRows as row (row.id)}
                  <div
                    class={`absolute inset-x-0 ${row.compact || row.message.isSystem ? '' : 'pt-[17px]'}`}
                    style:top={`${row.top}px`}
                    data-row-id={row.id}
                    data-testid={`message-window-row-${row.message.id}`}
                    {@attach observeRow}
                  >
                    {#if row.dayLabel}
                      <div
                        class="mx-4 mb-4 flex items-center gap-1 text-xs font-semibold text-muted-foreground"
                        role="separator"
                      >
                        <span class="h-px flex-1 bg-white/10"></span>
                        <span class="px-1">{row.dayLabel}</span>
                        <span class="h-px flex-1 bg-white/10"></span>
                      </div>
                    {/if}
                    <div
                      class={`transition-colors duration-500 ${
                        highlightedMessageId === row.message.id
                          ? 'bg-primary/20 shadow-[inset_2px_0_0_var(--primary)]'
                          : ''
                      }`}
                    >
                      <MessageBubble
                        message={row.message}
                        compact={row.compact}
                        currentUserId={currentSessionUser?.id ?? null}
                        hasManageMessagesPermission={canModerateMessages}
                        onEditRequest={startEditingMessage}
                        onDeleteRequest={requestDeleteMessage}
                        onReportRequest={requestMessageReport}
                        onReactRequest={handleReactionRequest}
                      />
                    </div>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        </div>

        {#if dragActive}
          <div
            class="pointer-events-none absolute inset-3 z-20 flex items-center justify-center rounded-xl border-2 border-dashed border-white/70 bg-primary/90 text-lg font-bold text-white"
            data-testid="message-attachment-drag-overlay"
          >
            Drop file to attach
          </div>
        {/if}

        {#if showJumpToPresent}
          <button
            type="button"
            class="absolute inset-x-4 bottom-0 z-10 flex h-8 items-center justify-between rounded-t-lg bg-raised px-4 text-sm font-medium text-foreground shadow-lg hover:text-heading"
            onclick={jumpToPresent}
            data-testid="jump-to-present"
          >
            {#if channelHistory.pendingNewCount > 0}
              Jump to present ({channelHistory.pendingNewCount} new)
            {:else}
              Jump to present
            {/if}
            <Icon name="arrowDown" class="size-4" />
          </button>
        {/if}
      </div>

      {#if showVoicePanel}
        <div class="mx-2 mb-2 max-h-[40%] shrink-0 overflow-y-auto">
          <VoicePanel
            channelName={channelName}
            participants={activeVoiceParticipants}
            canModerateVoiceParticipants={canModerateVoiceParticipants}
            onParticipantVolumeChange={(participantUserId, volumePercent) => {
              voiceState.setParticipantVolume(participantUserId, volumePercent)
            }}
            onKickFromVoice={(participantUserId) => {
              const participant = activeVoiceParticipants.find(
                (entry) => entry.userId === participantUserId,
              )
              if (!participant) return
              openVoiceKickDialog(participant)
            }}
          />
        </div>
      {/if}

      {#if showVoiceBar}
        <div class="mx-2 mb-2 shrink-0">
          <VoiceBar
            guildName={activeGuildRecord?.name ?? activeGuild}
            channelName={channelName}
            connectionState={voiceConnectionState}
            isMuted={voiceState.isMuted}
            isDeafened={voiceState.isDeafened}
            isParticipantsOpen={participantsOpen}
            onToggleParticipants={() => {
              participantsOpen = !participantsOpen
            }}
            onToggleMute={() => voiceState.toggleMute()}
            onToggleDeafen={() => voiceState.toggleDeafen()}
            onDisconnect={() => voiceState.disconnect()}
          />
        </div>
      {/if}

      <div class="shrink-0 px-2 pb-2">
        <div class="flex h-5 items-center justify-between gap-4 px-2 text-xs">
          {#if isChannelMode && typingIndicatorText}
            <p
              class="truncate font-medium text-foreground"
              aria-live="polite"
              data-testid="typing-indicator"
            >
              {typingIndicatorText}
            </p>
          {/if}
          {#if operationStatusText}
            <p
              class={`ml-auto truncate ${operationStatusTone === 'error' ? 'text-danger' : 'text-muted-foreground'}`}
              aria-live={operationStatusTone === 'error' ? 'assertive' : 'polite'}
              data-testid="composer-operation-status"
            >
              {operationStatusText}
            </p>
          {/if}
        </div>

        {#if isChannelMode && muteStatusMessage}
          <p
            class="notice notice-error mb-2"
            data-testid="mute-status-banner"
          >
            {muteStatusMessage}
          </p>
        {/if}

        <div class="rounded-lg border bg-raised">
          {#if composerEdit}
            <div
              class="flex h-8 items-center justify-between border-b px-4 text-xs text-muted-foreground"
            >
              <span>Editing message · Enter to save · Escape to cancel</span>
              <button
                type="button"
                class="font-medium text-link hover:underline"
                onclick={cancelComposerEdit}
              >
                Cancel
              </button>
            </div>
          {/if}
          {#if isChannelMode}
            <input
              type="file"
              class="hidden"
              bind:this={attachmentInput}
              onchange={handleAttachmentInputChange}
              data-testid="message-attachment-input"
            />
            {#if selectedAttachment}
              <div
                class="m-2 flex max-w-sm items-center gap-3 rounded-lg border bg-popover p-3 text-sm"
                data-testid="attachment-preview-chip"
              >
                <Icon name="file" class="size-8 text-mention" />
                <span class="min-w-0 flex-1 leading-tight">
                  <span class="block truncate">{selectedAttachment.name}</span>
                  <span class="text-xs text-muted-foreground">
                    {formatFileSize(selectedAttachment.size)}
                  </span>
                </span>
                <button
                  type="button"
                  class="icon-btn hover:text-danger"
                  onclick={() => clearSelectedAttachment()}
                  disabled={attachmentUploadInFlight}
                  aria-label="Remove attachment"
                  title="Remove attachment"
                  data-testid="attachment-preview-remove"
                >
                  <Icon name="trash" />
                </button>
              </div>
            {/if}
            {#if attachmentError}
              <p
                class="notice notice-error m-2"
                data-testid="attachment-error"
              >
                {attachmentError}
              </p>
            {/if}
            {#if attachmentUploadInFlight && attachmentUploadProgress !== null}
              <div class="m-2" data-testid="attachment-upload-progress">
                <div class="h-1.5 w-full overflow-hidden rounded-full bg-well">
                  <div
                    class="h-full rounded-full bg-primary transition-[width]"
                    style:width={`${Math.max(0, Math.min(100, attachmentUploadProgress))}%`}
                  ></div>
                </div>
                <p class="mt-1 text-xs text-muted-foreground">
                  Uploading {Math.round(attachmentUploadProgress)}%
                </p>
              </div>
            {/if}
          {/if}

          <div class="relative flex items-start px-2">
            {#if hasComposerSelection}
              <div
                class="absolute -top-9 left-12 z-10 flex rounded-lg border bg-popover p-0.5 shadow-lg"
                role="toolbar"
                aria-label="Text formatting"
                data-testid="message-markdown-toolbar"
              >
                <button
                  type="button"
                  class="icon-btn"
                  onmousedown={(event) => event.preventDefault()}
                  onclick={formatSelectionBold}
                  aria-label="Bold"
                  title="Bold (Ctrl+B)"
                  data-testid="message-format-bold"
                >
                  <Icon name="bold" />
                </button>
                <button
                  type="button"
                  class="icon-btn"
                  onmousedown={(event) => event.preventDefault()}
                  onclick={formatSelectionItalic}
                  aria-label="Italic"
                  title="Italic (Ctrl+I)"
                  data-testid="message-format-italic"
                >
                  <Icon name="italic" />
                </button>
                <button
                  type="button"
                  class="icon-btn"
                  onmousedown={(event) => event.preventDefault()}
                  onclick={formatSelectionCode}
                  aria-label="Code"
                  title="Code (Ctrl+E)"
                  data-testid="message-format-code"
                >
                  <Icon name="code" />
                </button>
              </div>
            {/if}
            {#if isChannelMode}
              <button
                type="button"
                class="icon-btn my-3 mr-2"
                onclick={openAttachmentPicker}
                disabled={!canAttachFiles || attachmentUploadInFlight}
                title={isMuted && muteStatusMessage
                  ? muteStatusMessage
                  : canAttachFiles
                    ? 'Attach a file'
                    : PERMISSION_DENIED_MESSAGE}
                aria-label="Attach file"
                data-testid="message-attachment-button"
              >
                <Icon name="plusCircle" class="size-6" />
              </button>
            {/if}
            <textarea
              id="message-composer"
              rows="1"
              data-testid="message-composer-input"
              class="max-h-[40dvh] min-h-[54px] w-full resize-none bg-transparent px-1 py-4 text-base/[22px] text-foreground placeholder:text-muted-foreground/70 focus:outline-none disabled:cursor-not-allowed"
              aria-label={isChannelMode ? `Message #${channelName}` : 'Message'}
              placeholder={composerPlaceholder}
              bind:this={composerInput}
              bind:value={composerValue}
              onkeydown={handleComposerKeydown}
              oninput={handleComposerInput}
              onfocus={handleComposerSelectionEvent}
              onclick={handleComposerSelectionEvent}
              onkeyup={handleComposerSelectionEvent}
              onselect={handleComposerSelectionEvent}
              disabled={isChannelMode && (attachmentUploadInFlight || isMuted)}
            ></textarea>
            <button
              type="button"
              class="icon-btn my-3 ml-1 enabled:text-link"
              onclick={() => void sendComposerMessage()}
              disabled={!canSubmitComposer}
              aria-label={composerEdit ? 'Save' : 'Send'}
              title={composerEdit ? 'Save' : 'Send'}
              data-testid="message-composer-submit"
            >
              <Icon name="send" />
            </button>
          </div>
        </div>
      </div>
    {/if}
  </section>
{/if}

{#if voiceKickDialogParticipant}
  {const kickName = $derived(
    voiceKickDialogParticipant.displayName ??
      voiceKickDialogParticipant.username,
  )}
  <Modal
    title={`Kick ${kickName}`}
    label={`Kick ${kickName} from voice`}
    description="Provide a reason before disconnecting this user from the voice channel."
    testid="voice-kick-dialog"
    onclose={closeVoiceKickDialog}
  >
    <label class="block space-y-1.5">
      <span class="text-sm font-medium">Reason</span>
      <textarea
        class="field min-h-24"
        bind:value={voiceKickReason}
        data-testid="voice-kick-reason-input"
        maxlength={MAX_MODERATION_REASON_CHARS}
        placeholder="Required moderation reason"
      ></textarea>
    </label>
    {#if voiceKickError}
      <p class="mt-2 text-sm text-danger" data-testid="voice-kick-error">
        {voiceKickError}
      </p>
    {/if}
    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeVoiceKickDialog}
        disabled={voiceKickSubmitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={() => void submitVoiceKick()}
        disabled={voiceKickSubmitting}
        data-testid="voice-kick-submit-button"
      >
        {voiceKickSubmitting ? 'Kicking...' : 'Kick from voice'}
      </button>
    {/snippet}
  </Modal>
{/if}

<ReportDialog
  open={pendingMessageReport !== null}
  title={
    pendingMessageReport
      ? `Report message from ${pendingMessageReport.authorDisplayName}`
      : 'Report message'
  }
  description="Describe why this message should be reviewed by moderators."
  submitLabel="Submit report"
  submitting={reportSubmitting}
  errorMessage={reportError}
  onCancel={closeMessageReportDialog}
  onSubmit={(payload) => void submitMessageReport(payload)}
/>

{#if pendingDeleteMessage}
  <Modal
    title="Delete message"
    description={pendingDeleteRequiresReason
      ? 'Provide a moderation reason before deleting this message for everyone in the channel.'
      : 'This message will be removed for everyone in this channel.'}
    onclose={closeDeleteDialog}
  >
    <blockquote
      class="max-h-40 overflow-y-auto rounded-lg border bg-background px-3 py-2 text-sm"
    >
      <span
        class="block font-medium"
        style:color={pendingDeleteMessage.authorRoleColor}
      >
        {pendingDeleteMessage.authorDisplayName}
      </span>
      {#if pendingDeleteMessage.content}
        <span class="message-markdown">
          {@html renderMessageMarkdown(pendingDeleteMessage.content)}
        </span>
      {:else}
        Attachment
      {/if}
    </blockquote>
    {#if pendingDeleteRequiresReason}
      <label class="mt-4 block space-y-1.5">
        <span class="text-sm font-medium">Reason</span>
        <textarea
          class="field min-h-24"
          bind:value={deleteReason}
          data-testid="message-delete-reason-input"
          maxlength={MAX_MODERATION_REASON_CHARS}
          placeholder="Required moderation reason"
          oninput={() => {
            if (deleteError) deleteError = null
          }}
        ></textarea>
      </label>
    {/if}
    {#if deleteError}
      <p class="mt-2 text-sm text-danger" data-testid="message-delete-error">
        {deleteError}
      </p>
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
        onclick={() => void confirmDeleteMessage()}
        disabled={deleteSubmitting}
      >
        {deleteSubmitting ? 'Deleting...' : 'Delete message'}
      </button>
    {/snippet}
  </Modal>
{/if}
