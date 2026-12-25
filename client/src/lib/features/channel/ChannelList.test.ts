import { fireEvent, render, waitFor, within } from '@testing-library/svelte'
import { flushSync } from 'svelte'
import { SvelteMap } from 'svelte/reactivity'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const {
  replace,
  guildState,
  channelState,
  identityState,
  voiceState,
  setVoiceParticipants,
  clearVoiceParticipants,
} = vi.hoisted(() => {
  const replace = vi.fn()
  const voiceParticipantsByChannel = new Map<
    string,
    Array<{
      userId: string
      username: string
      displayName: string | null
      avatarColor: string | null
      avatarUrl?: string | null
      isMuted: boolean
      isDeafened: boolean
      isSpeaking: boolean
    }>
  >()
  const guildState = {
    loadGuilds: vi.fn(),
    bySlug: vi.fn(),
    loadMembers: vi.fn(),
    memberRoleDataForGuild: vi.fn(),
  }
  const channelState = {
    activeGuild: null as string | null,
    channels: [] as Array<{
      id: string
      slug: string
      name: string
      channelType: 'text' | 'voice'
      position: number
      isDefault: boolean
      hasUnreadActivity?: boolean
      categorySlug?: string | null
      createdAt: string
    }>,
    categories: [] as Array<{
      id: string
      slug: string
      name: string
      position: number
      collapsed: boolean
      createdAt: string
    }>,
    loading: false,
    loadChannels: vi.fn(),
    createChannel: vi.fn(),
    createCategory: vi.fn(),
    updateChannel: vi.fn(),
    updateCategory: vi.fn(),
    deleteChannel: vi.fn(),
    deleteCategory: vi.fn(),
    reorderChannels: vi.fn(),
    reorderCategories: vi.fn(),
    setCategoryCollapsed: vi.fn(),
    moveChannel: vi.fn(),
    loadChannelPermissionOverrides: vi.fn(),
    upsertChannelPermissionOverride: vi.fn(),
    deleteChannelPermissionOverride: vi.fn(),
  }
  const identityState = {
    session: {
      user: {
        id: 'user-owner',
      },
    },
  }

  const voiceState = {
    activateVoiceChannel: vi.fn(),
    participantsForChannel: vi.fn((guildSlug: string, channelSlug: string) => {
      return (
        voiceParticipantsByChannel.get(`${guildSlug}:${channelSlug}`) ?? []
      ).map((participant) => ({ ...participant }))
    }),
    participantCountForChannel: vi.fn(
      (guildSlug: string, channelSlug: string) =>
        voiceParticipantsByChannel.get(`${guildSlug}:${channelSlug}`)?.length ??
        0,
    ),
  }

  return {
    replace,
    guildState,
    channelState,
    identityState,
    voiceState,
    setVoiceParticipants: (
      guildSlug: string,
      channelSlug: string,
      participants: Array<{
        userId: string
        username: string
        displayName: string | null
        avatarColor: string | null
        avatarUrl?: string | null
        isMuted: boolean
        isDeafened: boolean
        isSpeaking: boolean
      }>,
    ) => {
      voiceParticipantsByChannel.set(
        `${guildSlug}:${channelSlug}`,
        participants.map((participant) => ({ ...participant })),
      )
    },
    clearVoiceParticipants: () => {
      voiceParticipantsByChannel.clear()
    },
  }
})

vi.mock('@mateothegreat/svelte5-router', () => ({
  replace,
  route: () => undefined,
}))

vi.mock('$lib/features/guild/guildStore.svelte', () => ({
  guildState,
}))

vi.mock('$lib/features/identity/identityStore.svelte', () => ({
  identityState,
}))

vi.mock('$lib/features/voice/voiceStore.svelte', () => ({
  voiceState,
}))

vi.mock('./channelStore.svelte', () => ({
  channelState,
}))

import ChannelList from './ChannelList.svelte'

describe('ChannelList', () => {
  beforeEach(() => {
    voiceState.activateVoiceChannel.mockClear()
    vi.clearAllMocks()
    clearVoiceParticipants()
    voiceState.participantsForChannel.mockClear()
    voiceState.participantCountForChannel.mockClear()

    guildState.loadGuilds.mockResolvedValue([])
    guildState.bySlug.mockReturnValue({
      id: 'guild-1',
      slug: 'lobby',
      name: 'Lobby',
      defaultChannelSlug: 'general',
      isOwner: true,
      createdAt: '2026-02-28T00:00:00.000Z',
    })
    const memberRoleData = {
      members: [
        {
          userId: 'user-owner',
          username: 'owner',
          displayName: 'Owner',
          avatarColor: '#99aab5',
          presenceStatus: 'online',
          highestRoleColor: '#99aab5',
          roleIds: [],
          isOwner: true,
          canAssignRoles: false,
        },
      ],
      roles: [
        {
          id: 'role-everyone',
          name: '@everyone',
          color: '#99aab5',
          position: 2_147_483_647,
          permissionsBitflag: 5633,
          isDefault: true,
          isSystem: true,
          canEdit: false,
          canDelete: false,
          createdAt: '2026-02-28T00:00:00.000Z',
        },
      ],
      assignableRoleIds: [] as string[],
      canManageRoles: false,
    }
    guildState.memberRoleDataForGuild.mockReturnValue(memberRoleData)
    guildState.loadMembers.mockResolvedValue(memberRoleData)
    identityState.session = {
      user: {
        id: 'user-owner',
      },
    }

    channelState.activeGuild = 'lobby'
    channelState.loading = false
    channelState.channels = [
      {
        id: 'channel-general',
        slug: 'general',
        name: 'general',
        channelType: 'text',
        position: 0,
        isDefault: true,
        categorySlug: null,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
      {
        id: 'channel-voice',
        slug: 'team-voice',
        name: 'Team Voice',
        channelType: 'voice',
        position: 1,
        isDefault: false,
        categorySlug: null,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
    ]
    channelState.categories = []

    channelState.loadChannels.mockImplementation(async (guildSlug: string) => {
      channelState.activeGuild = guildSlug
      return channelState.channels
    })

    channelState.createChannel.mockImplementation(
      async (
        _guildSlug: string,
        input: { name: string; channelType: 'text' | 'voice' },
      ) => {
        const created = {
          id: 'channel-created',
          slug:
            input.channelType === 'voice'
              ? 'created-voice'
              : input.name.toLowerCase().replaceAll(' ', '-'),
          name: input.name,
          channelType: input.channelType,
          position: channelState.channels.length,
          isDefault: false,
          createdAt: '2026-02-28T00:00:00.000Z',
        }
        channelState.channels = [...channelState.channels, created]
        return created
      },
    )
    channelState.createCategory.mockResolvedValue({
      id: 'category-created',
      slug: 'ops',
      name: 'Ops',
      position: 0,
      collapsed: false,
      createdAt: '2026-02-28T00:00:00.000Z',
    })

    channelState.updateChannel.mockImplementation(
      async (
        _guildSlug: string,
        _channelSlug: string,
        input: { name: string },
      ) => ({
        id: 'channel-general',
        slug: 'general-chat',
        name: input.name,
        channelType: 'text' as const,
        position: 0,
        isDefault: true,
        createdAt: '2026-02-28T00:00:00.000Z',
      }),
    )
    channelState.updateCategory.mockResolvedValue({
      id: 'category-updated',
      slug: 'operations',
      name: 'Operations',
      position: 0,
      collapsed: false,
      createdAt: '2026-02-28T00:00:00.000Z',
    })

    channelState.deleteChannel.mockResolvedValue({
      deletedSlug: 'team-voice',
      fallbackChannelSlug: 'general',
    })
    channelState.deleteCategory.mockResolvedValue({
      deletedSlug: 'ops',
      reassignedChannelCount: 1,
    })

    channelState.reorderChannels.mockImplementation(
      async (_guildSlug: string, channelSlugs: string[]) => {
        const bySlug = new Map(
          channelState.channels.map((item) => [item.slug, item]),
        )
        channelState.channels = channelSlugs
          .map((slug, index) => {
            const channel = bySlug.get(slug)
            if (!channel) return null
            return { ...channel, position: index }
          })
          .filter((channel) => channel !== null)
        return channelState.channels
      },
    )
    channelState.reorderCategories.mockResolvedValue(channelState.categories)

    channelState.setCategoryCollapsed.mockResolvedValue(undefined)
    channelState.moveChannel.mockImplementation(
      async (
        _guildSlug: string,
        channelSlug: string,
        categorySlug: string | null,
        position: number,
      ) => {
        const current = channelState.channels.find(
          (channel) => channel.slug === channelSlug,
        )
        if (!current) return channelState.channels
        const remaining = channelState.channels.filter(
          (channel) => channel.slug !== channelSlug,
        )
        const bucket = remaining
          .filter((channel) => (channel.categorySlug ?? null) === categorySlug)
          .sort((a, b) => a.position - b.position)
        const nextBucket = [...bucket]
        nextBucket.splice(position, 0, {
          ...current,
          categorySlug,
        })
        const bySlug = new Map(
          remaining.map((channel) => [channel.slug, channel]),
        )
        const ordered = [
          ...nextBucket,
          ...remaining.filter(
            (channel) => !nextBucket.some((item) => item.slug === channel.slug),
          ),
        ]
        channelState.channels = ordered.map((channel, index) => ({
          ...((bySlug.get(channel.slug) ??
            channel) as (typeof channelState.channels)[number]),
          categorySlug:
            channel.slug === channelSlug
              ? categorySlug
              : (bySlug.get(channel.slug)?.categorySlug ?? null),
          position: index,
        }))
        return channelState.channels
      },
    )

    channelState.loadChannelPermissionOverrides.mockResolvedValue({
      roles: [
        {
          id: 'role-manager',
          name: 'Channel Manager',
          color: '#3366ff',
          position: 0,
          isDefault: false,
          isSystem: false,
        },
        {
          id: 'role-everyone',
          name: '@everyone',
          color: '#99aab5',
          position: 1,
          isDefault: true,
          isSystem: true,
        },
      ],
      overrides: [],
    })
    channelState.upsertChannelPermissionOverride.mockResolvedValue({
      roleId: 'role-manager',
      allowBitflag: 4096,
      denyBitflag: 0,
    })
    channelState.deleteChannelPermissionOverride.mockResolvedValue({
      roleId: 'role-manager',
      removed: true,
    })
  })

  it('opens create dialog and validates required channel name on blur', async () => {
    const { getByLabelText, getByRole, findByText } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.click(getByRole('button', { name: /^Guild menu for/ }))
    await fireEvent.click(getByRole('menuitem', { name: 'Create channel' }))
    const nameInput = getByLabelText('Channel name')
    await fireEvent.input(nameInput, { target: { value: '   ' } })
    await fireEvent.blur(nameInput)

    expect(await findByText('Channel name is required.')).toBeInTheDocument()
  })

  it('creates a voice channel with type selector + form submit', async () => {
    const { getByRole } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.click(getByRole('button', { name: /^Guild menu for/ }))
    await fireEvent.click(getByRole('menuitem', { name: 'Create channel' }))
    const dialog = getByRole('dialog', { name: 'Create channel' })

    await fireEvent.input(within(dialog).getByLabelText('Channel name'), {
      target: { value: 'Created Voice' },
    })
    await fireEvent.change(within(dialog).getByLabelText('Channel type'), {
      target: { value: 'voice' },
    })
    await fireEvent.submit(within(dialog).getByTestId('create-channel-form'))

    await waitFor(() => {
      expect(channelState.createChannel).toHaveBeenCalledWith('lobby', {
        name: 'Created Voice',
        channelType: 'voice',
        categorySlug: null,
      })
    })
  })

  it('renders # for text channels and speaker icon for voice channels', () => {
    const { getByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    expect(getByTestId('channel-icon-general')).toHaveAttribute(
      'data-icon',
      'hash',
    )
    expect(getByTestId('channel-icon-team-voice')).toHaveAttribute(
      'data-icon',
      'volume',
    )
  })

  it('joins a voice channel on click, not by having it open', async () => {
    const { getByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'team-voice',
    })
    await fireEvent.click(getByTestId('channel-link-general'))
    expect(voiceState.activateVoiceChannel).not.toHaveBeenCalled()

    // Opens a new tab, which must not affect the call in this one.
    await fireEvent.click(getByTestId('channel-link-team-voice'), {
      ctrlKey: true,
    })
    expect(voiceState.activateVoiceChannel).not.toHaveBeenCalled()

    await fireEvent.click(getByTestId('channel-link-team-voice'))
    expect(voiceState.activateVoiceChannel).toHaveBeenCalledTimes(1)
    expect(voiceState.activateVoiceChannel).toHaveBeenCalledWith(
      'lobby',
      'team-voice',
    )
  })

  it('renders voice participant avatars, overflow chip, count, and occupancy aria text', () => {
    setVoiceParticipants('lobby', 'team-voice', [
      {
        userId: 'user-a',
        username: 'alice',
        displayName: 'Alice',
        avatarColor: '#3366ff',
        avatarUrl: 'https://cdn.test/alice.png',
        isMuted: false,
        isDeafened: false,
        isSpeaking: false,
      },
      {
        userId: 'user-b',
        username: 'bob',
        displayName: 'Bob',
        avatarColor: '#ff6633',
        isMuted: false,
        isDeafened: false,
        isSpeaking: false,
      },
      {
        userId: 'user-c',
        username: 'carol',
        displayName: 'Carol',
        avatarColor: '#33aa66',
        isMuted: false,
        isDeafened: false,
        isSpeaking: false,
      },
      {
        userId: 'user-d',
        username: 'dave',
        displayName: 'Dave',
        avatarColor: '#8899aa',
        isMuted: false,
        isDeafened: false,
        isSpeaking: false,
      },
    ])

    const { getByTestId, getAllByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    expect(
      getByTestId('channel-link-team-voice').getAttribute('aria-label'),
    ).toContain('4 users in voice channel Team Voice')
    expect(getByTestId('channel-voice-occupancy-team-voice')).toHaveTextContent(
      '4 users in voice channel Team Voice',
    )
    expect(getByTestId('channel-voice-count-team-voice')).toHaveTextContent('4')
    expect(getByTestId('channel-voice-overflow-team-voice')).toHaveTextContent(
      '+1',
    )
    expect(getAllByTestId(/^channel-voice-avatar-team-voice-/)).toHaveLength(3)
    expect(
      getByTestId('channel-voice-avatar-team-voice-user-a').querySelector(
        'img',
      ),
    ).toHaveAttribute('src', 'https://cdn.test/alice.png')
    expect(
      getByTestId('channel-voice-avatar-team-voice-user-b'),
    ).toHaveTextContent('B')
  })

  it('renders unread channel emphasis and unread dot', () => {
    channelState.channels = channelState.channels.map((channel) =>
      channel.slug === 'team-voice'
        ? { ...channel, hasUnreadActivity: true }
        : channel,
    )

    const { getByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    expect(getByTestId('channel-link-team-voice')).toHaveAttribute(
      'data-has-unread-activity',
      'true',
    )
    expect(getByTestId('channel-link-team-voice')).toHaveAttribute(
      'aria-label',
      expect.stringContaining('Unread. Open channel Team Voice'),
    )
    expect(getByTestId('channel-unread-dot-team-voice')).toBeInTheDocument()
  })

  it('handles context menu rename and delete flows with warning copy', async () => {
    const { getByLabelText, getByRole, findByText } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.click(getByLabelText('Open channel actions for general'))
    await fireEvent.click(getByRole('menuitem', { name: 'Edit channel' }))

    const editDialog = getByRole('dialog', { name: 'Edit channel' })
    await fireEvent.input(within(editDialog).getByLabelText('Channel name'), {
      target: { value: 'General Chat' },
    })
    await fireEvent.submit(
      within(editDialog).getByTestId('rename-channel-form'),
    )

    await waitFor(() => {
      expect(channelState.updateChannel).toHaveBeenCalledWith(
        'lobby',
        'general',
        {
          name: 'General Chat',
        },
      )
    })
    await fireEvent.click(getByLabelText('Open channel actions for Team Voice'))
    await fireEvent.click(getByRole('menuitem', { name: 'Delete channel' }))

    const deleteDialog = getByRole('dialog', { name: 'Delete channel' })
    expect(
      await findByText(
        'This will permanently delete all messages in this channel',
      ),
    ).toBeInTheDocument()

    await fireEvent.click(
      within(deleteDialog).getByRole('button', { name: 'Delete channel' }),
    )

    await waitFor(() => {
      expect(channelState.deleteChannel).toHaveBeenCalledWith(
        'lobby',
        'team-voice',
      )
    })
  })

  describe('when the open channel is no longer in the list', () => {
    // The mocked store and router are not reactive, but the real ones are.
    const reactive = new SvelteMap<string, unknown>()

    beforeEach(() => {
      const initial = channelState.channels
      reactive.set('channels', initial)
      Object.defineProperty(channelState, 'channels', {
        configurable: true,
        enumerable: true,
        get: () => reactive.get('channels'),
        set: (next) => reactive.set('channels', next),
      })
      replace.mockImplementation(() => {
        const count = (reactive.get('navigations') as number | undefined) ?? 0
        reactive.set('navigations', count + 1)
      })
      return () => {
        replace.mockReset()
        Object.defineProperty(channelState, 'channels', {
          configurable: true,
          enumerable: true,
          writable: true,
          value: initial,
        })
      }
    })

    function renameChannel(slug: string, nextSlug: string) {
      channelState.channels = channelState.channels.map((channel) =>
        channel.slug === slug ? { ...channel, slug: nextSlug } : channel,
      )
      flushSync()
    }

    function deleteChannel(slug: string) {
      channelState.channels = channelState.channels.filter(
        (channel) => channel.slug !== slug,
      )
      flushSync()
    }

    it('goes straight to the new slug of a renamed channel, once', () => {
      render(ChannelList, { activeGuild: 'lobby', activeChannel: 'team-voice' })
      flushSync()

      renameChannel('team-voice', 'lounge')

      expect(replace.mock.calls).toEqual([['/lobby/lounge']])
    })

    it('stays put when another channel is renamed', () => {
      render(ChannelList, { activeGuild: 'lobby', activeChannel: 'general' })
      flushSync()

      renameChannel('team-voice', 'lounge')

      expect(replace).not.toHaveBeenCalled()
    })

    it('opens the default channel once when the channel is deleted', () => {
      render(ChannelList, { activeGuild: 'lobby', activeChannel: 'team-voice' })
      flushSync()

      deleteChannel('team-voice')

      expect(replace.mock.calls).toEqual([['/lobby/general']])
    })

    it('opens the first channel when the default one is deleted', () => {
      render(ChannelList, { activeGuild: 'lobby', activeChannel: 'general' })
      flushSync()

      deleteChannel('general')

      expect(replace.mock.calls).toEqual([['/lobby/team-voice']])
    })

    it('opens the default channel for a slug that never existed', () => {
      render(ChannelList, { activeGuild: 'lobby', activeChannel: 'nope' })
      flushSync()

      expect(replace.mock.calls).toEqual([['/lobby/general']])
    })
  })

  it('supports non-pointer reorder via move actions', async () => {
    const { getByLabelText, getByRole } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.click(getByLabelText('Open channel actions for general'))
    await fireEvent.click(getByRole('menuitem', { name: 'Move down' }))

    await waitFor(() => {
      expect(channelState.moveChannel).toHaveBeenCalledWith(
        'lobby',
        'general',
        null,
        1,
      )
    })
  })

  it('allows MANAGE_CHANNELS members to access channel actions', async () => {
    guildState.bySlug.mockReturnValue({
      id: 'guild-1',
      slug: 'lobby',
      name: 'Lobby',
      defaultChannelSlug: 'general',
      isOwner: false,
      createdAt: '2026-02-28T00:00:00.000Z',
    })
    const memberRoleData = {
      members: [
        {
          userId: 'user-manager',
          username: 'manager',
          displayName: 'Manager',
          avatarColor: '#3366ff',
          presenceStatus: 'online',
          highestRoleColor: '#3366ff',
          roleIds: ['role-manager'],
          isOwner: false,
          canAssignRoles: false,
        },
      ],
      roles: [
        {
          id: 'role-manager',
          name: 'Channel Manager',
          color: '#3366ff',
          position: 1,
          permissionsBitflag: 2,
          isDefault: false,
          isSystem: false,
          canEdit: true,
          canDelete: true,
          createdAt: '2026-02-28T00:00:00.000Z',
        },
        {
          id: 'role-everyone',
          name: '@everyone',
          color: '#99aab5',
          position: 2_147_483_647,
          permissionsBitflag: 5633,
          isDefault: true,
          isSystem: true,
          canEdit: false,
          canDelete: false,
          createdAt: '2026-02-28T00:00:00.000Z',
        },
      ],
      assignableRoleIds: [] as string[],
      canManageRoles: false,
    }
    guildState.memberRoleDataForGuild.mockReturnValue(memberRoleData)
    guildState.loadMembers.mockResolvedValue(memberRoleData)
    identityState.session = {
      user: {
        id: 'user-manager',
      },
    }

    const { getByLabelText } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    expect(
      getByLabelText('Open channel actions for general'),
    ).toBeInTheDocument()
    await waitFor(() => {
      expect(guildState.loadMembers).toHaveBeenCalledWith('lobby')
    })
  })

  it('adjusts drag-drop position when moving downward in same category', async () => {
    channelState.channels = [
      {
        id: 'channel-general',
        slug: 'general',
        name: 'general',
        channelType: 'text',
        position: 0,
        isDefault: true,
        categorySlug: null,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
      {
        id: 'channel-updates',
        slug: 'updates',
        name: 'updates',
        channelType: 'text',
        position: 1,
        isDefault: false,
        categorySlug: null,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
      {
        id: 'channel-voice',
        slug: 'team-voice',
        name: 'Team Voice',
        channelType: 'voice',
        position: 2,
        isDefault: false,
        categorySlug: null,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
    ]

    const { getByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    const dataTransfer = {
      setData: vi.fn(),
      getData: vi.fn(() => 'general'),
      effectAllowed: 'move',
      dropEffect: 'move',
    }

    await fireEvent.dragStart(getByTestId('channel-item-general'), {
      dataTransfer,
    })
    await fireEvent.drop(getByTestId('channel-item-team-voice'), {
      dataTransfer,
    })

    await waitFor(() => {
      expect(channelState.moveChannel).toHaveBeenCalledWith(
        'lobby',
        'general',
        null,
        1,
      )
    })
  })

  it('moves a channel once when dropped on another channel', async () => {
    const { getByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })
    const data = new Map<string, string>()
    const dataTransfer = {
      setData: (type: string, value: string) => data.set(type, value),
      getData: (type: string) => data.get(type) ?? '',
    }

    await fireEvent.dragStart(getByTestId('channel-item-team-voice'), {
      dataTransfer,
    })
    await fireEvent.drop(getByTestId('channel-item-general'), { dataTransfer })

    // The category behind the channel accepts drops too; reaching it as well
    // would immediately move the channel again, to the end of the list.
    expect(channelState.moveChannel).toHaveBeenCalledTimes(1)
  })

  it('renders channel permission overrides and persists tri-state selections', async () => {
    const { getByLabelText, getByRole } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.click(getByLabelText('Open channel actions for general'))
    await fireEvent.click(
      getByRole('menuitem', { name: 'Permission overrides' }),
    )

    const dialog = getByRole('dialog', { name: 'Channel permissions' })
    await waitFor(() => {
      expect(channelState.loadChannelPermissionOverrides).toHaveBeenCalledWith(
        'lobby',
        'general',
        true,
      )
    })

    await fireEvent.click(
      within(dialog).getByRole('button', { name: 'Channel Manager' }),
    )

    await fireEvent.click(
      within(dialog).getByLabelText('Allow View channel for Channel Manager'),
    )
    await waitFor(() => {
      expect(
        channelState.upsertChannelPermissionOverride,
      ).toHaveBeenNthCalledWith(1, 'lobby', 'general', 'role-manager', {
        allowBitflag: 4096,
        denyBitflag: 0,
      })
    })

    vi.mocked(
      channelState.upsertChannelPermissionOverride,
    ).mockResolvedValueOnce({
      roleId: 'role-manager',
      allowBitflag: 0,
      denyBitflag: 4096,
    })
    await fireEvent.click(
      within(dialog).getByLabelText('Deny View channel for Channel Manager'),
    )
    await waitFor(() => {
      expect(
        channelState.upsertChannelPermissionOverride,
      ).toHaveBeenNthCalledWith(2, 'lobby', 'general', 'role-manager', {
        allowBitflag: 0,
        denyBitflag: 4096,
      })
    })

    await fireEvent.click(
      within(dialog).getByLabelText('Inherit View channel for Channel Manager'),
    )
    await waitFor(() => {
      expect(channelState.deleteChannelPermissionOverride).toHaveBeenCalledWith(
        'lobby',
        'general',
        'role-manager',
      )
    })
  })

  it('opens channel actions from keyboard context-menu shortcut', async () => {
    const { getByRole, getByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.keyDown(getByTestId('channel-link-general'), {
      key: 'F10',
      shiftKey: true,
    })

    expect(
      getByRole('menuitem', { name: 'Permission overrides' }),
    ).toBeInTheDocument()
  })

  it('rolls back tri-state selection on permission override save failure', async () => {
    vi.mocked(
      channelState.upsertChannelPermissionOverride,
    ).mockRejectedValueOnce(new Error('Failed to save override'))

    const { getByLabelText, getByRole, findByText } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    await fireEvent.click(getByLabelText('Open channel actions for general'))
    await fireEvent.click(
      getByRole('menuitem', { name: 'Permission overrides' }),
    )
    const dialog = getByRole('dialog', { name: 'Channel permissions' })

    const inherit = within(dialog).getByLabelText(
      'Inherit View channel for Channel Manager',
    ) as HTMLInputElement
    expect(inherit).toBeChecked()

    await fireEvent.click(
      within(dialog).getByLabelText('Allow View channel for Channel Manager'),
    )

    expect(await findByText('Failed to save override')).toBeInTheDocument()
    expect(inherit).toBeChecked()
  })

  it('renders category groups and toggles collapsed state from keyboard', async () => {
    channelState.categories = [
      {
        id: 'category-ops',
        slug: 'ops',
        name: 'Ops',
        position: 0,
        collapsed: false,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
    ]
    channelState.channels = [
      {
        id: 'channel-general',
        slug: 'general',
        name: 'general',
        channelType: 'text',
        position: 0,
        isDefault: true,
        categorySlug: null,
        createdAt: '2026-02-28T00:00:00.000Z',
      },
      {
        id: 'channel-incidents',
        slug: 'incidents',
        name: 'Incidents',
        channelType: 'text',
        position: 0,
        isDefault: false,
        categorySlug: 'ops',
        createdAt: '2026-02-28T00:00:00.000Z',
      },
    ]

    const { getByRole, queryByTestId } = render(ChannelList, {
      activeGuild: 'lobby',
      activeChannel: 'general',
    })

    const header = getByRole('button', { name: /Toggle category OPS/i })
    expect(queryByTestId('channel-item-incidents')).toBeInTheDocument()

    await fireEvent.keyDown(header, { key: 'Enter' })

    await waitFor(() => {
      expect(channelState.setCategoryCollapsed).toHaveBeenCalledWith(
        'lobby',
        'ops',
        true,
      )
    })
  })
})
