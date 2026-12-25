import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Guild } from './types'

const { envelopeListeners, listGuildsApi } = vi.hoisted(() => {
  const envelopeListeners = new Set<(envelope: unknown) => void>()
  const listGuildsApi = vi.fn(
    async (): Promise<Array<Record<string, unknown>>> => [],
  )
  return {
    envelopeListeners,
    listGuildsApi,
  }
})

vi.mock('$lib/ws/client', () => ({
  wsClient: {
    subscribe: vi.fn((listener: (envelope: unknown) => void) => {
      envelopeListeners.add(listener)
      return () => envelopeListeners.delete(listener)
    }),
  },
}))

vi.mock('$lib/features/identity/navigationState', () => ({
  getGuildOrder: vi.fn(() => []),
  saveGuildOrder: vi.fn(),
}))

vi.mock('$lib/features/identity/identityStore.svelte', () => ({
  identityState: { session: { user: { id: 'member' } } },
}))

vi.mock('./guildApi', () => ({
  createGuild: vi.fn(),
  createRole: vi.fn(),
  deleteRole: vi.fn(),
  listBans: vi.fn(async () => []),
  listGuilds: listGuildsApi,
  listMembers: vi.fn(),
  listRoles: vi.fn(),
  reorderRoles: vi.fn(),
  unban: vi.fn(),
  updateGuild: vi.fn(),
  updateMemberRoles: vi.fn(),
  updateRole: vi.fn(),
  uploadGuildIcon: vi.fn(),
}))

import { updateGuild, uploadGuildIcon } from './guildApi'
import { guildState } from './guildStore.svelte'

const guild: Guild = {
  id: 'guild-1',
  slug: 'lobby',
  name: 'Lobby',
  defaultChannelSlug: 'general',
  createdAt: '2026-03-01T00:00:00.000Z',
  isOwner: false,
}

describe('guildState guild management', () => {
  beforeEach(() => {
    guildState.clear()
    guildState.guilds = [guild]
  })

  it('uses the owner bypass before member roles load', () => {
    guildState.guilds = [{ ...guild, isOwner: true }]

    expect(guildState.can('lobby', 'MANAGE_GUILD')).toBe(true)
    expect(guildState.can('lobby', 'MANAGE_INVITES')).toBe(true)
  })

  it('checks the default and assigned roles for the current member only', () => {
    const role = {
      id: 'everyone',
      name: '@everyone',
      color: '#99aab5',
      position: 2,
      permissionsBitflag: 1 << 9, // ATTACH_FILES
      isDefault: true,
      isSystem: true,
      canEdit: false,
      canDelete: false,
      createdAt: guild.createdAt,
    }
    const roles = [
      role,
      {
        ...role,
        id: 'guild-manager',
        isDefault: false,
        name: 'Guild manager',
        permissionsBitflag: 1 << 5,
      },
      {
        ...role,
        id: 'invite-manager',
        isDefault: false,
        name: 'Invite manager',
        permissionsBitflag: 1 << 6,
      },
      {
        ...role,
        id: 'moderator',
        isDefault: false,
        name: 'Moderator',
        permissionsBitflag: 1 << 3,
      },
    ]
    const data = {
      members: [],
      roles,
      assignableRoleIds: [],
      canManageRoles: false,
    }
    guildState.memberRoleDataByGuild.lobby = data
    expect(guildState.can('lobby', 'ATTACH_FILES')).toBe(false)

    guildState.memberRoleDataByGuild.lobby = {
      ...data,
      members: [
        {
          userId: 'member',
          username: 'member',
          displayName: 'Member',
          presenceStatus: 'offline',
          highestRoleColor: '#99aab5',
          roleIds: ['guild-manager', 'invite-manager', 'missing-role'],
          isOwner: false,
          canAssignRoles: false,
        },
      ],
    }

    expect(guildState.can('lobby', 'ATTACH_FILES')).toBe(true)
    expect(guildState.can('lobby', 'MANAGE_GUILD')).toBe(true)
    expect(guildState.can('lobby', 'MANAGE_INVITES')).toBe(true)
    expect(guildState.can('lobby', 'BAN_MEMBERS')).toBe(false)
    expect(guildState.can('other-guild', 'MANAGE_INVITES')).toBe(false)
  })

  it('uploads the icon using the new slug when a profile edit renames the guild', async () => {
    const renamedGuild = { ...guild, name: 'New Lobby', slug: 'new-lobby' }
    const updatedGuild = { ...renamedGuild, iconUrl: '/guilds/new-lobby/icon' }
    const icon = new File(['image'], 'icon.png', { type: 'image/png' })
    vi.mocked(updateGuild).mockResolvedValue(renamedGuild)
    vi.mocked(uploadGuildIcon).mockResolvedValue(updatedGuild)

    await expect(
      guildState.updateGuild('lobby', { name: 'New Lobby' }, icon),
    ).resolves.toEqual(updatedGuild)
    expect(uploadGuildIcon).toHaveBeenCalledWith('new-lobby', icon)
    expect(guildState.guilds).toEqual([updatedGuild])
  })
})

function emitEnvelope(envelope: unknown): void {
  for (const listener of envelopeListeners) {
    listener(envelope)
  }
}

async function flushMicrotasks(iterations = 4): Promise<void> {
  for (let index = 0; index < iterations; index += 1) {
    await Promise.resolve()
  }
}

describe('guildState websocket updates', () => {
  beforeEach(() => {
    guildState.clear()
    listGuildsApi.mockReset()
    listGuildsApi.mockResolvedValue([
      {
        id: 'guild-1',
        slug: 'engineering',
        name: 'Engineering',
        defaultChannelSlug: 'announcements',
        hasUnreadActivity: false,
        lastViewedChannelSlug: 'announcements',
      },
    ])
  })

  it('reloads guild list and clears cached member data on guild_update', async () => {
    guildState.memberRoleDataByGuild.lobby = {
      members: [],
      roles: [],
      assignableRoleIds: [],
      canManageRoles: false,
    }
    guildState.bansByGuild.lobby = [
      {
        id: 'ban-1',
        targetUserId: 'user-target',
        targetUsername: 'target',
        actorUserId: 'owner',
        actorUsername: 'owner',
        reason: 'reason',
        createdAt: '2026-03-01T00:00:00.000Z',
      },
    ]

    emitEnvelope({
      op: 'guild_update',
      d: { guild_slug: 'lobby', action_type: 'kick' },
    })
    await flushMicrotasks()

    expect(listGuildsApi).toHaveBeenCalledTimes(1)
    expect(guildState.memberRoleDataByGuild.lobby).toBeUndefined()
    expect(guildState.bansByGuild.lobby).toBeUndefined()
  })

  it('ignores non-guild-update websocket envelopes', async () => {
    emitEnvelope({ op: 'typing_start', d: { guild_slug: 'lobby' } })
    await flushMicrotasks()
    expect(listGuildsApi).not.toHaveBeenCalled()
  })
})
