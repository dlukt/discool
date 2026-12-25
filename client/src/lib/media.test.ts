import { beforeEach, describe, expect, it, vi } from 'vitest'

const { apiFetchBlob } = vi.hoisted(() => ({ apiFetchBlob: vi.fn() }))
vi.mock('$lib/api', () => ({ apiFetchBlob, saveBlob: vi.fn() }))

import {
  clearMedia,
  invalidateMedia,
  loadMedia,
  mediaVersion,
} from './media.svelte'

const ICON = '/api/v1/guilds/lobby/icon'

describe('media', () => {
  let nextId = 0
  const revoke = vi.fn()

  beforeEach(() => {
    clearMedia()
    vi.clearAllMocks()
    nextId = 0
    URL.createObjectURL = vi.fn(() => `blob:${++nextId}`)
    URL.revokeObjectURL = revoke
    apiFetchBlob.mockImplementation(async () => new Blob(['x']))
  })

  it('fetches API resources once and shares the object URL', async () => {
    const [first, second] = await Promise.all([
      loadMedia(ICON),
      loadMedia(ICON),
    ])
    expect(first).toBe('blob:1')
    expect(second).toBe(first)
    expect(apiFetchBlob).toHaveBeenCalledTimes(1)
    expect(apiFetchBlob).toHaveBeenCalledWith(ICON)
  })

  it('leaves external URLs alone so the token is never sent elsewhere', async () => {
    const url = 'https://cdn.example.com/api/v1/cat.png'
    await expect(loadMedia(url)).resolves.toBe(url)
    expect(apiFetchBlob).not.toHaveBeenCalled()
  })

  it('refetches after an upload replaces the resource', async () => {
    await loadMedia(ICON)
    const before = mediaVersion(ICON)
    invalidateMedia(ICON)

    expect(mediaVersion(ICON)).toBe(before + 1)
    await expect(loadMedia(ICON)).resolves.toBe('blob:2')
    expect(revoke).toHaveBeenCalledWith('blob:1')
  })

  it('retries after a failed load instead of caching the error', async () => {
    apiFetchBlob.mockRejectedValueOnce(new Error('offline'))
    await expect(loadMedia(ICON)).rejects.toThrow('offline')
    await expect(loadMedia(ICON)).resolves.toBe('blob:1')
  })
})
