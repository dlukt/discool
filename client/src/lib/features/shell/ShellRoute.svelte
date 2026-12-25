<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { goto, type RouteResult, replace } from '@mateothegreat/svelte5-router'
import { onMount, tick, untrack } from 'svelte'

import Icon from '$lib/components/Icon.svelte'
import type { IconName } from '$lib/components/icons'
import MediaImage from '$lib/components/MediaImage.svelte'
import ChannelList from '$lib/features/channel/ChannelList.svelte'
import { channelState } from '$lib/features/channel/channelStore.svelte'
import MessageArea from '$lib/features/chat/MessageArea.svelte'
import { messageState } from '$lib/features/chat/messageStore.svelte'
import DMList from '$lib/features/dm/DMList.svelte'
import { dmState } from '$lib/features/dm/dmStore.svelte'
import GuildRail from '$lib/features/guild/GuildRail.svelte'
import GuildSettings from '$lib/features/guild/GuildSettings.svelte'
import { guildState } from '$lib/features/guild/guildStore.svelte'
import InviteModal from '$lib/features/guild/InviteModal.svelte'
import { blockState } from '$lib/features/identity/blockStore.svelte'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import MemberList from '$lib/features/members/MemberList.svelte'
import { presenceState } from '$lib/features/members/presenceStore.svelte'
import VoiceBar from '$lib/features/voice/VoiceBar.svelte'
import VoiceDock from '$lib/features/voice/VoiceDock.svelte'
import VoicePanel from '$lib/features/voice/VoicePanel.svelte'
import { voiceState } from '$lib/features/voice/voiceStore.svelte'
import { toastState } from '$lib/feedback/toastStore.svelte'
import { toUserFacingError } from '$lib/feedback/userFacingError'
import { portal } from '$lib/portal'
import { wsClient } from '$lib/ws/client'
import SettingsNav from './SettingsNav.svelte'
import UserPanel from './UserPanel.svelte'

type ShellMode = 'home' | 'channel' | 'dm' | 'settings' | 'admin'
type ViewportMode = 'mobile' | 'tablet' | 'desktop'
type MobilePanel = 'navigation' | 'messages' | 'members'
type QuickSwitcherSection = 'Channels' | 'DMs' | 'Guilds'
type QuickSwitcherResult = {
  id: string
  section: QuickSwitcherSection
  label: string
  description: string
  path: string
  /** Set for voice channels: picking one joins it. */
  voiceChannel?: { guildSlug: string; channelSlug: string }
  searchTokens: string[]
  recencyOrder: number
  stableKey: string
}
type QuickSwitcherRankedResult = QuickSwitcherResult & {
  matchBucket: 0 | 1 | 2
  score: number
}
type QuickSwitcherResultRow = QuickSwitcherRankedResult & {
  selectionIndex: number
}
type QuickSwitcherResultGroup = {
  section: QuickSwitcherSection
  results: QuickSwitcherResultRow[]
}

type Props = {
  route?: RouteResult
  mode: ShellMode
  isAdmin: boolean
  displayName: string
  showRecoveryNudge: boolean
  onOpenSettings?: () => void | Promise<void>
  onDismissRecoveryNudge?: () => void | Promise<void>
  onLogout?: () => void | Promise<void>
  onRouteResolved?: (path: string) => void
}

let {
  route,
  mode,
  isAdmin,
  displayName,
  showRecoveryNudge,
  onOpenSettings,
  onDismissRecoveryNudge,
  onLogout,
  onRouteResolved,
}: Props = $props()

let shellMode = $derived(mode)
let canAccessAdmin = $derived(isAdmin)
let shellDisplayName = $derived(displayName)
let shellRecoveryNudge = $derived(showRecoveryNudge)

const MEMBERS_VISIBLE_KEY = 'discool-members-visible'

function readMembersVisible(): boolean {
  try {
    return localStorage.getItem(MEMBERS_VISIBLE_KEY) !== 'false'
  } catch {
    return true
  }
}

let viewport = $state<ViewportMode>('desktop')
let tabletMembersVisible = $state(false)
let desktopMembersVisible = $state(readMembersVisible())
let mobilePanel = $state<MobilePanel>('messages')
let mobileVoiceSheetOpen = $state(false)
let mobileVoiceSheetHandleStartY = $state<number | null>(null)
let guildSettingsOpen = $state(false)
let inviteModalOpen = $state(false)
let mainContent = $state<HTMLElement | null>(null)
let lastFocusedPath: string | null = null
let lastFocusedGuild: string | null = null
let quickSwitcherOpen = $state(false)
let quickSwitcherQuery = $state('')
let quickSwitcherOpenedPath = $state<string | null>(null)
let quickSwitcherInput = $state<HTMLInputElement | null>(null)
let quickSwitcherDialog = $state<HTMLDivElement | null>(null)
let quickSwitcherActiveIndex = $state(-1)
let quickSwitcherTriggerElement = $state<HTMLElement | null>(null)
let quickSwitcherHydrating = $state(false)
let quickSwitcherHydrationError = $state<string | null>(null)
let quickSwitcherHydrationRequestId = $state(0)
let wsLifecycle = $state(wsClient.getLifecycleState())
let showReconnectingStatus = $derived(wsLifecycle === 'reconnecting')

const QUICK_SWITCHER_SECTION_ORDER: QuickSwitcherSection[] = [
  'Channels',
  'DMs',
  'Guilds',
]

function viewportFromWidth(width: number): ViewportMode {
  if (width < 768) return 'mobile'
  if (width < 1024) return 'tablet'
  return 'desktop'
}

function syncViewport() {
  if (typeof window === 'undefined') return
  viewport = viewportFromWidth(window.innerWidth)
}

function normalizeQuickSwitcherToken(value: string | null | undefined): string {
  return value?.trim().toLowerCase() ?? ''
}

function scoreFuzzySubsequence(query: string, target: string): number | null {
  if (!query || !target) return null
  let queryIndex = 0
  let firstMatchIndex = -1
  let previousMatchIndex = -1
  let gaps = 0
  for (let targetIndex = 0; targetIndex < target.length; targetIndex += 1) {
    if (target[targetIndex] !== query[queryIndex]) continue
    if (firstMatchIndex < 0) firstMatchIndex = targetIndex
    if (previousMatchIndex >= 0) {
      gaps += targetIndex - previousMatchIndex - 1
    }
    previousMatchIndex = targetIndex
    queryIndex += 1
    if (queryIndex === query.length) break
  }
  if (queryIndex !== query.length) return null
  if (firstMatchIndex < 0 || previousMatchIndex < 0) return null
  const span = previousMatchIndex - firstMatchIndex + 1
  if (span <= 0) return null
  const compactness = query.length / span
  const startBonus = 1 / (firstMatchIndex + 1)
  const gapPenalty = gaps / Math.max(1, target.length)
  return compactness + startBonus - gapPenalty
}

function compareQuickSwitcherRankedResults(
  left: QuickSwitcherRankedResult,
  right: QuickSwitcherRankedResult,
): number {
  if (left.matchBucket !== right.matchBucket) {
    return left.matchBucket - right.matchBucket
  }
  if (left.score !== right.score) {
    return right.score - left.score
  }
  if (left.recencyOrder !== right.recencyOrder) {
    return left.recencyOrder - right.recencyOrder
  }
  return left.stableKey.localeCompare(right.stableKey)
}

function rankQuickSwitcherResult(
  query: string,
  result: QuickSwitcherResult,
): QuickSwitcherRankedResult | null {
  let bestCandidate: { matchBucket: 0 | 1 | 2; score: number } | null = null
  for (const token of result.searchTokens) {
    if (!token) continue
    if (token === query) {
      const candidate = { matchBucket: 0 as const, score: query.length }
      if (
        !bestCandidate ||
        candidate.matchBucket < bestCandidate.matchBucket ||
        (candidate.matchBucket === bestCandidate.matchBucket &&
          candidate.score > bestCandidate.score)
      ) {
        bestCandidate = candidate
      }
      continue
    }
    if (token.startsWith(query)) {
      const candidate = {
        matchBucket: 1 as const,
        score: query.length / Math.max(1, token.length),
      }
      if (
        !bestCandidate ||
        candidate.matchBucket < bestCandidate.matchBucket ||
        (candidate.matchBucket === bestCandidate.matchBucket &&
          candidate.score > bestCandidate.score)
      ) {
        bestCandidate = candidate
      }
      continue
    }
    const fuzzyScore = scoreFuzzySubsequence(query, token)
    if (fuzzyScore === null) continue
    const candidate = { matchBucket: 2 as const, score: fuzzyScore }
    if (
      !bestCandidate ||
      candidate.matchBucket < bestCandidate.matchBucket ||
      (candidate.matchBucket === bestCandidate.matchBucket &&
        candidate.score > bestCandidate.score)
    ) {
      bestCandidate = candidate
    }
  }
  if (!bestCandidate) return null
  return {
    ...result,
    matchBucket: bestCandidate.matchBucket,
    score: bestCandidate.score,
  }
}

function resolveGuildChannelSlug(guild: {
  slug: string
  defaultChannelSlug: string
  lastViewedChannelSlug?: string | null
}): string | null {
  const orderedChannels = channelState.orderedChannelsForGuild(guild.slug)
  return (
    guild.lastViewedChannelSlug ??
    orderedChannels[0]?.slug ??
    guild.defaultChannelSlug ??
    null
  )
}

function resolveChannelType(channel: {
  channelType?: unknown
  kind?: unknown
}): string | null {
  if (typeof channel.channelType === 'string') {
    return channel.channelType.trim().toLowerCase()
  }
  if (typeof channel.kind === 'string') {
    return channel.kind.trim().toLowerCase()
  }
  return null
}

function getQuickSwitcherFocusableElements(): HTMLElement[] {
  if (!quickSwitcherDialog || typeof document === 'undefined') return []
  const focusableSelector =
    'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])'
  return Array.from(
    quickSwitcherDialog.querySelectorAll<HTMLElement>(focusableSelector),
  ).filter((element) => !element.hasAttribute('disabled'))
}

function restoreQuickSwitcherTriggerFocus(): void {
  const trigger = quickSwitcherTriggerElement
  quickSwitcherTriggerElement = null
  if (!trigger || typeof document === 'undefined') return
  void tick().then(() => {
    if (!document.contains(trigger)) return
    trigger.focus()
  })
}

function closeQuickSwitcher(options?: { restoreFocus?: boolean }): void {
  const shouldRestoreFocus = options?.restoreFocus ?? true
  quickSwitcherOpen = false
  quickSwitcherQuery = ''
  quickSwitcherActiveIndex = -1
  quickSwitcherHydrationError = null
  if (shouldRestoreFocus) {
    restoreQuickSwitcherTriggerFocus()
  } else {
    quickSwitcherTriggerElement = null
  }
}

function openQuickSwitcher(): void {
  if (quickSwitcherOpen) return
  if (
    typeof document !== 'undefined' &&
    document.activeElement instanceof HTMLElement
  ) {
    quickSwitcherTriggerElement = document.activeElement
  } else {
    quickSwitcherTriggerElement = null
  }
  quickSwitcherQuery = ''
  quickSwitcherActiveIndex = 0
  quickSwitcherOpen = true
}

async function hydrateQuickSwitcherChannels(): Promise<void> {
  const guildsToHydrate = guildState.guilds.filter(
    (guild) =>
      guild.slug !== activeGuild &&
      channelState.orderedChannelsForGuild(guild.slug).length === 0,
  )
  if (guildsToHydrate.length === 0) return

  const hydrationRequestId = quickSwitcherHydrationRequestId + 1
  quickSwitcherHydrationRequestId = hydrationRequestId
  quickSwitcherHydrating = true
  quickSwitcherHydrationError = null
  try {
    await Promise.all(
      guildsToHydrate.map((guild) => channelState.prefetchChannels(guild.slug)),
    )
  } catch (error) {
    if (quickSwitcherHydrationRequestId !== hydrationRequestId) return
    quickSwitcherHydrationError =
      error instanceof Error
        ? error.message
        : 'Failed to hydrate quick switcher channels'
  } finally {
    if (quickSwitcherHydrationRequestId === hydrationRequestId) {
      quickSwitcherHydrating = false
    }
  }
}

function moveQuickSwitcherSelection(delta: 1 | -1): void {
  const total = quickSwitcherFlatResults.length
  if (total === 0) return
  if (quickSwitcherActiveIndex < 0 || quickSwitcherActiveIndex >= total) {
    quickSwitcherActiveIndex = 0
    return
  }
  quickSwitcherActiveIndex = (quickSwitcherActiveIndex + delta + total) % total
}

function trapQuickSwitcherFocus(event: KeyboardEvent): void {
  if (event.key !== 'Tab') return
  const focusable = getQuickSwitcherFocusableElements()
  if (focusable.length === 0) {
    event.preventDefault()
    quickSwitcherInput?.focus()
    return
  }
  const first = focusable[0]
  const last = focusable[focusable.length - 1]
  const activeElement =
    typeof document !== 'undefined'
      ? (document.activeElement as HTMLElement | null)
      : null

  if (event.shiftKey) {
    if (!activeElement || activeElement === first) {
      event.preventDefault()
      last?.focus()
    }
    return
  }

  if (!activeElement || activeElement === last) {
    event.preventDefault()
    first?.focus()
  }
}

function handleQuickSwitcherKeydown(event: KeyboardEvent): void {
  if (!quickSwitcherOpen) return
  const isInputTarget = event.target === quickSwitcherInput
  if (event.key === 'Escape') {
    event.preventDefault()
    closeQuickSwitcher()
    return
  }
  if (event.key === 'ArrowDown') {
    if (!isInputTarget) return
    event.preventDefault()
    moveQuickSwitcherSelection(1)
    return
  }
  if (event.key === 'ArrowUp') {
    if (!isInputTarget) return
    event.preventDefault()
    moveQuickSwitcherSelection(-1)
    return
  }
  if (event.key === 'Enter') {
    if (!isInputTarget) return
    if (quickSwitcherActiveIndex < 0) return
    const selectedResult = quickSwitcherFlatResults[quickSwitcherActiveIndex]
    if (!selectedResult) return
    event.preventDefault()
    void handleQuickSwitcherPick(selectedResult)
    return
  }
  trapQuickSwitcherFocus(event)
}

async function navigateUnreadChannel(direction: 'up' | 'down'): Promise<void> {
  const unreadSlugs = messageState.unreadChannelSlugsForGuild(activeGuild)
  if (unreadSlugs.length === 0) return
  const currentIndex = unreadSlugs.indexOf(activeChannel)
  let nextIndex = 0
  if (currentIndex >= 0) {
    const delta = direction === 'down' ? 1 : -1
    nextIndex = (currentIndex + delta + unreadSlugs.length) % unreadSlugs.length
  } else {
    nextIndex = direction === 'down' ? 0 : unreadSlugs.length - 1
  }
  const nextChannel = unreadSlugs[nextIndex]
  if (!nextChannel || nextChannel === activeChannel) return
  await goto(`/${activeGuild}/${nextChannel}`)
}

function isEditableShortcutTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tagName = target.tagName.toLowerCase()
  if (tagName === 'input' || tagName === 'textarea') return true
  return target.closest('[contenteditable="true"]') !== null
}

onMount(() => {
  syncViewport()
  void dmState.ensureLoaded().catch(() => {})
  const unsubscribeLifecycle = wsClient.subscribeLifecycle((state) => {
    wsLifecycle = state
  })
  if (typeof window === 'undefined') return undefined
  const handleUnreadHotkey = (event: KeyboardEvent) => {
    if (!event.altKey || !event.shiftKey || event.ctrlKey || event.metaKey)
      return
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      void navigateUnreadChannel('down')
      return
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      void navigateUnreadChannel('up')
    }
  }
  const handleQuickSwitcherHotkey = (event: KeyboardEvent) => {
    if (
      (event.ctrlKey || event.metaKey) &&
      !event.altKey &&
      event.key.toLowerCase() === 'k'
    ) {
      event.preventDefault()
      if (quickSwitcherOpen) {
        closeQuickSwitcher()
        return
      }
      openQuickSwitcher()
    }
  }
  const handleVoiceHotkey = (event: KeyboardEvent) => {
    if (isEditableShortcutTarget(event.target)) return
    if (event.altKey || event.metaKey) return
    if (voiceState.status !== 'connected') return
    const normalizedKey = event.key.toLowerCase()
    if (event.ctrlKey && normalizedKey === 'd') {
      event.preventDefault()
      voiceState.disconnect()
      return
    }
    if (event.ctrlKey || event.shiftKey) return
    if (normalizedKey === 'm') {
      event.preventDefault()
      voiceState.toggleMute()
      return
    }
    if (normalizedKey === 'd') {
      event.preventDefault()
      voiceState.toggleDeafen()
    }
  }
  const handleOpenDmIntent = (
    event: Event & { detail?: { userId?: unknown } },
  ) => {
    const detail = event.detail
    if (!detail || typeof detail.userId !== 'string') return
    if (blockState.isBlocked(detail.userId)) return
    void dmState
      .openOrCreateDm(detail.userId)
      .then((conversation) => goto(`/dm/${conversation.dmSlug}`))
      .catch((error: unknown) => {
        const { message } = toUserFacingError(
          error,
          'Could not open this conversation.',
        )
        toastState.show({ variant: 'error', message })
      })
  }
  const handleOpenMessageHistoryIntent = (
    event: Event & {
      detail?: {
        guildSlug?: unknown
        channelSlug?: unknown
        messageId?: unknown
      }
    },
  ) => {
    const detail = event.detail
    if (
      !detail ||
      typeof detail.guildSlug !== 'string' ||
      typeof detail.channelSlug !== 'string' ||
      typeof detail.messageId !== 'string'
    ) {
      return
    }
    const guildSlug = detail.guildSlug.trim()
    const channelSlug = detail.channelSlug.trim()
    const messageId = detail.messageId.trim()
    if (!guildSlug || !channelSlug || !messageId) return
    messageState.requestChannelMessageJump(guildSlug, channelSlug, messageId)
    void goto(`/${guildSlug}/${channelSlug}`)
  }
  window.addEventListener('resize', syncViewport)
  window.addEventListener('keydown', handleUnreadHotkey)
  window.addEventListener('keydown', handleQuickSwitcherHotkey)
  window.addEventListener('keydown', handleVoiceHotkey)
  window.addEventListener(
    'discool:open-dm-intent',
    handleOpenDmIntent as EventListener,
  )
  window.addEventListener(
    'discool:open-message-history-intent',
    handleOpenMessageHistoryIntent as EventListener,
  )
  return () => {
    unsubscribeLifecycle()
    // Signing out takes the shell, and with it the only way to hang up, away.
    voiceState.disconnect()
    window.removeEventListener('resize', syncViewport)
    window.removeEventListener('keydown', handleUnreadHotkey)
    window.removeEventListener('keydown', handleQuickSwitcherHotkey)
    window.removeEventListener('keydown', handleVoiceHotkey)
    window.removeEventListener(
      'discool:open-dm-intent',
      handleOpenDmIntent as EventListener,
    )
    window.removeEventListener(
      'discool:open-message-history-intent',
      handleOpenMessageHistoryIntent as EventListener,
    )
  }
})

let currentPath = $derived(
  route?.result?.path?.original ??
    (typeof window !== 'undefined' ? window.location.pathname : '/'),
)
let params = $derived(
  (route?.result?.path?.params ?? {}) as Record<string, string | undefined>,
)
// No hardcoded guild/channel fallback: a fresh instance has no guilds, and
// non-channel views (home/settings/dm/admin) have no guild param. Falling back
// to a fake slug (e.g. 'lobby') made every such view 404 while loading. Empty
// keeps the prop types as strings while letting the load guards
// (if (!activeGuild) return) and store guards (if (!guildSlug)) skip the loads.
let activeGuild = $derived(params.guild ?? '')
let activeChannel = $derived(params.channel ?? '')
let activeDm = $derived(params.dm ?? null)
// The call goes on while the route changes, so none of this looks at the route.
let voiceGuild = $derived(voiceState.activeGuildSlug ?? '')
let voiceChannel = $derived(voiceState.activeChannelSlug ?? '')
let voiceGuildName = $derived(guildState.bySlug(voiceGuild)?.name ?? voiceGuild)
let voiceChannelName = $derived(
  channelState
    .orderedChannelsForGuild(voiceGuild)
    .find((channel) => channel.slug === voiceChannel)?.name ?? voiceChannel,
)
let inCall = $derived(voiceState.isInCall())
let showMobileVoiceControls = $derived(viewport === 'mobile' && inCall)
let activeVoiceParticipants = $derived(
  showMobileVoiceControls ? voiceState.activeChannelParticipants() : [],
)
let mobileVoiceQuality = $derived.by(() => {
  if (voiceState.status === 'connected') return 'green'
  if (voiceState.status === 'connecting' || voiceState.status === 'retrying')
    return 'yellow'
  return 'red'
})
let mobileVoiceQualityLabel = $derived.by(() => {
  if (mobileVoiceQuality === 'green') return 'Good'
  if (mobileVoiceQuality === 'yellow') return 'Limited'
  return 'Poor'
})
let activeGuildRecord = $derived(
  shellMode === 'channel' ? guildState.bySlug(activeGuild) : null,
)
let activeChannelRecord = $derived(
  shellMode === 'channel'
    ? (channelState
        .orderedChannelsForGuild(activeGuild)
        .find((channel) => channel.slug === activeChannel) ?? null)
    : null,
)
let activeConversation = $derived(
  dmState.conversations.find((entry) => entry.dmSlug === activeDm) ?? null,
)
let showsMembers = $derived(shellMode === 'channel')
let mobileConversationVisible = $derived(
  mobilePanel === 'messages' || (mobilePanel === 'members' && !showsMembers),
)
let membersVisible = $derived(
  showsMembers &&
    (viewport === 'tablet' ? tabletMembersVisible : desktopMembersVisible),
)
let locationTitle = $derived.by(() => {
  if (shellMode === 'channel') return activeGuildRecord?.name ?? activeGuild
  if (shellMode === 'settings' || shellMode === 'admin') return 'Settings'
  return 'Direct Messages'
})
let header = $derived.by((): { icon: IconName; title: string } => {
  if (shellMode === 'channel') {
    const isVoice =
      activeChannelRecord !== null &&
      resolveChannelType(activeChannelRecord) === 'voice'
    return {
      icon: isVoice ? 'volume' : 'hash',
      title: activeChannelRecord?.name ?? activeChannel,
    }
  }
  if (shellMode === 'dm') {
    return {
      icon: 'at',
      title: activeConversation?.participant.displayName ?? 'Direct message',
    }
  }
  if (shellMode === 'settings') return { icon: 'user', title: 'My account' }
  if (shellMode === 'admin') {
    return { icon: 'shield', title: 'Administration' }
  }
  return { icon: 'chatGroup', title: 'Direct Messages' }
})
let quickQueryNormalized = $derived(
  normalizeQuickSwitcherToken(quickSwitcherQuery),
)
let quickDmResults = $derived.by(() => {
  return dmState.conversations.map((conversation, index) => {
    const displayName =
      conversation.participant.displayName.trim() ||
      conversation.participant.username
    const username = conversation.participant.username.trim()
    return {
      id: `dm:${conversation.dmSlug}`,
      section: 'DMs' as const,
      label: displayName,
      description: `@${username}`,
      path: `/dm/${conversation.dmSlug}`,
      searchTokens: [
        normalizeQuickSwitcherToken(displayName),
        normalizeQuickSwitcherToken(username),
        normalizeQuickSwitcherToken(`@${username}`),
      ],
      recencyOrder: index,
      stableKey: `dm:${username}:${conversation.dmSlug}`,
    }
  })
})
let quickGuildResults = $derived.by(() => {
  const results: QuickSwitcherResult[] = []
  for (const [index, guild] of guildState.guilds.entries()) {
    const channelSlug = resolveGuildChannelSlug(guild)
    if (!channelSlug) continue
    results.push({
      id: `guild:${guild.slug}`,
      section: 'Guilds',
      label: guild.name,
      description: '',
      path: `/${guild.slug}/${channelSlug}`,
      searchTokens: [
        normalizeQuickSwitcherToken(guild.name),
        normalizeQuickSwitcherToken(guild.slug),
      ],
      recencyOrder: guild.slug === activeGuild ? -1 : index * 1_000 + 200,
      stableKey: `guild:${guild.slug}`,
    })
  }
  return results
})
let quickChannelResults = $derived.by(() => {
  const results: QuickSwitcherResult[] = []
  for (const [guildIndex, guild] of guildState.guilds.entries()) {
    const orderedChannels = channelState.orderedChannelsForGuild(guild.slug)
    const baseRecency = guildIndex * 1_000
    const fallbackChannelSlug = resolveGuildChannelSlug(guild)

    if (orderedChannels.length === 0 && fallbackChannelSlug) {
      const label = `#${fallbackChannelSlug}`
      results.push({
        id: `channel:${guild.slug}:${fallbackChannelSlug}`,
        section: 'Channels',
        label,
        description: guild.name,
        path: `/${guild.slug}/${fallbackChannelSlug}`,
        searchTokens: [
          normalizeQuickSwitcherToken(guild.name),
          normalizeQuickSwitcherToken(guild.slug),
          normalizeQuickSwitcherToken(fallbackChannelSlug),
          normalizeQuickSwitcherToken(`${guild.name} ${fallbackChannelSlug}`),
        ],
        recencyOrder:
          guild.slug === activeGuild && fallbackChannelSlug === activeChannel
            ? -3
            : baseRecency + 10,
        stableKey: `channel:${guild.slug}:${fallbackChannelSlug}`,
      })
      continue
    }

    for (const [channelIndex, channel] of orderedChannels.entries()) {
      const channelLabel = channel.name.trim() || channel.slug
      const isActiveChannel =
        guild.slug === activeGuild && channel.slug === activeChannel
      const isLastViewedChannel = channel.slug === guild.lastViewedChannelSlug
      let recencyOrder = baseRecency + channelIndex + 10
      if (isActiveChannel) {
        recencyOrder = -3
      } else if (guild.slug === activeGuild && isLastViewedChannel) {
        recencyOrder = -2
      } else if (guild.slug === activeGuild) {
        recencyOrder = -1 + channelIndex
      } else if (isLastViewedChannel) {
        recencyOrder = baseRecency
      }

      results.push({
        id: `channel:${guild.slug}:${channel.slug}`,
        section: 'Channels',
        label: `#${channelLabel}`,
        description: guild.name,
        path: `/${guild.slug}/${channel.slug}`,
        voiceChannel:
          resolveChannelType(channel) === 'voice'
            ? { guildSlug: guild.slug, channelSlug: channel.slug }
            : undefined,
        searchTokens: [
          normalizeQuickSwitcherToken(channelLabel),
          normalizeQuickSwitcherToken(channel.slug),
          normalizeQuickSwitcherToken(guild.name),
          normalizeQuickSwitcherToken(guild.slug),
          normalizeQuickSwitcherToken(`${guild.name} ${channelLabel}`),
          normalizeQuickSwitcherToken(`${guild.slug} ${channel.slug}`),
        ],
        recencyOrder,
        stableKey: `channel:${guild.slug}:${channel.slug}`,
      })
    }
  }
  return results
})
let quickSwitcherRankedResults = $derived.by(() => {
  const allResults = [
    ...quickChannelResults,
    ...quickDmResults,
    ...quickGuildResults,
  ] as QuickSwitcherResult[]

  if (!quickQueryNormalized) {
    const rankedDefaults = allResults.map((result) => ({
      ...result,
      matchBucket: 2 as const,
      score: 0,
    }))
    rankedDefaults.sort(compareQuickSwitcherRankedResults)
    return rankedDefaults
  }

  const rankedResults = allResults
    .map((result) => rankQuickSwitcherResult(quickQueryNormalized, result))
    .filter((result): result is QuickSwitcherRankedResult => Boolean(result))
  rankedResults.sort(compareQuickSwitcherRankedResults)
  return rankedResults
})
let quickSwitcherGroupedResults = $derived.by(() => {
  const groupedBySection: Record<
    QuickSwitcherSection,
    QuickSwitcherRankedResult[]
  > = {
    Channels: [],
    DMs: [],
    Guilds: [],
  }

  for (const result of quickSwitcherRankedResults) {
    groupedBySection[result.section].push(result)
  }

  const groupedResults: QuickSwitcherResultGroup[] = []
  let selectionIndex = 0
  for (const section of QUICK_SWITCHER_SECTION_ORDER) {
    const sectionResults = groupedBySection[section]
    if (sectionResults.length === 0) continue
    groupedResults.push({
      section,
      results: sectionResults.map((result) => ({
        ...result,
        selectionIndex: selectionIndex++,
      })),
    })
  }

  return groupedResults
})
let quickSwitcherFlatResults = $derived.by(() =>
  quickSwitcherGroupedResults.flatMap((group) => group.results),
)
const MOBILE_VOICE_SHEET_CLOSE_SWIPE_PX = 40

function openMobilePanel(panel: MobilePanel) {
  mobilePanel = panel
}

// Tapping the entry you are already on does not navigate, so nothing would
// bring the conversation back into view.
function handleMobileNavigationClick(event: MouseEvent) {
  const target = event.target
  if (!(target instanceof Element)) return
  if (target.closest('a[aria-current="page"]')) openMobilePanel('messages')
}

function openMobileVoiceSheet() {
  if (!showMobileVoiceControls) return
  mobileVoiceSheetOpen = true
}

function closeMobileVoiceSheet() {
  mobileVoiceSheetOpen = false
  mobileVoiceSheetHandleStartY = null
}

function handleMobileVoiceSheetKeydown(event: KeyboardEvent) {
  if (event.key !== 'Escape') return
  event.preventDefault()
  closeMobileVoiceSheet()
}

function handleMobileVoiceSheetHandlePointerDown(event: PointerEvent) {
  if (event.pointerType === 'mouse') return
  mobileVoiceSheetHandleStartY = event.clientY
}

function handleMobileVoiceSheetHandlePointerCancel() {
  mobileVoiceSheetHandleStartY = null
}

function handleMobileVoiceSheetHandlePointerUp(event: PointerEvent) {
  if (mobileVoiceSheetHandleStartY === null) return
  const swipeDelta = event.clientY - mobileVoiceSheetHandleStartY
  mobileVoiceSheetHandleStartY = null
  if (swipeDelta >= MOBILE_VOICE_SHEET_CLOSE_SWIPE_PX) {
    closeMobileVoiceSheet()
  }
}

function toggleMembers() {
  if (viewport === 'tablet') {
    tabletMembersVisible = !tabletMembersVisible
    return
  }
  desktopMembersVisible = !desktopMembersVisible
  try {
    localStorage.setItem(MEMBERS_VISIBLE_KEY, String(desktopMembersVisible))
  } catch {
    // Remembering the choice is best-effort.
  }
}

async function handleLogout() {
  await onLogout?.()
}

async function handleOpenSettings() {
  await onOpenSettings?.()
}

async function handleDismissRecoveryNudge() {
  await onDismissRecoveryNudge?.()
}

async function handleQuickSwitcherPick(
  result: QuickSwitcherResult,
): Promise<void> {
  closeQuickSwitcher({ restoreFocus: false })
  if (result.voiceChannel) {
    const { guildSlug, channelSlug } = result.voiceChannel
    voiceState.activateVoiceChannel(guildSlug, channelSlug)
  }
  await goto(result.path)
}

function openGuildSettings() {
  guildSettingsOpen = true
}

function openInviteModal() {
  inviteModalOpen = true
}

async function handleCloseGuildSettings() {
  guildSettingsOpen = false
}

async function handleCloseInviteModal() {
  inviteModalOpen = false
}

$effect(() => {
  if (viewport !== 'tablet') tabletMembersVisible = false
})

$effect(() => {
  void activeGuild
  guildSettingsOpen = false
  inviteModalOpen = false
})

$effect(() => {
  if (viewport !== 'mobile') mobilePanel = 'messages'
})

$effect(() => {
  if (showMobileVoiceControls) return
  mobileVoiceSheetOpen = false
})

// Leaves a guild that is no longer accessible.
// replace: its URL leads nowhere, so going back to it would only end up here
// again.
// untrack: navigating reads and writes router state, so tracking it would
// re-run this effect until Svelte gives up.
$effect(() => {
  if (shellMode !== 'channel') return
  if (guildState.loading) return
  if (guildState.bySlug(activeGuild)) return

  const fallbackGuild = guildState.guilds[0]
  if (!fallbackGuild) {
    if (currentPath !== '/') {
      untrack(() => replace('/'))
    }
    return
  }

  const fallbackChannel = resolveGuildChannelSlug(fallbackGuild)
  if (!fallbackChannel) {
    if (currentPath !== '/') {
      untrack(() => replace('/'))
    }
    return
  }

  const fallbackPath = `/${fallbackGuild.slug}/${fallbackChannel}`
  if (currentPath === fallbackPath) return
  untrack(() => replace(fallbackPath))
})

$effect(() => {
  if (shellMode === 'channel') {
    presenceState.setRouting(activeGuild, activeChannel)
    return
  }
  presenceState.clearRouting()
})

$effect(() => {
  void voiceState.initializeParticipantVolumes(
    identityState.session?.user.id ?? null,
  )
})

// Navigation does not end a call, but losing the guild or the channel does.
let lastCallChannel: { guild: string; slug: string; id: string } | null = null
$effect(() => {
  if (!voiceGuild || !voiceChannel) return
  const guildGone =
    guildState.loaded &&
    !guildState.loading &&
    guildState.bySlug(voiceGuild) === null
  if (guildGone) {
    untrack(() => voiceState.disconnect())
    return
  }

  const channels = channelState.cachedChannelsByGuild[voiceGuild]
  if (!channels) return
  const current = channels.find((channel) => channel.slug === voiceChannel)
  if (current) {
    lastCallChannel = { guild: voiceGuild, slug: voiceChannel, id: current.id }
    return
  }

  // Calls go by slug, so a renamed channel has to be joined again.
  const renamedId =
    lastCallChannel?.guild === voiceGuild &&
    lastCallChannel.slug === voiceChannel
      ? lastCallChannel.id
      : null
  const renamed = channels.find((channel) => channel.id === renamedId)
  untrack(() => {
    if (renamed && voiceState.isInCall()) {
      voiceState.activateVoiceChannel(voiceGuild, renamed.slug)
    } else {
      voiceState.disconnect()
    }
  })
})

$effect(() => {
  if (!currentPath || currentPath === lastFocusedPath) return
  const previousGuild = lastFocusedGuild
  lastFocusedPath = currentPath
  lastFocusedGuild = activeGuild
  // Picking a guild (or home) on mobile keeps the channel list open so you can
  // choose from it; picking a channel or DM moves on to the conversation.
  const stillBrowsing =
    mobilePanel === 'navigation' &&
    previousGuild !== null &&
    activeGuild !== previousGuild &&
    shellMode !== 'dm'
  if (!stillBrowsing) mobilePanel = 'messages'
  onRouteResolved?.(currentPath)
  void tick().then(() => {
    // The composer focuses itself; don't pull focus back out of it.
    if (mainContent?.contains(document.activeElement)) return
    mainContent?.focus()
  })
})

$effect(() => {
  if (!quickSwitcherOpen) return
  quickSwitcherActiveIndex = 0
  void tick().then(() => {
    quickSwitcherInput?.focus()
    quickSwitcherInput?.select()
  })
  // untrack: hydrating reads and writes channelState, so tracking it would
  // re-run this effect on every response and never stop fetching.
  untrack(() => void hydrateQuickSwitcherChannels())
})

$effect(() => {
  if (!quickSwitcherOpen) {
    quickSwitcherActiveIndex = -1
    return
  }
  const totalResults = quickSwitcherFlatResults.length
  if (totalResults === 0) {
    quickSwitcherActiveIndex = -1
    return
  }
  if (
    quickSwitcherActiveIndex < 0 ||
    quickSwitcherActiveIndex >= totalResults
  ) {
    quickSwitcherActiveIndex = 0
  }
})

$effect(() => {
  if (!quickSwitcherOpen) {
    quickSwitcherOpenedPath = null
    return
  }
  if (quickSwitcherOpenedPath === null) {
    quickSwitcherOpenedPath = currentPath
    return
  }
  if (currentPath === quickSwitcherOpenedPath) return
  closeQuickSwitcher({ restoreFocus: false })
  quickSwitcherOpenedPath = currentPath
})
</script>

<a
  href="#main-content"
  class="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-popover focus:px-3 focus:py-2 focus:text-sm"
>
  Skip to content
</a>

{#if showReconnectingStatus}
  <div
    class="fixed top-10 left-1/2 z-40 -translate-x-1/2 rounded-full bg-warning px-3 py-1 text-xs font-semibold text-black shadow-lg"
    data-testid="reconnecting-status"
    role="status"
  >
    Reconnecting...
  </div>
{/if}

{#snippet guildRail()}
  <GuildRail
    activeGuild={activeGuild}
    activeChannel={activeChannel}
    mode={shellMode}
  />
{/snippet}

{#snippet sidebar()}
  {#if shellMode === 'channel'}
    <!-- Keyed, like the member list: their dialogs act on the active guild, so
         one left open must not end up pointing at a different guild. -->
    {#key activeGuild}
      <ChannelList
        activeGuild={activeGuild}
        activeChannel={activeChannel}
        onInvitePeople={openInviteModal}
        onOpenGuildSettings={openGuildSettings}
      />
    {/key}
  {:else if shellMode === 'settings' || shellMode === 'admin'}
    <SettingsNav
      active={shellMode}
      isAdmin={canAccessAdmin}
      onLogout={() => void handleLogout()}
    />
  {:else}
    <DMList activeDm={activeDm} onFindConversation={openQuickSwitcher} />
  {/if}
{/snippet}

{#snippet memberList()}
  {#key activeGuild}
    <MemberList activeGuild={activeGuild} />
  {/key}
{/snippet}

{#snippet userPanel()}
  <UserPanel
    displayName={shellDisplayName}
    connection={wsLifecycle}
    onOpenSettings={() => void handleOpenSettings()}
  />
{/snippet}

{#snippet mobileVoiceBar()}
  <VoiceBar
    guildName={voiceGuildName}
    channelName={voiceChannelName}
    connectionState={voiceState.status}
    variant="mobile"
    isMuted={voiceState.isMuted}
    isDeafened={voiceState.isDeafened}
    isParticipantsOpen={mobileVoiceSheetOpen}
    onToggleParticipants={openMobileVoiceSheet}
    onToggleMute={() => voiceState.toggleMute()}
    onDisconnect={() => voiceState.disconnect()}
    onOpenSheet={openMobileVoiceSheet}
  />
{/snippet}

{#snippet messageArea(visible: boolean)}
  <MessageArea
    mode={shellMode}
    activeGuild={activeGuild}
    activeChannel={activeChannel}
    activeDm={activeDm}
    displayName={shellDisplayName}
    isAdmin={canAccessAdmin}
    showRecoveryNudge={shellRecoveryNudge}
    visible={visible}
    onOpenSettings={handleOpenSettings}
    onDismissRecoveryNudge={handleDismissRecoveryNudge}
  />
{/snippet}

{#snippet headerTitle()}
  <Icon name={header.icon} class="size-6 text-muted-foreground" />
  <h1 class="truncate text-base font-semibold text-heading">{header.title}</h1>
{/snippet}

{#snippet mobileTab(panel: MobilePanel, icon: IconName, label: string)}
  <button
    type="button"
    class={`flex min-h-12 flex-col items-center justify-center gap-0.5 rounded-lg text-[11px] font-medium ${
      mobilePanel === panel ? 'text-heading' : 'text-muted-foreground'
    }`}
    aria-pressed={mobilePanel === panel}
    onclick={() => openMobilePanel(panel)}
  >
    <Icon name={icon} />
    {label}
  </button>
{/snippet}

{#if viewport === 'mobile'}
  <div class="flex h-dvh flex-col overflow-hidden bg-background">
    {#if mobilePanel === 'navigation'}
      <div
        class="flex min-h-0 flex-1 bg-rail"
        role="presentation"
        onclick={handleMobileNavigationClick}
      >
        <div class="w-[72px] shrink-0">{@render guildRail()}</div>
        <div class="flex min-w-0 flex-1 flex-col rounded-tl-lg border-t border-l">
          <div class="min-h-0 flex-1">{@render sidebar()}</div>
          <div class="space-y-2 p-2">
            {#if showMobileVoiceControls}
              {@render mobileVoiceBar()}
            {/if}
            {@render userPanel()}
          </div>
        </div>
      </div>
    {:else}
      <header class="flex h-12 shrink-0 items-center gap-2 border-b px-4">
        {@render headerTitle()}
      </header>
    {/if}

    <main
      id="main-content"
      tabindex="-1"
      bind:this={mainContent}
      hidden={mobilePanel === 'navigation'}
      class="flex min-h-0 flex-1 flex-col overflow-hidden outline-none"
    >
      {#if showMobileVoiceControls && mobilePanel !== 'navigation'}
        <div
          class="border-b px-2 pt-[calc(env(safe-area-inset-top,0px)+0.5rem)] pb-2"
          data-testid="mobile-voice-bar-container"
        >
          {@render mobileVoiceBar()}
        </div>
      {/if}

      <div class="min-h-0 flex-1 overflow-hidden">
        {#if mobilePanel === 'members' && showsMembers}
          {@render memberList()}
        {/if}
        <!-- Hidden rather than removed, to keep drafts and running uploads. -->
        <div class="h-full" hidden={!mobileConversationVisible}>
          {@render messageArea(mobileConversationVisible)}
        </div>
      </div>
    </main>

    <nav
      class={`grid gap-1 border-t bg-rail px-2 pb-[env(safe-area-inset-bottom,0px)] ${
        showsMembers ? 'grid-cols-3' : 'grid-cols-2'
      }`}
      aria-label="Mobile shell navigation"
    >
      {@render mobileTab('navigation', 'chatGroup', 'Channels')}
      {@render mobileTab('messages', 'chat', 'Messages')}
      {#if showsMembers}
        {@render mobileTab('members', 'members', 'Members')}
      {/if}
    </nav>

    {#if showMobileVoiceControls && mobileVoiceSheetOpen}
      <div
        class="fixed inset-0 z-30 bg-black/60"
        data-testid="mobile-voice-sheet-backdrop"
        role="presentation"
        onpointerdown={closeMobileVoiceSheet}
      ></div>
      <div
        class="fixed inset-x-0 bottom-0 z-40 max-h-[85dvh] overflow-hidden rounded-t-2xl border-t bg-popover shadow-2xl"
        role="dialog"
        tabindex="-1"
        aria-modal="true"
        aria-label="Mobile voice controls"
        data-testid="mobile-voice-sheet"
        onkeydown={handleMobileVoiceSheetKeydown}
      >
        <div class="space-y-4 px-4 pt-1 pb-[calc(env(safe-area-inset-bottom,0px)+1rem)]">
          <button
            type="button"
            class="mx-auto flex h-8 w-24 touch-none items-center justify-center"
            aria-label="Swipe down to close voice controls"
            data-testid="mobile-voice-sheet-handle"
            onpointerdown={handleMobileVoiceSheetHandlePointerDown}
            onpointerup={handleMobileVoiceSheetHandlePointerUp}
            onpointercancel={handleMobileVoiceSheetHandlePointerCancel}
          >
            <span class="block h-1 w-10 rounded-full bg-white/25"></span>
          </button>

          <div class="flex items-center gap-2">
            <Icon name="volume" class="size-5 text-muted-foreground" />
            <p class="min-w-0 flex-1 truncate font-semibold text-heading">
              {voiceChannelName}
            </p>
            <span
              class={`size-2.5 rounded-full ${mobileVoiceQuality === 'green' ? 'bg-positive' : mobileVoiceQuality === 'yellow' ? 'bg-warning' : 'bg-destructive'}`}
              data-testid="mobile-voice-sheet-quality-dot"
              data-quality={mobileVoiceQuality}
            ></span>
            <span
              class="text-xs text-muted-foreground"
              data-testid="mobile-voice-sheet-quality-label"
            >
              {mobileVoiceQualityLabel}
            </span>
            <button
              type="button"
              class="icon-btn"
              aria-label="Close voice controls"
              data-testid="mobile-voice-sheet-close"
              onclick={closeMobileVoiceSheet}
            >
              <Icon name="close" />
            </button>
          </div>

          {#if voiceState.statusMessage}
            <p
              class="notice notice-error"
              data-testid="mobile-voice-sheet-status"
              aria-live={voiceState.status === 'failed' ? 'assertive' : 'polite'}
            >
              {voiceState.statusMessage}
            </p>
          {/if}

          <div class="flex items-center justify-center gap-4">
            <button
              type="button"
              class={`inline-flex size-14 items-center justify-center rounded-full ${voiceState.isMuted ? 'bg-destructive/25 text-danger' : 'bg-muted text-heading'}`}
              aria-label={voiceState.isMuted ? 'Unmute microphone' : 'Mute microphone'}
              data-testid="mobile-voice-sheet-mute"
              onclick={() => voiceState.toggleMute()}
            >
              <Icon name={voiceState.isMuted ? 'micOff' : 'mic'} class="size-7" />
            </button>
            <button
              type="button"
              class={`inline-flex size-14 items-center justify-center rounded-full ${voiceState.isDeafened ? 'bg-destructive/25 text-danger' : 'bg-muted text-heading'}`}
              aria-label={voiceState.isDeafened ? 'Undeafen audio' : 'Deafen audio'}
              data-testid="mobile-voice-sheet-deafen"
              onclick={() => voiceState.toggleDeafen()}
            >
              <Icon name={voiceState.isDeafened ? 'headphonesOff' : 'headphones'} class="size-7" />
            </button>
            <button
              type="button"
              class="inline-flex size-14 items-center justify-center rounded-full bg-destructive text-white"
              aria-label="Disconnect from voice channel"
              data-testid="mobile-voice-sheet-disconnect"
              onclick={() => voiceState.disconnect()}
            >
              <Icon name="phoneHangup" class="size-7" />
            </button>
          </div>

          <VoicePanel
            channelName={voiceChannelName}
            participants={activeVoiceParticipants}
            variant="mobile-sheet"
            onParticipantVolumeChange={(participantUserId, volumePercent) => {
              voiceState.setParticipantVolume(participantUserId, volumePercent)
            }}
          />
        </div>
      </div>
    {/if}
  </div>
{:else}
  <div class="flex h-dvh flex-col overflow-hidden bg-rail">
    <div
      class="flex h-8 shrink-0 items-center justify-center gap-2 px-4 text-sm font-medium"
      data-testid="title-bar"
    >
      {#if activeGuildRecord?.iconUrl}
        <MediaImage
          src={activeGuildRecord.iconUrl}
          alt=""
          class="size-4 rounded-sm object-cover"
        />
      {/if}
      <span class="truncate">{locationTitle}</span>
    </div>

    <div class="flex min-h-0 flex-1">
      <div class="flex w-[312px] shrink-0 flex-col xl:w-[372px]">
        <div class="flex min-h-0 flex-1">
          <div class="w-[72px] shrink-0">{@render guildRail()}</div>
          <div class="min-w-0 flex-1 rounded-tl-lg border-t border-l">
            {@render sidebar()}
          </div>
        </div>
        <div class="space-y-2 p-2">
          {#if inCall}
            <VoiceDock
              guildSlug={voiceGuild}
              channelSlug={voiceChannel}
              guildName={voiceGuildName}
              channelName={voiceChannelName}
            />
          {/if}
          {@render userPanel()}
        </div>
      </div>

      <div class="relative flex min-w-0 flex-1 flex-col border-t border-l bg-background">
        <header class="flex h-12 shrink-0 items-center gap-2 border-b px-4">
          {@render headerTitle()}
          <div class="ml-auto flex items-center gap-2 pl-4">
            {#if showsMembers}
              <button
                type="button"
                class={`icon-btn ${membersVisible ? 'text-heading' : ''}`}
                onclick={toggleMembers}
                aria-label="Toggle members"
                aria-pressed={membersVisible}
                title={membersVisible ? 'Hide member list' : 'Show member list'}
              >
                <Icon name="members" class="size-6" />
              </button>
            {/if}
            <button
              type="button"
              class="flex h-8 w-44 items-center gap-2 rounded-lg border bg-well px-2 text-left text-sm text-muted-foreground hover:text-foreground lg:w-60"
              onclick={openQuickSwitcher}
              aria-label="Find a channel, conversation or guild"
              aria-keyshortcuts="Control+K"
            >
              <span class="min-w-0 flex-1 truncate">Jump to…</span>
              <kbd class="font-sans text-xs">Ctrl K</kbd>
              <Icon name="search" class="size-4" />
            </button>
          </div>
        </header>

        <div class="flex min-h-0 flex-1">
          <main
            id="main-content"
            tabindex="-1"
            bind:this={mainContent}
            class="min-w-0 flex-1 overflow-hidden outline-none"
          >
            {@render messageArea(true)}
          </main>

          {#if membersVisible && viewport === 'desktop'}
            <aside class="w-[240px] shrink-0 border-l">
              {@render memberList()}
            </aside>
          {:else if membersVisible}
            <aside
              class="absolute top-12 right-0 bottom-0 z-10 w-[240px] border-l bg-background shadow-2xl"
              data-testid="tablet-member-list"
            >
              {@render memberList()}
            </aside>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}

{#if quickSwitcherOpen}
  <div
    {@attach portal}
    class="fixed inset-0 z-50 flex items-start justify-center bg-black/70 px-4 pt-[18vh]"
    role="presentation"
    data-testid="quick-switcher-overlay"
    onpointerdown={(event) => {
      if (event.target === event.currentTarget) closeQuickSwitcher()
    }}
  >
    <div
      bind:this={quickSwitcherDialog}
      class="w-full max-w-xl rounded-xl border bg-popover p-4 shadow-2xl"
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-labelledby="quick-switcher-title"
      data-testid="quick-switcher"
      onkeydown={handleQuickSwitcherKeydown}
    >
      <h2 id="quick-switcher-title" class="sr-only">Quick switcher</h2>
      <div class="flex items-center gap-2">
        <input
          bind:this={quickSwitcherInput}
          type="text"
          class="field h-12 text-lg"
          placeholder="Where would you like to go?"
          bind:value={quickSwitcherQuery}
          role="combobox"
          aria-label="Search channels, conversations and guilds"
          aria-expanded="true"
          aria-controls="quick-switcher-results"
          aria-activedescendant={
            quickSwitcherActiveIndex >= 0
              ? `quick-switcher-option-${quickSwitcherActiveIndex}`
              : undefined
          }
          data-testid="quick-switcher-input"
        />
        <button
          type="button"
          class="icon-btn"
          aria-label="Close"
          onclick={() => closeQuickSwitcher()}
        >
          <Icon name="close" />
        </button>
      </div>
      <ul
        id="quick-switcher-results"
        class="mt-2 max-h-80 overflow-y-auto"
        role="listbox"
        aria-label="Quick switcher results"
        data-testid="quick-switcher-results"
      >
        {#if quickSwitcherGroupedResults.length === 0}
          <li class="px-2 py-6 text-center text-sm text-muted-foreground">
            No matches
          </li>
        {:else}
          {#each quickSwitcherGroupedResults as group (group.section)}
            <li
              role="presentation"
              class="px-2 pt-3 pb-1 text-xs font-semibold text-muted-foreground"
            >
              {group.section}
            </li>
            {#each group.results as result (result.id)}
              <li role="presentation">
                <button
                  id={`quick-switcher-option-${result.selectionIndex}`}
                  type="button"
                  role="option"
                  aria-selected={quickSwitcherActiveIndex === result.selectionIndex}
                  class={`flex h-9 w-full items-center gap-3 rounded-lg px-2 text-left text-base ${
                    quickSwitcherActiveIndex === result.selectionIndex
                      ? 'bg-white/10 text-heading'
                      : ''
                  }`}
                  onclick={() => void handleQuickSwitcherPick(result)}
                  onmousemove={() => {
                    quickSwitcherActiveIndex = result.selectionIndex
                  }}
                  onfocus={() => {
                    quickSwitcherActiveIndex = result.selectionIndex
                  }}
                  data-testid={`quick-switcher-result-${result.id}`}
                >
                  <span class="min-w-0 shrink truncate">{result.label}</span>
                  <span class="ml-auto truncate text-xs text-muted-foreground">
                    {result.description}
                  </span>
                </button>
              </li>
            {/each}
          {/each}
        {/if}
      </ul>
      {#if quickSwitcherHydrating}
        <p class="mt-2 px-2 text-xs text-muted-foreground">Loading channels…</p>
      {:else if quickSwitcherHydrationError}
        <p class="mt-2 px-2 text-xs text-danger">
          {quickSwitcherHydrationError}
        </p>
      {/if}
    </div>
  </div>
{/if}

<GuildSettings
  open={guildSettingsOpen}
  guildSlug={activeGuild}
  activeChannel={activeChannel}
  onClose={handleCloseGuildSettings}
/>
<InviteModal
  open={inviteModalOpen}
  guildSlug={activeGuild}
  onClose={handleCloseInviteModal}
/>
