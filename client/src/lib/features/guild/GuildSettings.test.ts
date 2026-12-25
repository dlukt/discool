import { fireEvent, render, waitFor, within } from '@testing-library/svelte'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { guildState } = vi.hoisted(() => {
  const guildState = {
    bySlug: vi.fn(),
    can: vi.fn<(slug: string, permission: string) => boolean>(),
    updateGuild: vi.fn(),
    loadRoles: vi.fn(),
    rolesForGuild: vi.fn(),
    loadBans: vi.fn(),
    bansForGuild: vi.fn(),
    unban: vi.fn(),
    createRole: vi.fn(),
    updateRole: vi.fn(),
    deleteRole: vi.fn(),
    reorderRoles: vi.fn(),
    deleteGuild: vi.fn(),
  }
  return { guildState }
})

const { goto, replace } = vi.hoisted(() => ({
  goto: vi.fn(),
  replace: vi.fn(),
}))
const { toastState } = vi.hoisted(() => ({
  toastState: { show: vi.fn() },
}))

vi.mock('./guildStore.svelte', () => ({
  guildState,
}))
vi.mock('@mateothegreat/svelte5-router', () => ({ goto, replace }))
vi.mock('$lib/feedback/toastStore.svelte', () => ({ toastState }))

import GuildSettings from './GuildSettings.svelte'

function ownerGuild() {
  return {
    id: 'guild-1',
    slug: 'makers-hub',
    name: 'Makers Hub',
    description: 'Build cool things',
    defaultChannelSlug: 'general',
    isOwner: true,
    createdAt: '2026-02-28T00:00:00.000Z',
  }
}

function ownerRoles() {
  return [
    {
      id: 'owner:user-1',
      name: 'Owner',
      color: '#f59e0b',
      position: -1,
      permissionsBitflag: 8191,
      isDefault: false,
      isSystem: true,
      canEdit: false,
      canDelete: false,
      createdAt: '2026-02-28T00:00:00.000Z',
    },
    {
      id: 'role-moderators',
      name: 'Moderators',
      color: '#3366ff',
      position: 0,
      permissionsBitflag: 0,
      isDefault: false,
      isSystem: false,
      canEdit: true,
      canDelete: true,
      createdAt: '2026-02-28T00:00:00.000Z',
    },
    {
      id: 'role-helpers',
      name: 'Helpers',
      color: '#22aa88',
      position: 1,
      permissionsBitflag: 0,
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
      position: 2147483647,
      permissionsBitflag: 5633,
      isDefault: true,
      isSystem: true,
      canEdit: false,
      canDelete: false,
      createdAt: '2026-02-28T00:00:00.000Z',
    },
  ]
}

function ownerBans() {
  return [
    {
      id: 'ban-1',
      targetUserId: 'user-target',
      targetUsername: 'target-user',
      targetDisplayName: 'Target User',
      actorUserId: 'owner-user',
      actorUsername: 'owner',
      actorDisplayName: 'Guild Owner',
      reason: 'repeat abuse',
      deleteMessagesWindowSeconds: 86400,
      createdAt: '2026-03-01T00:00:00.000Z',
    },
  ]
}

function buildDragDataTransfer(sourceId: string) {
  return {
    setData: vi.fn(),
    getData: vi.fn(() => sourceId),
    effectAllowed: 'move',
    dropEffect: 'move',
  }
}

function roleOrder(container: HTMLElement): string[] {
  return Array.from(
    container.querySelectorAll('[data-testid="guild-role-name"]'),
  )
    .map((node) => node.textContent?.trim() ?? '')
    .filter(Boolean)
}

describe('GuildSettings', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    guildState.bySlug.mockImplementation((slug: string) =>
      slug === 'makers-hub' ? ownerGuild() : null,
    )
    guildState.can.mockImplementation((slug) =>
      Boolean(guildState.bySlug(slug)?.isOwner),
    )
    guildState.updateGuild.mockResolvedValue(ownerGuild())
    guildState.loadRoles.mockResolvedValue(ownerRoles())
    guildState.rolesForGuild.mockImplementation((slug: string) =>
      slug === 'makers-hub' ? ownerRoles() : [],
    )
    guildState.loadBans.mockResolvedValue(ownerBans())
    guildState.bansForGuild.mockImplementation((slug: string) =>
      slug === 'makers-hub' ? ownerBans() : [],
    )
    guildState.unban.mockResolvedValue({
      id: 'ban-1',
      guildSlug: 'makers-hub',
      targetUserId: 'user-target',
      unbannedByUserId: 'owner-user',
      unbannedAt: '2026-03-02T00:00:00.000Z',
      updatedAt: '2026-03-02T00:00:00.000Z',
    })
    guildState.createRole.mockResolvedValue(ownerRoles()[1])
    guildState.updateRole.mockResolvedValue({
      ...ownerRoles()[1],
      name: 'Moderation Team',
      color: '#7744aa',
    })
    guildState.deleteRole.mockResolvedValue({
      deletedId: 'role-moderators',
      removedAssignmentCount: 1,
    })
    guildState.reorderRoles.mockResolvedValue(ownerRoles())
    guildState.deleteGuild.mockResolvedValue(undefined)
    goto.mockReset()
    goto.mockResolvedValue(undefined)
    replace.mockReset()
  })

  it('saves owner edits for guild name and description', async () => {
    const { getByLabelText, getByRole, getByText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })

    await fireEvent.input(getByLabelText('Guild name'), {
      target: { value: 'Makers Hub Updated' },
    })
    await fireEvent.input(getByLabelText('Description'), {
      target: { value: 'Updated by owner' },
    })
    await fireEvent.click(getByRole('button', { name: 'Save Guild' }))

    await waitFor(() =>
      expect(guildState.updateGuild).toHaveBeenCalledWith(
        'makers-hub',
        {
          name: 'Makers Hub Updated',
          description: 'Updated by owner',
        },
        null,
      ),
    )
    expect(getByText('Guild settings saved.')).toBeInTheDocument()
  })

  it('navigates to the new slug when a rename changes it', async () => {
    guildState.updateGuild.mockResolvedValue({
      ...ownerGuild(),
      slug: 'renamed-hub',
      name: 'Renamed Hub',
    })
    const { getByLabelText, getByRole, getByText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
      activeChannel: 'general',
    })

    await fireEvent.input(getByLabelText('Guild name'), {
      target: { value: 'Renamed Hub' },
    })
    await fireEvent.click(getByRole('button', { name: 'Save Guild' }))

    await waitFor(() =>
      expect(guildState.updateGuild).toHaveBeenCalledWith(
        'makers-hub',
        expect.objectContaining({ name: 'Renamed Hub' }),
        null,
      ),
    )
    await waitFor(() =>
      expect(replace).toHaveBeenCalledWith('/renamed-hub/general'),
    )
    expect(getByText('Guild settings saved.')).toBeInTheDocument()
  })

  it('renders role hierarchy and supports create/edit/delete flows', async () => {
    const { getByRole, getByText, getByLabelText, findByText } = render(
      GuildSettings,
      {
        open: true,
        guildSlug: 'makers-hub',
      },
    )

    await waitFor(() => {
      expect(guildState.loadRoles).toHaveBeenCalledWith('makers-hub')
    })

    expect(getByText('Owner')).toBeInTheDocument()
    expect(getByText('@everyone')).toBeInTheDocument()

    await fireEvent.click(getByRole('button', { name: 'Create role' }))
    const createDialog = getByRole('dialog', { name: 'Create role' })
    await fireEvent.input(within(createDialog).getByLabelText('Role name'), {
      target: { value: 'Support Team' },
    })
    await fireEvent.input(within(createDialog).getByLabelText('Role color'), {
      target: { value: '#6633ff' },
    })
    await fireEvent.submit(within(createDialog).getByTestId('create-role-form'))

    await waitFor(() => {
      expect(guildState.createRole).toHaveBeenCalledWith('makers-hub', {
        name: 'Support Team',
        color: '#6633ff',
      })
    })

    await fireEvent.click(getByLabelText('Edit role Moderators'))
    const editDialog = getByRole('dialog', { name: 'Edit role' })
    await fireEvent.input(within(editDialog).getByLabelText('Role name'), {
      target: { value: 'Moderation Team' },
    })
    await fireEvent.input(within(editDialog).getByLabelText('Role color'), {
      target: { value: '#7744aa' },
    })
    await fireEvent.submit(within(editDialog).getByTestId('edit-role-form'))

    await waitFor(() => {
      expect(guildState.updateRole).toHaveBeenCalledWith(
        'makers-hub',
        'role-moderators',
        {
          name: 'Moderation Team',
          color: '#7744aa',
        },
      )
    })

    await fireEvent.click(getByLabelText('Delete role Moderators'))
    const deleteDialog = getByRole('dialog', { name: 'Delete role' })
    expect(
      await findByText(
        'This action is irreversible and removes this role from all assigned members.',
      ),
    ).toBeInTheDocument()
    await fireEvent.click(
      within(deleteDialog).getByRole('button', { name: 'Delete role' }),
    )
    await waitFor(() => {
      expect(guildState.deleteRole).toHaveBeenCalledWith(
        'makers-hub',
        'role-moderators',
      )
    })
  })

  it('lists canonical permissions and autosaves toggles with failure feedback', async () => {
    const { getByLabelText, getByRole, getByText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })

    guildState.updateRole
      .mockResolvedValueOnce({
        ...ownerRoles()[1],
        permissionsBitflag: 2,
      })
      .mockRejectedValueOnce(new Error('Permission save failed'))

    await fireEvent.click(getByLabelText('Edit permissions for Moderators'))
    const dialog = getByRole('dialog', { name: 'Role permissions' })

    expect(within(dialog).getByLabelText('Send messages')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Manage channels')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Kick members')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Ban members')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Manage roles')).toBeInTheDocument()
    expect(
      within(dialog).getByText(
        'Can assign or remove roles for members below your highest role.',
      ),
    ).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Manage guild')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Manage invites')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Mute members')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('View mod log')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Attach files')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Add reactions')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Manage messages')).toBeInTheDocument()

    await fireEvent.click(within(dialog).getByLabelText('Manage channels'))
    await waitFor(() => {
      expect(guildState.updateRole).toHaveBeenNthCalledWith(
        1,
        'makers-hub',
        'role-moderators',
        { permissionsBitflag: 2 },
      )
    })
    expect(getByText('Permissions saved for Moderators.')).toBeInTheDocument()

    await fireEvent.click(within(dialog).getByLabelText('Ban members'))
    await waitFor(() => {
      expect(guildState.updateRole).toHaveBeenNthCalledWith(
        2,
        'makers-hub',
        'role-moderators',
        { permissionsBitflag: 10 },
      )
    })
    expect(
      await within(dialog).findByText('Permission save failed'),
    ).toBeInTheDocument()
  })

  it('shows owner permissions as read-only implicit all', async () => {
    const { getByLabelText, getByRole } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })

    await fireEvent.click(getByLabelText('Edit permissions for Owner'))
    const dialog = getByRole('dialog', { name: 'Role permissions' })

    expect(
      within(dialog).getByText(
        'The Owner role always has all permissions implicitly and cannot be modified.',
      ),
    ).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Manage guild')).toBeDisabled()
  })

  it('renders ban list and supports unban flow', async () => {
    guildState.bySlug.mockReturnValue({ ...ownerGuild(), isOwner: false })
    guildState.can.mockImplementation(
      (_slug, permission) => permission === 'BAN_MEMBERS',
    )
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(true)
    const { getByText, getByLabelText, queryByLabelText, queryByRole } = render(
      GuildSettings,
      {
        open: true,
        guildSlug: 'makers-hub',
      },
    )

    await waitFor(() => {
      expect(guildState.loadBans).toHaveBeenCalledWith('makers-hub')
    })

    expect(getByText('Target User')).toBeInTheDocument()
    expect(getByText('Reason: repeat abuse')).toBeInTheDocument()
    expect(queryByLabelText('Guild name')).toBeNull()
    expect(queryByRole('heading', { name: 'Roles' })).toBeNull()
    expect(queryByRole('button', { name: 'Delete guild' })).toBeNull()
    expect(guildState.loadRoles).not.toHaveBeenCalled()

    await fireEvent.click(getByLabelText('Unban user target-user'))

    await waitFor(() => {
      expect(guildState.unban).toHaveBeenCalledWith('makers-hub', 'ban-1')
    })
    await waitFor(() => {
      expect(guildState.loadBans).toHaveBeenCalledWith('makers-hub', true)
    })
    expect(getByText('Target User was unbanned.')).toBeInTheDocument()
    confirmSpy.mockRestore()
  })

  it('supports drag reorder for custom roles and keeps system roles fixed', async () => {
    const { getByTestId, getByText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })

    expect(getByTestId('guild-role-item-owner:user-1')).toHaveAttribute(
      'draggable',
      'false',
    )
    expect(getByTestId('guild-role-item-role-everyone')).toHaveAttribute(
      'draggable',
      'false',
    )
    expect(getByTestId('guild-role-item-role-moderators')).toHaveAttribute(
      'draggable',
      'true',
    )

    const dataTransfer = buildDragDataTransfer('role-moderators')
    await fireEvent.dragStart(getByTestId('guild-role-item-role-moderators'), {
      dataTransfer,
    })
    await fireEvent.dragOver(getByTestId('guild-role-item-role-helpers'), {
      dataTransfer,
    })
    await fireEvent.drop(getByTestId('guild-role-item-role-helpers'), {
      dataTransfer,
    })

    await waitFor(() => {
      expect(guildState.reorderRoles).toHaveBeenCalledWith('makers-hub', [
        'role-helpers',
        'role-moderators',
      ])
    })
    expect(getByText('Role order updated.')).toBeInTheDocument()
  })

  it('rolls back optimistic role order when reorder fails', async () => {
    guildState.reorderRoles.mockRejectedValueOnce(
      new Error('Role reorder failed'),
    )
    const { container, getByTestId, findByText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })
    const initialOrder = roleOrder(container)

    const dataTransfer = buildDragDataTransfer('role-moderators')
    await fireEvent.dragStart(getByTestId('guild-role-item-role-moderators'), {
      dataTransfer,
    })
    await fireEvent.dragOver(getByTestId('guild-role-item-role-helpers'), {
      dataTransfer,
    })
    await fireEvent.drop(getByTestId('guild-role-item-role-helpers'), {
      dataTransfer,
    })

    expect(await findByText('Role reorder failed')).toBeInTheDocument()
    expect(roleOrder(container)).toEqual(initialOrder)
  })

  it('saves delegated profile edits and hides other settings sections', async () => {
    const guild = { ...ownerGuild(), isOwner: false }
    guildState.bySlug.mockReturnValue(guild)
    guildState.can.mockImplementation(
      (_slug, permission) => permission === 'MANAGE_GUILD',
    )
    guildState.updateGuild.mockResolvedValue({
      ...guild,
      description: 'Updated',
    })
    const { getByLabelText, getByRole, findByText, queryByRole } = render(
      GuildSettings,
      { open: true, guildSlug: 'makers-hub' },
    )

    await fireEvent.input(getByLabelText('Description'), {
      target: { value: 'Updated' },
    })
    await fireEvent.click(getByRole('button', { name: 'Save Guild' }))

    expect(await findByText('Guild settings saved.')).toBeInTheDocument()
    expect(guildState.updateGuild).toHaveBeenCalledWith(
      'makers-hub',
      { name: guild.name, description: 'Updated' },
      null,
    )
    expect(queryByRole('heading', { name: 'Roles' })).toBeNull()
    expect(queryByRole('heading', { name: 'Ban list' })).toBeNull()
    expect(queryByRole('button', { name: 'Delete guild' })).toBeNull()
    expect(guildState.loadRoles).not.toHaveBeenCalled()
    expect(guildState.loadBans).not.toHaveBeenCalled()
  })

  it('denies access to members without a settings permission', () => {
    guildState.bySlug.mockReturnValue({
      ...ownerGuild(),
      isOwner: false,
    })
    const { getByText, queryByLabelText, queryByRole } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })

    expect(
      getByText(/You need the Manage guild or Ban members permission/),
    ).toBeInTheDocument()
    expect(
      queryByRole('button', { name: 'Save Guild' }),
    ).not.toBeInTheDocument()
    expect(
      queryByRole('button', { name: 'Create role' }),
    ).not.toBeInTheDocument()
    expect(queryByLabelText('Edit role Moderators')).not.toBeInTheDocument()
    expect(queryByLabelText('Delete role Moderators')).not.toBeInTheDocument()
  })

  it('deletes the guild after typing its name to confirm', async () => {
    const onClose = vi.fn()
    const { getByRole, getByLabelText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
      onClose,
    })

    // Danger Zone lives in the owner-only block.
    await fireEvent.click(getByRole('button', { name: 'Delete guild' }))
    const dialog = getByRole('dialog', { name: 'Delete guild' })
    const confirmButton = within(dialog).getByRole('button', {
      name: 'Delete guild',
    })

    // Confirm is disabled until the typed name matches exactly.
    expect(confirmButton).toBeDisabled()
    await fireEvent.input(getByLabelText('Type Makers Hub to confirm'), {
      target: { value: 'Makers Hub' },
    })
    expect(confirmButton).not.toBeDisabled()

    await fireEvent.click(confirmButton)

    await waitFor(() => {
      expect(guildState.deleteGuild).toHaveBeenCalledWith('makers-hub')
    })
    await waitFor(() => expect(onClose).toHaveBeenCalled())
    await waitFor(() => expect(goto).toHaveBeenCalledWith('/'))
    expect(toastState.show).toHaveBeenCalledWith({
      variant: 'success',
      message: 'Guild deleted.',
    })
  })

  it('keeps the delete-guild confirm button disabled on a mismatched name', async () => {
    const { getByRole, getByLabelText } = render(GuildSettings, {
      open: true,
      guildSlug: 'makers-hub',
    })

    await fireEvent.click(getByRole('button', { name: 'Delete guild' }))
    const dialog = getByRole('dialog', { name: 'Delete guild' })
    const confirmButton = within(dialog).getByRole('button', {
      name: 'Delete guild',
    })

    await fireEvent.input(getByLabelText('Type Makers Hub to confirm'), {
      target: { value: 'makers hub' },
    })
    expect(confirmButton).toBeDisabled()
    expect(guildState.deleteGuild).not.toHaveBeenCalled()
  })
})
