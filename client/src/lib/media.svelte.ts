import { apiFetchBlob, saveBlob } from '$lib/api'

// Icons, avatars and attachments sit behind the bearer token, which `<img src>`
// and plain links cannot send. Fetch them here and hand out object URLs.
const AUTHENTICATED_PREFIX = '/api/v1/'
const MAX_CACHED_URLS = 200

type Entry = {
  objectUrl: Promise<string>
  /** Mounted images using this URL. It must not be revoked before they let go. */
  users: number
  /** Removed from the cache; revoke as soon as nobody uses it. */
  retired: boolean
}

export type MediaHandle = {
  url: Promise<string>
  release: () => void
}

const cache = new Map<string, Entry>()
const versions = $state<Record<string, number>>({})

export function needsAuthenticatedFetch(url: string): boolean {
  return url.startsWith(AUTHENTICATED_PREFIX)
}

function revokeIfUnused(entry: Entry): void {
  if (!entry.retired || entry.users > 0) return
  entry.objectUrl.then(URL.revokeObjectURL).catch(() => {})
}

function retire(url: string): void {
  const entry = cache.get(url)
  if (!entry) return
  cache.delete(url)
  entry.retired = true
  revokeIfUnused(entry)
}

/** Drops the least recently used entries that no mounted image needs. */
function trimCache(): void {
  for (const [url, entry] of [...cache]) {
    if (cache.size <= MAX_CACHED_URLS) return
    if (entry.users === 0) retire(url)
  }
}

function lookUp(url: string): Entry {
  const cached = cache.get(url)
  if (cached) {
    // Re-insert so the map stays ordered by last use.
    cache.delete(url)
    cache.set(url, cached)
    return cached
  }

  const entry: Entry = {
    objectUrl: apiFetchBlob(url).then((blob) => URL.createObjectURL(blob)),
    users: 0,
    retired: false,
  }
  cache.set(url, entry)
  entry.objectUrl.catch(() => {
    if (cache.get(url) === entry) cache.delete(url)
  })
  return entry
}

/** Resolves `url` to something `<img>` can show until `release` is called. */
export function acquireMedia(url: string): MediaHandle {
  if (!needsAuthenticatedFetch(url)) {
    return { url: Promise.resolve(url), release: () => {} }
  }

  const entry = lookUp(url)
  entry.users += 1
  let released = false
  return {
    url: entry.objectUrl,
    release: () => {
      if (released) return
      released = true
      entry.users -= 1
      revokeIfUnused(entry)
      trimCache()
    },
  }
}

/** Reactive counter that changes when the resource behind `url` is replaced. */
export function mediaVersion(url: string): number {
  return versions[url] ?? 0
}

/** Icon and avatar URLs stay the same across uploads, so refetch explicitly. */
export function invalidateMedia(url: string | null | undefined): void {
  if (!url) return
  retire(url)
  versions[url] = (versions[url] ?? 0) + 1
}

/** Forget everything, e.g. when the signed-in user changes. */
export function clearMedia(): void {
  for (const url of [...cache.keys()]) retire(url)
}

export async function downloadMedia(
  url: string,
  filename: string,
): Promise<void> {
  saveBlob(await apiFetchBlob(url), filename)
}
