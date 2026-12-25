<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
import type { Snippet } from 'svelte'
import type { HTMLImgAttributes } from 'svelte/elements'
import {
  acquireMedia,
  mediaVersion,
  needsAuthenticatedFetch,
} from '$lib/media.svelte'

type Props = Omit<HTMLImgAttributes, 'src' | 'alt'> & {
  src: string
  alt: string
  /** Shown while loading and when the image cannot be loaded. */
  fallback?: Snippet<[{ failed: boolean }]>
}

let { src, alt, fallback, ...rest }: Props = $props()

let objectUrl = $state<string | null>(null)
let failed = $state(false)
let resolved = $derived(needsAuthenticatedFetch(src) ? objectUrl : src)

$effect(() => {
  void mediaVersion(src)
  failed = false
  objectUrl = null
  if (!needsAuthenticatedFetch(src)) return

  let current = true
  const media = acquireMedia(src)
  media.url.then(
    (url) => {
      if (current) objectUrl = url
    },
    () => {
      if (current) failed = true
    },
  )
  return () => {
    current = false
    media.release()
  }
})
</script>

{#if resolved && !failed}
  <img src={resolved} {alt} {...rest} onerror={() => (failed = true)} />
{:else}
  {@render fallback?.({ failed })}
{/if}
