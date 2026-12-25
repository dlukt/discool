import { describe, expect, it } from 'vitest'
import { toDmConversation } from './types'

describe('toDmConversation', () => {
  const participant = { user_id: 'user-2', username: 'bob' }

  it('takes over the avatar of the other participant', () => {
    const avatarUrl = '/api/v1/users/user-2/avatar?v=1'
    expect(
      toDmConversation({
        dm_slug: 'dm-1',
        participant: { ...participant, avatar_url: avatarUrl },
      })?.participant.avatarUrl,
    ).toBe(avatarUrl)
    expect(
      toDmConversation({ dm_slug: 'dm-1', participant })?.participant.avatarUrl,
    ).toBeNull()
  })
})
