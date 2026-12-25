import { identityState } from '$lib/features/identity/identityStore.svelte'
import {
  getGuildOrder,
  saveGuildOrder,
} from '$lib/features/identity/navigationState'
import { invalidateMedia } from '$lib/media.svelte'
import { wsClient } from '$lib/ws/client'
import type { WsEnvelope } from '$lib/ws/protocol'
import {
  createGuild as createGuildApi,
  createRole as createRoleApi,
  deleteGuild as deleteGuildApi,
  deleteRole as deleteRoleApi,
  listBans as listBansApi,
  listGuilds as listGuildsApi,
  listMembers as listMembersApi,
  listRoles as listRolesApi,
  reorderRoles as reorderRolesApi,
  unban as unbanApi,
  updateGuild as updateGuildApi,
  updateMemberRoles as updateMemberRolesApi,
  updateRole as updateRoleApi,
  uploadGuildIcon as uploadGuildIconApi,
} from './guildApi'
import {
  GUILD_PERMISSION_CATALOG,
  type GuildPermissionKey,
  hasGuildPermission,
} from './permissions'
import type {
  CreateGuildInput,
  CreateGuildRoleInput,
  DeleteGuildRoleResult,
  Guild,
  GuildBan,
  GuildMember,
  GuildMemberRoleData,
  GuildRole,
  UnbanGuildBanResult,
  UpdateGuildInput,
  UpdateGuildMemberRolesInput,
  UpdateGuildRoleInput,
} from './types'

let latestGuildLoad = 0

function parseGuildUpdateGuildSlug(envelope: WsEnvelope): string | null {
  if (envelope.op !== 'guild_update') return null
  const payload = envelope.d
  if (typeof payload !== 'object' || payload === null) return null
  const guildSlug = (payload as Record<string, unknown>).guild_slug
  if (typeof guildSlug !== 'string') return null
  const normalized = guildSlug.trim()
  return normalized || null
}

function normalizeGuildOrder(order: string[]): string[] {
  return [...new Set(order.map((slug) => slug.trim()).filter(Boolean))]
}

function applyGuildOrder(guilds: Guild[], order = getGuildOrder()): Guild[] {
  const normalizedOrder = normalizeGuildOrder(order)
  if (normalizedOrder.length === 0) {
    return [...guilds]
  }

  const orderIndex = new Map(
    normalizedOrder.map((slug, index) => [slug, index] as const),
  )
  const sourceIndex = new Map(
    guilds.map((guild, index) => [guild.slug, index] as const),
  )

  return [...guilds].sort((left, right) => {
    const leftOrder = orderIndex.get(left.slug)
    const rightOrder = orderIndex.get(right.slug)
    if (leftOrder !== undefined && rightOrder !== undefined) {
      return leftOrder - rightOrder
    }
    if (leftOrder !== undefined) return -1
    if (rightOrder !== undefined) return 1
    return (
      (sourceIndex.get(left.slug) ?? 0) - (sourceIndex.get(right.slug) ?? 0)
    )
  })
}

function upsertGuild(guild: Guild): void {
  // Match by id, not slug: renaming a guild changes its slug, and matching by
  // slug would append a duplicate instead of updating the existing entry.
  const index = guildState.guilds.findIndex((item) => item.id === guild.id)
  let nextGuilds: Guild[]
  if (index >= 0) {
    nextGuilds = [...guildState.guilds]
    nextGuilds[index] = {
      ...guild,
      hasUnreadActivity:
        guild.hasUnreadActivity ?? nextGuilds[index]?.hasUnreadActivity,
    }
  } else {
    nextGuilds = [...guildState.guilds, guild]
  }
  guildState.guilds = applyGuildOrder(nextGuilds)
}

function setGuildUnreadActivity(
  guildSlug: string,
  hasUnreadActivity: boolean,
): void {
  const index = guildState.guilds.findIndex((guild) => guild.slug === guildSlug)
  if (index < 0) return
  const current = guildState.guilds[index]
  if (Boolean(current.hasUnreadActivity) === hasUnreadActivity) return
  const next = [...guildState.guilds]
  next[index] = { ...current, hasUnreadActivity }
  guildState.guilds = next
}

function setRolesForGuild(guildSlug: string, roles: GuildRole[]): GuildRole[] {
  guildState.rolesByGuild[guildSlug] = [...roles]
  return guildState.rolesByGuild[guildSlug]
}

function replaceRoleInGuild(guildSlug: string, role: GuildRole): GuildRole[] {
  const existing = guildState.rolesByGuild[guildSlug] ?? []
  const index = existing.findIndex((item) => item.id === role.id)
  let nextRoles: GuildRole[]
  if (index >= 0) {
    nextRoles = [...existing]
    nextRoles[index] = role
  } else {
    nextRoles = [...existing, role]
  }
  nextRoles.sort((left, right) => left.position - right.position)
  guildState.rolesByGuild[guildSlug] = nextRoles
  return nextRoles
}

function setMemberRoleDataForGuild(
  guildSlug: string,
  data: GuildMemberRoleData,
): GuildMemberRoleData {
  const nextData: GuildMemberRoleData = {
    members: [...data.members],
    roles: [...data.roles],
    assignableRoleIds: [...data.assignableRoleIds],
    canManageRoles: data.canManageRoles,
  }
  guildState.memberRoleDataByGuild[guildSlug] = nextData
  guildState.rolesByGuild[guildSlug] = [...nextData.roles]
  return nextData
}

export const guildState = $state({
  guilds: [] as Guild[],
  rolesByGuild: {} as Record<string, GuildRole[]>,
  memberRoleDataByGuild: {} as Record<string, GuildMemberRoleData>,
  bansByGuild: {} as Record<string, GuildBan[]>,
  loading: false,
  saving: false,
  loaded: false,
  error: null as string | null,

  can: (guildSlug: string, permission: GuildPermissionKey): boolean => {
    const userId = identityState.session?.user.id
    if (!userId || !guildSlug) return false
    if (guildState.bySlug(guildSlug)?.isOwner) return true

    const data = guildState.memberRoleDataByGuild[guildSlug]
    const member = guildState.memberByUserId(guildSlug, userId)
    if (!data || !member) return false
    if (member.isOwner) return true

    const definition = GUILD_PERMISSION_CATALOG.find(
      (entry) => entry.key === permission,
    )
    if (!definition) return false

    return data.roles.some(
      (role) =>
        (role.isDefault ||
          role.name === '@everyone' ||
          member.roleIds.includes(role.id)) &&
        hasGuildPermission(role.permissionsBitflag, definition),
    )
  },

  loadGuilds: async (force = false): Promise<Guild[]> => {
    if (!force && (guildState.loading || guildState.loaded))
      return guildState.guilds

    const request = ++latestGuildLoad
    guildState.loading = true
    guildState.error = null
    try {
      const loadedGuilds = await listGuildsApi()
      if (request !== latestGuildLoad) return guildState.guilds
      const unreadByGuildSlug = new Map(
        guildState.guilds.map((guild) => [guild.slug, guild.hasUnreadActivity]),
      )
      guildState.guilds = applyGuildOrder(
        loadedGuilds.map((guild) => ({
          ...guild,
          hasUnreadActivity:
            guild.hasUnreadActivity ?? unreadByGuildSlug.get(guild.slug),
        })),
      )
      guildState.loaded = true
      return guildState.guilds
    } catch (err) {
      if (request !== latestGuildLoad) return guildState.guilds
      guildState.error =
        err instanceof Error ? err.message : 'Failed to load guilds'
      throw err
    } finally {
      if (request === latestGuildLoad) guildState.loading = false
    }
  },

  createGuild: async (
    input: CreateGuildInput,
    iconFile: File | null = null,
  ): Promise<Guild> => {
    guildState.saving = true
    guildState.error = null
    try {
      let created = await createGuildApi(input)
      if (iconFile) {
        created = await uploadGuildIconApi(created.slug, iconFile)
      }
      upsertGuild(created)
      guildState.loaded = true
      return created
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to create guild'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  updateGuild: async (
    guildSlug: string,
    input: UpdateGuildInput,
    iconFile: File | null = null,
  ): Promise<Guild> => {
    guildState.saving = true
    guildState.error = null
    try {
      let updated = await updateGuildApi(guildSlug, input)
      if (iconFile) {
        updated = await uploadGuildIconApi(updated.slug, iconFile)
        invalidateMedia(updated.iconUrl)
      }
      upsertGuild(updated)
      return updated
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to update guild'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  loadRoles: async (guildSlug: string, force = false): Promise<GuildRole[]> => {
    if (!guildSlug) return []
    if (guildState.rolesByGuild[guildSlug] && !force) {
      return guildState.rolesByGuild[guildSlug]
    }

    guildState.error = null
    try {
      return setRolesForGuild(guildSlug, await listRolesApi(guildSlug))
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to load roles'
      throw err
    }
  },

  loadMembers: async (
    guildSlug: string,
    force = false,
  ): Promise<GuildMemberRoleData> => {
    if (!guildSlug) {
      return {
        members: [],
        roles: [],
        assignableRoleIds: [],
        canManageRoles: false,
      }
    }
    if (guildState.memberRoleDataByGuild[guildSlug] && !force) {
      return guildState.memberRoleDataByGuild[guildSlug]
    }

    guildState.error = null
    try {
      return setMemberRoleDataForGuild(
        guildSlug,
        await listMembersApi(guildSlug),
      )
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to load members'
      throw err
    }
  },

  loadBans: async (guildSlug: string, force = false): Promise<GuildBan[]> => {
    if (!guildSlug) return []
    if (guildState.bansByGuild[guildSlug] && !force) {
      return guildState.bansByGuild[guildSlug]
    }

    guildState.error = null
    try {
      const bans = await listBansApi(guildSlug)
      guildState.bansByGuild[guildSlug] = [...bans]
      return guildState.bansByGuild[guildSlug]
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to load bans'
      throw err
    }
  },

  createRole: async (
    guildSlug: string,
    input: CreateGuildRoleInput,
  ): Promise<GuildRole> => {
    guildState.saving = true
    guildState.error = null
    try {
      const created = await createRoleApi(guildSlug, input)
      replaceRoleInGuild(guildSlug, created)
      await guildState.loadRoles(guildSlug, true)
      return created
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to create role'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  updateRole: async (
    guildSlug: string,
    roleId: string,
    input: UpdateGuildRoleInput,
  ): Promise<GuildRole> => {
    guildState.saving = true
    guildState.error = null
    try {
      const updated = await updateRoleApi(guildSlug, roleId, input)
      replaceRoleInGuild(guildSlug, updated)
      await guildState.loadRoles(guildSlug, true)
      return updated
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to update role'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  deleteRole: async (
    guildSlug: string,
    roleId: string,
  ): Promise<DeleteGuildRoleResult> => {
    guildState.saving = true
    guildState.error = null
    try {
      const deleted = await deleteRoleApi(guildSlug, roleId)
      const existing = guildState.rolesByGuild[guildSlug] ?? []
      guildState.rolesByGuild[guildSlug] = existing.filter(
        (role) => role.id !== deleted.deletedId,
      )
      await guildState.loadRoles(guildSlug, true)
      return deleted
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to delete role'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  deleteGuild: async (guildSlug: string): Promise<void> => {
    guildState.saving = true
    guildState.error = null
    try {
      await deleteGuildApi(guildSlug)
      guildState.guilds = guildState.guilds.filter(
        (guild) => guild.slug !== guildSlug,
      )
      delete guildState.rolesByGuild[guildSlug]
      delete guildState.memberRoleDataByGuild[guildSlug]
      delete guildState.bansByGuild[guildSlug]
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to delete guild'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  reorderRoles: async (
    guildSlug: string,
    roleIds: string[],
  ): Promise<GuildRole[]> => {
    guildState.saving = true
    guildState.error = null
    try {
      const reordered = await reorderRolesApi(guildSlug, { roleIds })
      setRolesForGuild(guildSlug, reordered)
      await guildState.loadRoles(guildSlug, true)
      return guildState.rolesByGuild[guildSlug] ?? reordered
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to reorder roles'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  rolesForGuild: (guildSlug: string): GuildRole[] => [
    ...(guildState.rolesByGuild[guildSlug] ?? []),
  ],

  updateMemberRoles: async (
    guildSlug: string,
    memberUserId: string,
    input: UpdateGuildMemberRolesInput,
  ): Promise<GuildMember> => {
    guildState.saving = true
    guildState.error = null
    try {
      const updated = await updateMemberRolesApi(guildSlug, memberUserId, input)
      const existingData = guildState.memberRoleDataByGuild[guildSlug]
      if (!existingData) {
        await guildState.loadMembers(guildSlug, true)
        return updated
      }
      guildState.memberRoleDataByGuild[guildSlug] = {
        ...existingData,
        members: existingData.members.map((member) =>
          member.userId === updated.userId ? updated : member,
        ),
      }
      return updated
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to update member roles'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  unban: async (
    guildSlug: string,
    banId: string,
  ): Promise<UnbanGuildBanResult> => {
    guildState.saving = true
    guildState.error = null
    try {
      const result = await unbanApi(guildSlug, banId)
      const existing = guildState.bansByGuild[guildSlug] ?? []
      guildState.bansByGuild[guildSlug] = existing.filter(
        (ban) => ban.id !== result.id,
      )
      return result
    } catch (err) {
      guildState.error =
        err instanceof Error ? err.message : 'Failed to unban member'
      throw err
    } finally {
      guildState.saving = false
    }
  },

  memberRoleDataForGuild: (guildSlug: string): GuildMemberRoleData => {
    const existing = guildState.memberRoleDataByGuild[guildSlug]
    if (existing) {
      return {
        members: [...existing.members],
        roles: [...existing.roles],
        assignableRoleIds: [...existing.assignableRoleIds],
        canManageRoles: existing.canManageRoles,
      }
    }
    return {
      members: [],
      roles: [],
      assignableRoleIds: [],
      canManageRoles: false,
    }
  },

  memberByUserId: (guildSlug: string, userId: string): GuildMember | null =>
    guildState.memberRoleDataByGuild[guildSlug]?.members.find(
      (member) => member.userId === userId,
    ) ?? null,

  bansForGuild: (guildSlug: string): GuildBan[] => [
    ...(guildState.bansByGuild[guildSlug] ?? []),
  ],

  bySlug: (guildSlug: string): Guild | null =>
    guildState.guilds.find((guild) => guild.slug === guildSlug) ?? null,

  setGuildUnreadActivity: (
    guildSlug: string,
    hasUnreadActivity: boolean,
  ): void => {
    const normalizedGuild = guildSlug.trim()
    if (!normalizedGuild) return
    setGuildUnreadActivity(normalizedGuild, hasUnreadActivity)
  },

  setGuildOrder: (order: string[]): void => {
    const normalizedOrder = normalizeGuildOrder(order)
    saveGuildOrder(normalizedOrder)
    guildState.guilds = applyGuildOrder(guildState.guilds, normalizedOrder)
  },

  clear: (): void => {
    latestGuildLoad += 1
    guildState.guilds = []
    guildState.loading = false
    guildState.saving = false
    guildState.loaded = false
    guildState.rolesByGuild = {}
    guildState.memberRoleDataByGuild = {}
    guildState.bansByGuild = {}
    guildState.error = null
  },
})

wsClient.subscribe((envelope) => {
  const guildSlug = parseGuildUpdateGuildSlug(envelope)
  if (!guildSlug) return
  if (envelope.d.event !== 'channels_changed') {
    delete guildState.memberRoleDataByGuild[guildSlug]
    delete guildState.bansByGuild[guildSlug]
  }
  if (envelope.d.event === 'guild_deleted') {
    delete guildState.rolesByGuild[guildSlug]
  }
  void guildState.loadGuilds(true).catch(() => {})
})
