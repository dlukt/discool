import { apiFetchBlob, saveBlob } from '$lib/api'

// Icons, avatars and attachments sit behind the bearer token, which `<img src>`
// and plain links cannot send. Fetch them here and hand out object URLs.
const AUTHENTICATED_PREFIX = '/api/v1/'
const MAX_CACHED_URLS = 200

const cache = new Map<string, Promise<string>>()
const versions = $state<Record<string, number>>({})

export function needsAuthenticatedFetch(url: string): boolean {
  return url.startsWith(AUTHENTICATED_PREFIX)
}

function drop(url: string): void {
  const entry = cache.get(url)
  if (!entry) return
  cache.delete(url)
  entry.then(URL.revokeObjectURL).catch(() => {})
}

export function loadMedia(url: string): Promise<string> {
  if (!needsAuthenticatedFetch(url)) return Promise.resolve(url)

  const cached = cache.get(url)
  if (cached) {
    // Re-insert so the map stays ordered by last use.
    cache.delete(url)
    cache.set(url, cached)
    return cached
  }

  const pending = apiFetchBlob(url).then((blob) => URL.createObjectURL(blob))
  cache.set(url, pending)
  pending.catch(() => {
    if (cache.get(url) === pending) cache.delete(url)
  })

  const oldest = cache.keys().next().value
  if (cache.size > MAX_CACHED_URLS && oldest !== undefined) drop(oldest)
  return pending
}

/** Reactive counter that changes when the resource behind `url` is replaced. */
export function mediaVersion(url: string): number {
  return versions[url] ?? 0
}

/** Icon and avatar URLs stay the same across uploads, so refetch explicitly. */
export function invalidateMedia(url: string | null | undefined): void {
  if (!url) return
  drop(url)
  versions[url] = (versions[url] ?? 0) + 1
}

/** Forget everything, e.g. when the signed-in user changes. */
export function clearMedia(): void {
  for (const url of [...cache.keys()]) drop(url)
}

export async function downloadMedia(
  url: string,
  filename: string,
): Promise<void> {
  saveBlob(await apiFetchBlob(url), filename)
}
