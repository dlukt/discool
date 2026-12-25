import { fireEvent, render, waitFor } from '@testing-library/svelte'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { voiceState, guildState, toastState, createVoiceKick } = vi.hoisted(
  () => ({
    voiceState: {
      status: 'connected',
      isMuted: false,
      isDeafened: false,
      activeChannelParticipants: vi.fn(() => [
        {
          userId: 'user-2',
          username: 'bob',
          displayName: 'Bob',
          avatarColor: '#3366ff',
          audioStreamId: 'stream-2',
          isMuted: false,
          isDeafened: false,
          isSpeaking: false,
          volumePercent: 100,
          volumeScalar: 1,
        },
      ]),
      setParticipantVolume: vi.fn(),
      toggleMute: vi.fn(),
      disconnect: vi.fn(),
    },
    guildState: {
      bySlug: vi.fn(() => ({ isOwner: false })),
      memberRoleDataForGuild: vi.fn((_guildSlug: string) => ({
        members: [{ userId: 'user-1', roleIds: ['role-mod'] }],
        roles: [
          { id: 'role-everyone', permissionsBitflag: 0, isDefault: true },
          { id: 'role-mod', permissionsBitflag: 1 << 7, isDefault: false },
        ],
      })),
    },
    toastState: { show: vi.fn() },
    createVoiceKick: vi.fn(async () => ({})),
  }),
)

vi.mock('./voiceStore.svelte', () => ({ voiceState }))
vi.mock('$lib/features/guild/guildStore.svelte', () => ({ guildState }))
vi.mock('$lib/features/identity/identityStore.svelte', () => ({
  identityState: { session: { user: { id: 'user-1' } } },
}))
vi.mock('$lib/features/moderation/moderationApi', () => ({ createVoiceKick }))
vi.mock('$lib/feedback/toastStore.svelte', () => ({ toastState }))

import VoiceDock from './VoiceDock.svelte'

const props = {
  guildSlug: 'lobby',
  channelSlug: 'stand-up',
  guildName: 'Lobby',
  channelName: 'Stand-up',
}

async function openParticipant(getByTestId: (id: string) => HTMLElement) {
  await fireEvent.click(getByTestId('voice-bar-toggle-participants'))
  await fireEvent.click(getByTestId('voice-participant-toggle-user-2'))
}

describe('VoiceDock', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    voiceState.status = 'connected'
  })

  it('names the call and disconnects', async () => {
    const { getByTestId } = render(VoiceDock, props)
    expect(getByTestId('voice-bar-channel')).toHaveTextContent('#Stand-up')
    expect(getByTestId('voice-bar-guild')).toHaveTextContent('Lobby')

    await fireEvent.click(getByTestId('voice-bar-disconnect'))
    expect(voiceState.disconnect).toHaveBeenCalledTimes(1)
  })

  it('shows reconnecting and connection-lost states', () => {
    voiceState.status = 'retrying'
    const retrying = render(VoiceDock, props)
    expect(retrying.getByTestId('voice-bar-status')).toHaveTextContent(
      'Reconnecting...',
    )
    retrying.unmount()

    voiceState.status = 'failed'
    const failed = render(VoiceDock, props)
    expect(failed.getByTestId('voice-bar-status')).toHaveTextContent(
      'Connection lost',
    )
  })

  it('toggles the participants and adjusts their volume', async () => {
    const { getByTestId, queryByTestId } = render(VoiceDock, props)
    expect(queryByTestId('voice-panel')).not.toBeInTheDocument()

    await openParticipant(getByTestId)
    await fireEvent.input(
      getByTestId('voice-participant-volume-slider-user-2'),
      { target: { value: '145' } },
    )
    expect(voiceState.setParticipantVolume).toHaveBeenCalledWith('user-2', 145)

    await fireEvent.click(getByTestId('voice-bar-toggle-participants'))
    expect(queryByTestId('voice-panel')).not.toBeInTheDocument()
  })

  it('offers kicking only with the permission in the guild of the call', async () => {
    guildState.memberRoleDataForGuild.mockReturnValueOnce({
      members: [{ userId: 'user-1', roleIds: [] }],
      roles: [{ id: 'role-mod', permissionsBitflag: 1 << 7, isDefault: false }],
    })
    const { getByTestId, queryByTestId } = render(VoiceDock, props)
    await openParticipant(getByTestId)

    expect(guildState.memberRoleDataForGuild).toHaveBeenCalledWith('lobby')
    expect(
      queryByTestId('voice-participant-kick-user-2'),
    ).not.toBeInTheDocument()
  })

  it.each([
    ['channel', { channelSlug: 'games', channelName: 'Games' }],
    ['guild', { guildSlug: 'workshop', guildName: 'Workshop' }],
  ])(
    'drops the kick dialog when the call moves to another %s',
    async (_name, change) => {
      const { getByTestId, queryByTestId, rerender } = render(VoiceDock, props)
      await openParticipant(getByTestId)
      await fireEvent.click(getByTestId('voice-participant-kick-user-2'))
      await fireEvent.input(getByTestId('voice-kick-reason-input'), {
        target: { value: 'meant for the first call' },
      })

      // The same user can be in both, connected twice.
      await rerender({ ...props, ...change })
      expect(queryByTestId('voice-kick-dialog')).not.toBeInTheDocument()

      await fireEvent.click(getByTestId('voice-participant-kick-user-2'))
      expect(getByTestId('voice-kick-reason-input')).toHaveValue('')
    },
  )

  it('requires a reason to kick and shows the success toast', async () => {
    const { getByTestId, getByText, queryByTestId } = render(VoiceDock, props)
    await openParticipant(getByTestId)
    await fireEvent.click(getByTestId('voice-participant-kick-user-2'))
    expect(getByTestId('voice-kick-dialog')).toBeInTheDocument()

    await fireEvent.click(getByTestId('voice-kick-submit-button'))
    expect(getByText('Reason is required.')).toBeInTheDocument()
    expect(createVoiceKick).not.toHaveBeenCalled()

    await fireEvent.input(getByTestId('voice-kick-reason-input'), {
      target: { value: 'disruptive behavior' },
    })
    await fireEvent.click(getByTestId('voice-kick-submit-button'))

    await waitFor(() => {
      expect(queryByTestId('voice-kick-dialog')).not.toBeInTheDocument()
    })
    expect(createVoiceKick).toHaveBeenCalledWith('lobby', {
      targetUserId: 'user-2',
      channelSlug: 'stand-up',
      reason: 'disruptive behavior',
    })
    expect(toastState.show).toHaveBeenCalledWith({
      variant: 'success',
      message: 'User kicked from voice',
    })
  })
})
