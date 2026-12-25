import { fireEvent, render } from '@testing-library/svelte'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { dmState } = vi.hoisted(() => ({
  dmState: {
    conversations: [] as Array<Record<string, unknown>>,
    ensureLoaded: vi.fn(async () => {}),
  },
}))

vi.mock('@mateothegreat/svelte5-router', () => ({ route: () => undefined }))
vi.mock('./dmStore.svelte', () => ({ dmState }))

import DMList from './DMList.svelte'

function conversation(slug: string, displayName: string, unread: boolean) {
  return {
    dmSlug: slug,
    participant: {
      userId: `user-${slug}`,
      username: displayName.toLowerCase(),
      displayName,
      avatarColor: '#22aa88',
      avatarUrl: `https://cdn.test/${slug}.png`,
    },
    lastMessagePreview: `Hi from ${displayName}`,
    hasUnreadActivity: unread,
  }
}

describe('DMList', () => {
  beforeEach(() => {
    dmState.conversations = [
      conversation('dm-1', 'Bob', false),
      conversation('dm-2', 'Mira', true),
    ]
  })

  it('links conversations and marks the open and unread ones', () => {
    const { getByTestId, queryByTestId } = render(DMList, { activeDm: 'dm-1' })

    const open = getByTestId('dm-list-item-dm-1')
    expect(open).toHaveAttribute('href', '/dm/dm-1')
    expect(open).toHaveAttribute('aria-current', 'page')
    expect(open.querySelector('img')).toHaveAttribute(
      'src',
      'https://cdn.test/dm-1.png',
    )
    expect(queryByTestId('dm-unread-badge-dm-1')).not.toBeInTheDocument()

    const unread = getByTestId('dm-list-item-dm-2')
    expect(unread).not.toHaveAttribute('aria-current')
    expect(unread).toHaveTextContent('Hi from Mira')
    expect(getByTestId('dm-unread-badge-dm-2')).toBeInTheDocument()
  })

  it('explains how to start a conversation when there are none', async () => {
    dmState.conversations = []
    const onFindConversation = vi.fn()
    const { getByRole, getByTestId } = render(DMList, {
      activeDm: null,
      onFindConversation,
    })

    expect(getByTestId('dm-list-empty')).toBeInTheDocument()
    await fireEvent.click(
      getByRole('button', { name: 'Find or start a conversation' }),
    )
    expect(onFindConversation).toHaveBeenCalledTimes(1)
  })
})
