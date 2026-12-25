import { fireEvent, render, within } from '@testing-library/svelte'
import { describe, expect, it, vi } from 'vitest'
import { setSessionToken } from '$lib/api'
import MessageBubble from './MessageBubble.svelte'
import type { ChatMessage } from './types'

function makeMessage(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: 'message-1',
    guildSlug: 'lobby',
    channelSlug: 'general',
    authorUserId: 'user-1',
    authorUsername: 'alice',
    authorDisplayName: 'Alice',
    authorAvatarColor: '#3366ff',
    authorAvatarUrl: null,
    authorRoleColor: '#3366ff',
    content: 'hello',
    isSystem: false,
    createdAt: '2026-02-28T00:00:00Z',
    updatedAt: '2026-02-28T00:00:00Z',
    optimistic: false,
    attachments: [],
    reactions: [],
    embeds: [],
    ...overrides,
  }
}

describe('MessageBubble', () => {
  it('shows the uploaded avatar of the author, or else the initial', async () => {
    const { getByTestId, rerender } = render(MessageBubble, {
      message: makeMessage({ authorAvatarUrl: 'https://cdn.test/alice.png' }),
      currentUserId: 'user-2',
    })

    const avatar = getByTestId('message-avatar-message-1')
    const image = avatar.querySelector('img')
    expect(image).toHaveAttribute('src', 'https://cdn.test/alice.png')

    // E.g. an author who no longer shares a guild with the reader.
    if (image) await fireEvent.error(image)
    expect(avatar.querySelector('img')).toBeNull()
    expect(avatar).toHaveTextContent('A')

    await rerender({ message: makeMessage() })
    expect(avatar).toHaveTextContent('A')
  })

  it('renders edited label when updated_at differs from created_at', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({ updatedAt: '2026-02-28T00:00:05Z' }),
      currentUserId: 'user-1',
    })

    expect(getByTestId('message-edited-message-1')).toBeInTheDocument()
  })

  it('supports context-menu keyboard flow for edit/delete own message', async () => {
    const onEditRequest = vi.fn()
    const onDeleteRequest = vi.fn()
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage(),
      currentUserId: 'user-1',
      onEditRequest,
      onDeleteRequest,
    })

    const row = getByTestId('message-row-message-1')
    await fireEvent.keyDown(row, { key: 'ContextMenu' })
    const editMenu = getByTestId('message-context-menu-message-1')
    await fireEvent.click(
      within(editMenu).getByRole('menuitem', { name: 'Edit' }),
    )
    expect(onEditRequest).toHaveBeenCalledTimes(1)

    await fireEvent.keyDown(row, { key: 'ContextMenu' })
    const deleteMenu = getByTestId('message-context-menu-message-1')
    await fireEvent.click(
      within(deleteMenu).getByRole('menuitem', { name: 'Delete message' }),
    )
    expect(onDeleteRequest).toHaveBeenCalledTimes(1)
  })

  it('opens emoji picker and emits selected emoji reaction', async () => {
    const onReactRequest = vi.fn()
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage(),
      currentUserId: 'user-1',
      onReactRequest,
    })

    await fireEvent.click(getByTestId('message-react-button-message-1'))
    expect(getByTestId('message-reaction-picker-message-1')).toBeInTheDocument()

    await fireEvent.click(
      getByTestId('message-reaction-picker-option-message-1-0'),
    )
    expect(onReactRequest).toHaveBeenCalledWith(
      expect.objectContaining({ id: 'message-1' }),
      '😀',
    )
  })

  it('clicking a reaction badge toggles that emoji', async () => {
    const onReactRequest = vi.fn()
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        reactions: [
          { emoji: '🎉', count: 3, reacted: true },
          { emoji: '👍', count: 1, reacted: false },
        ],
      }),
      currentUserId: 'user-1',
      onReactRequest,
    })

    await fireEvent.click(getByTestId('message-reaction-badge-message-1-0'))
    expect(onReactRequest).toHaveBeenCalledWith(
      expect.objectContaining({ id: 'message-1' }),
      '🎉',
    )
  })

  it('offers report but not edit/delete on messages by others', () => {
    const { getByRole, queryByRole } = render(MessageBubble, {
      message: makeMessage(),
      currentUserId: 'user-2',
    })

    expect(
      queryByRole('button', { name: 'Edit message' }),
    ).not.toBeInTheDocument()
    expect(
      queryByRole('button', { name: 'Delete message' }),
    ).not.toBeInTheDocument()
    // Replies are not implemented, so nothing should pretend they are.
    expect(
      queryByRole('button', { name: 'Reply to message' }),
    ).not.toBeInTheDocument()
    expect(getByRole('button', { name: 'Report message' })).toBeEnabled()
  })

  it('enables delete for moderators on non-owned messages', async () => {
    const onDeleteRequest = vi.fn()
    const { getByRole } = render(MessageBubble, {
      message: makeMessage(),
      currentUserId: 'user-2',
      hasManageMessagesPermission: true,
      onDeleteRequest,
    })

    const deleteButton = getByRole('button', { name: 'Delete message' })
    expect(deleteButton).toBeEnabled()
    await fireEvent.click(deleteButton)
    expect(onDeleteRequest).toHaveBeenCalledWith(
      expect.objectContaining({ id: 'message-1' }),
    )
  })

  it('emits report callbacks for non-owned messages', async () => {
    const onReportRequest = vi.fn()
    const { getByRole, getByTestId } = render(MessageBubble, {
      message: makeMessage(),
      currentUserId: 'user-2',
      onReportRequest,
    })

    await fireEvent.click(getByRole('button', { name: 'Report message' }))
    expect(onReportRequest).toHaveBeenCalledWith(
      expect.objectContaining({ id: 'message-1' }),
    )

    const row = getByTestId('message-row-message-1')
    await fireEvent.keyDown(row, { key: 'ContextMenu' })
    await fireEvent.click(
      within(getByTestId('message-context-menu-message-1')).getByRole(
        'menuitem',
        {
          name: 'Report',
        },
      ),
    )
    expect(onReportRequest).toHaveBeenCalledTimes(2)
  })

  it('renders image and file attachments with fullscreen preview', async () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        content: '',
        attachments: [
          {
            id: 'att-image',
            storageKey: 'attachment-image.png',
            originalFilename: 'image.png',
            mimeType: 'image/png',
            sizeBytes: 2048,
            isImage: true,
            url: '/image.png',
          },
          {
            id: 'att-file',
            storageKey: 'attachment-file.pdf',
            originalFilename: 'doc.pdf',
            mimeType: 'application/pdf',
            sizeBytes: 4096,
            isImage: false,
            url: '/doc.pdf',
          },
        ],
      }),
      currentUserId: 'user-1',
    })

    expect(
      getByTestId('message-attachment-image-message-1-0'),
    ).toBeInTheDocument()
    expect(
      getByTestId('message-attachment-file-message-1-1'),
    ).toBeInTheDocument()

    await fireEvent.click(getByTestId('message-attachment-image-message-1-0'))
    expect(getByTestId('message-image-preview-message-1')).toBeInTheDocument()
  })

  it('renders markdown syntax and safe autolinks', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        content:
          '**bold** *italic* ~~strike~~ `inline`\n> quote\n\n```ts\nconst answer = 42\n```\nhttps://example.com',
      }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.querySelector('strong')?.textContent).toBe('bold')
    expect(content.querySelector('em')?.textContent).toBe('italic')
    expect(content.querySelector('del')?.textContent).toBe('strike')
    expect(content.querySelector('blockquote')).toBeInTheDocument()
    expect(content.querySelector('pre code.hljs')).toBeInTheDocument()
    const link = content.querySelector('a') as HTMLAnchorElement | null
    expect(link).not.toBeNull()
    expect(link?.getAttribute('href')).toBe('https://example.com')
    expect(link?.getAttribute('rel')).toContain('noopener')
  })

  it.each([
    'if a < b && c > d',
    `it's "quoted"`,
    'typed &lt;b&gt; &amp; &#39; &copy;',
    '<b>bold</b> <i>italic</i>',
    '<img src="/x.png" onerror="alert(1)">',
    '<script>alert(1)</script>',
    '<style>body { display: none }</style>',
    '<form action="/logout"><button>Click</button></form>',
    '<!-- comment -->',
    '<svg onload=alert(1)>',
    '<div',
  ])('shows %s exactly as typed', (typed) => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({ content: typed }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.textContent?.trim()).toBe(typed)
    // One paragraph of text and nothing the author could have injected.
    expect(content.querySelectorAll('*')).toHaveLength(1)
    expect(content.querySelector('p')).toBeInTheDocument()
  })

  it('shows HTML as text inside every kind of markdown block', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        content:
          '# <u>h</u>\n> <u>quote</u>\n\n- <u>item</u>\n\n| <u>th</u> |\n|-|\n| <u>td</u> |\n\n**<u>strong</u>** [<u>link</u>](https://example.com)',
      }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.querySelector('u')).toBeNull()
    for (const [selector, text] of [
      ['h1', '<u>h</u>'],
      ['blockquote', '<u>quote</u>'],
      ['li', '<u>item</u>'],
      ['th', '<u>th</u>'],
      ['td', '<u>td</u>'],
      ['strong', '<u>strong</u>'],
      ['a', '<u>link</u>'],
    ]) {
      expect(content.querySelector(selector)?.textContent?.trim()).toBe(text)
    }
  })

  it('keeps line breaks and markdown between HTML tags', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({ content: '<div>\n**bold**\n</div>' }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.querySelectorAll('br')).toHaveLength(2)
    expect(content.querySelector('strong')?.textContent).toBe('bold')
  })

  it('drops the backslash of an escaped character', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({ content: '\\<b> \\*not italic\\* \\&lt;' }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.textContent?.trim()).toBe('<b> *not italic* &lt;')
    expect(content.querySelector('em')).toBeNull()
  })

  it('shows code and links with special characters as typed', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        content:
          '`a -> &lt;b&gt;`\n\n```\nfn f() -> Vec<u8> { "&amp;" }\n```\n\nhttps://example.com/?a=1&b=2',
      }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.querySelector('p code')?.textContent).toBe('a -> &lt;b&gt;')
    expect(content.querySelector('pre code')?.textContent?.trim()).toBe(
      'fn f() -> Vec<u8> { "&amp;" }',
    )
    const link = content.querySelector('a')
    expect(link?.getAttribute('href')).toBe('https://example.com/?a=1&b=2')
    expect(link?.textContent).toBe('https://example.com/?a=1&b=2')
  })

  it('ignores unsafe code fence language attributes', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        content:
          '```" onmouseover="alert(1)\nconst answer = 42\n```\nhttps://example.com',
      }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    const codeBlock = content.querySelector('pre code')
    expect(codeBlock).toBeInTheDocument()
    expect(codeBlock?.getAttribute('class')).toBe('hljs')
    expect(content.querySelector('[onmouseover]')).toBeNull()
  })

  it('does not create clickable links or thumbnails for local/private URLs', () => {
    const { getByTestId } = render(MessageBubble, {
      message: makeMessage({
        content: 'http://127.0.0.1/admin',
        embeds: [
          {
            id: 'embed-local',
            url: 'http://127.0.0.1/admin',
            domain: '127.0.0.1',
            title: 'Local admin',
            description: null,
            thumbnailUrl: 'http://[::1]/thumb.png',
          },
        ],
      }),
      currentUserId: 'user-1',
    })

    const content = getByTestId('message-content-message-1')
    expect(content.querySelector('a')).toBeNull()

    const card = getByTestId('message-embed-card-message-1-0')
    expect(card.querySelector('a')).toBeNull()
    expect(card.querySelector('img')).toBeNull()
    expect(card).toHaveTextContent('Local admin')
  })

  it('renders compact embed cards and tolerates missing fields', () => {
    const { getByTestId, queryByTestId } = render(MessageBubble, {
      message: makeMessage({
        embeds: [
          {
            id: 'embed-1',
            url: 'https://example.com/post',
            domain: 'example.com',
            title: 'Example Post',
            description: 'Description',
            thumbnailUrl: 'https://example.com/thumb.png',
          },
          {
            id: 'embed-2',
            url: 'https://example.com/empty',
            domain: 'example.com',
            title: null,
            description: null,
            thumbnailUrl: null,
          },
        ],
      }),
      currentUserId: 'user-1',
    })

    const firstCard = getByTestId('message-embed-card-message-1-0')
    expect(firstCard).toBeInTheDocument()
    const firstLink = firstCard.querySelector('a') as HTMLAnchorElement | null
    expect(firstLink?.getAttribute('href')).toBe('https://example.com/post')
    expect(firstLink?.getAttribute('rel')).toContain('noopener')
    expect(firstCard.querySelector('img')).toBeNull()
    expect(queryByTestId('message-embed-card-message-1-1')).toBeInTheDocument()
  })

  it('fetches same-origin embed thumbnails with the session token', async () => {
    const path =
      '/api/v1/guilds/lobby/channels/general/embed-thumbnails/embed-1'
    const fetch = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValue(
        new Response('image', { headers: { 'content-type': 'image/png' } }),
      )
    const createObjectURL = vi
      .spyOn(URL, 'createObjectURL')
      .mockReturnValue('blob:thumbnail')
    setSessionToken('preview-session')
    try {
      const { findByRole } = render(MessageBubble, {
        message: makeMessage({
          embeds: [
            {
              id: 'embed-1',
              url: 'https://example.com/post',
              domain: 'example.com',
              title: 'Example Post',
              description: null,
              thumbnailUrl: path,
            },
          ],
        }),
      })
      const image = await findByRole('img', { name: 'Example Post' })
      expect(image).toHaveAttribute('src', 'blob:thumbnail')
      expect(fetch).toHaveBeenCalledExactlyOnceWith(path, {
        headers: new Headers({ authorization: 'Bearer preview-session' }),
      })
    } finally {
      setSessionToken(null)
      fetch.mockRestore()
      createObjectURL.mockRestore()
    }
  })
})
