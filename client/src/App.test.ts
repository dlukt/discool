import { fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError } from '$lib/api'

const { getInviteMetadata, joinGuildByInvite } = vi.hoisted(() => ({
  getInviteMetadata: vi.fn(),
  joinGuildByInvite: vi.fn(),
}))

vi.mock('$lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('$lib/api')>()),
  getInstanceStatus: vi.fn(async () => ({ initialized: true })),
}))
vi.mock('$lib/features/guild/guildApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('$lib/features/guild/guildApi')>()),
  getInviteMetadata,
  joinGuildByInvite,
}))
vi.mock('$lib/features/shell/ShellRoute.svelte', () => ({ default: () => {} }))

import { guildState } from '$lib/features/guild/guildStore.svelte'
import { blockState } from '$lib/features/identity/blockStore.svelte'
import { identityState } from '$lib/features/identity/identityStore.svelte'
import { presenceState } from '$lib/features/members/presenceStore.svelte'
import App from './App.svelte'

function signIn(displayName = 'Bob') {
  identityState.session = {
    token: 'token',
    expiresAt: new Date(Date.now() + 60_000).toISOString(),
    user: {
      id: 'user-bob',
      didKey: 'did:key:z6Mk-bob',
      username: 'bob',
      displayName,
      avatarColor: null,
      avatarUrl: null,
      createdAt: '2026-02-28T00:00:00.000Z',
    },
  }
}

const welcomeScreen = { enabled: false }
const joined = {
  guildSlug: 'lobby',
  guildName: 'Lobby',
  defaultChannelSlug: 'general',
  alreadyMember: false,
  welcomeScreen,
}

describe('App invite flow', () => {
  beforeEach(() => {
    vi.restoreAllMocks()
    getInviteMetadata.mockReset().mockResolvedValue({
      code: 'code-1',
      guildSlug: 'lobby',
      guildName: 'Lobby',
      defaultChannelSlug: 'general',
      welcomeScreen,
    })
    joinGuildByInvite.mockReset().mockResolvedValue(joined)
    vi.spyOn(identityState, 'initialize').mockResolvedValue(undefined)
    vi.spyOn(blockState, 'initialize').mockResolvedValue(undefined)
    vi.spyOn(presenceState, 'ensureConnected').mockReturnValue(undefined)
    vi.spyOn(guildState, 'loadGuilds').mockResolvedValue([])
    identityState.session = null
    window.history.replaceState({}, '', '/?invite=code-1')
  })

  it('opens the guild once the join is through', async () => {
    signIn()
    const historyLength = window.history.length
    render(App)

    await waitFor(() => expect(window.location.pathname).toBe('/lobby/general'))
    await waitFor(() =>
      expect(screen.queryByText(/Joining Lobby/)).not.toBeInTheDocument(),
    )
    expect(window.location.search).toBe('')
    expect(joinGuildByInvite).toHaveBeenCalledExactlyOnceWith('code-1')
    expect(guildState.loadGuilds).toHaveBeenCalledWith(true)
    // Going back must not lead to the invite, which would only join again.
    expect(window.history.length).toBe(historyLength)
  })

  it('joins after signing up, even if the session changes meanwhile', async () => {
    let finishJoin = (_: typeof joined) => {}
    joinGuildByInvite.mockReturnValue(
      new Promise((resolve) => {
        finishJoin = resolve
      }),
    )
    render(App)
    await screen.findByText('Pick a username to join Lobby')
    expect(joinGuildByInvite).not.toHaveBeenCalled()

    signIn()
    await screen.findByText(/Joining Lobby/)
    signIn('Bobby')
    await waitFor(() => expect(joinGuildByInvite).toHaveBeenCalled())
    finishJoin(joined)

    await waitFor(() => expect(window.location.pathname).toBe('/lobby/general'))
    expect(joinGuildByInvite).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['You are banned from this guild', 'You are banned from this guild'],
    ['Something else', 'This invite link is invalid or has expired'],
  ])(
    'answers a join refused with "%s" and joins on retry',
    async (reason, shown) => {
      joinGuildByInvite.mockRejectedValueOnce(
        new ApiError('VALIDATION_ERROR', reason),
      )
      signIn()
      render(App)

      const retry = await screen.findByRole('button', { name: 'Retry join' })
      expect(screen.getByText(shown)).toBeInTheDocument()
      expect(joinGuildByInvite).toHaveBeenCalledTimes(1)
      expect(window.location.search).toBe('?invite=code-1')

      await fireEvent.click(retry)
      await waitFor(() =>
        expect(window.location.pathname).toBe('/lobby/general'),
      )
      expect(joinGuildByInvite).toHaveBeenCalledTimes(2)
    },
  )

  it('leaves the invite alone after cancelling a running join', async () => {
    let finishJoin = (_: typeof joined) => {}
    joinGuildByInvite.mockReturnValue(
      new Promise((resolve) => {
        finishJoin = resolve
      }),
    )
    signIn()
    render(App)
    await screen.findByText(/Joining Lobby/)
    await waitFor(() => expect(joinGuildByInvite).toHaveBeenCalled())

    // Back to where the invite was opened from.
    window.history.replaceState({}, '', '/settings')
    window.dispatchEvent(new PopStateEvent('popstate'))
    finishJoin(joined)
    await new Promise((resolve) => setTimeout(resolve, 20))
    expect(window.location.pathname).toBe('/settings')
  })
})
