import { beforeEach, describe, expect, it, vi } from 'vitest'

const { apiFetchBlob } = vi.hoisted(() => ({ apiFetchBlob: vi.fn() }))
vi.mock('$lib/api', () => ({ apiFetchBlob, saveBlob: vi.fn() }))

import {
  acquireMedia,
  clearMedia,
  invalidateMedia,
  mediaVersion,
} from './media.svelte'

const ICON = '/api/v1/guilds/lobby/icon'
const icon = (index: number) => `/api/v1/guilds/g${index}/icon`
const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

describe('media', () => {
  let nextId = 0
  const revoke = vi.fn()

  beforeEach(async () => {
    clearMedia()
    await settle()
    vi.clearAllMocks()
    nextId = 0
    URL.createObjectURL = vi.fn(() => `blob:${++nextId}`)
    URL.revokeObjectURL = revoke
    apiFetchBlob.mockImplementation(async () => new Blob(['x']))
  })

  it('fetches API resources once and shares the object URL', async () => {
    const first = acquireMedia(ICON)
    const second = acquireMedia(ICON)
    expect(await first.url).toBe('blob:1')
    expect(await second.url).toBe('blob:1')
    expect(apiFetchBlob).toHaveBeenCalledTimes(1)
    first.release()
    second.release()
  })

  it('leaves external URLs alone so the token is never sent elsewhere', async () => {
    const url = 'https://cdn.example.com/api/v1/cat.png'
    await expect(acquireMedia(url).url).resolves.toBe(url)
    expect(apiFetchBlob).not.toHaveBeenCalled()
  })

  it('never revokes URLs that are still in use, however many there are', async () => {
    const handles = Array.from({ length: 250 }, (_, i) => acquireMedia(icon(i)))
    await Promise.all(handles.map((handle) => handle.url))
    await settle()
    expect(revoke).not.toHaveBeenCalled()

    for (const handle of handles) handle.release()
    await settle()
    // Back to the cache limit, least recently used first.
    expect(revoke).toHaveBeenCalledTimes(50)
    expect(revoke).toHaveBeenCalledWith('blob:1')
    expect(revoke).not.toHaveBeenCalledWith('blob:250')
  })

  it('refetches after an upload and keeps the old image until it is released', async () => {
    const before = acquireMedia(ICON)
    await before.url
    const version = mediaVersion(ICON)
    invalidateMedia(ICON)
    await settle()
    expect(mediaVersion(ICON)).toBe(version + 1)
    expect(revoke).not.toHaveBeenCalled()

    const after = acquireMedia(ICON)
    await expect(after.url).resolves.toBe('blob:2')
    before.release()
    await settle()
    expect(revoke).toHaveBeenCalledExactlyOnceWith('blob:1')
    after.release()
  })

  it('retries after a failed load instead of caching the error', async () => {
    apiFetchBlob.mockRejectedValueOnce(new Error('offline'))
    await expect(acquireMedia(ICON).url).rejects.toThrow('offline')
    await expect(acquireMedia(ICON).url).resolves.toBe('blob:1')
  })
})
