<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import type { HTMLAttributes } from 'svelte/elements'
import MediaImage from './MediaImage.svelte'

const FALLBACK_COLOR = '#99aab5'

const SIZE_CLASS = {
  xs: 'size-5 text-[10px]',
  sm: 'size-8 text-sm',
  md: 'size-10 text-base',
  lg: 'size-20 text-3xl',
} as const

type Props = HTMLAttributes<HTMLSpanElement> & {
  name: string
  color?: string | null
  src?: string | null
  size?: keyof typeof SIZE_CLASS
  class?: string
}

let {
  name,
  color,
  src = null,
  size = 'sm',
  class: className = '',
  ...rest
}: Props = $props()

let initial = $derived(name.trim().charAt(0).toUpperCase() || '?')
let background = $derived(color || FALLBACK_COLOR)
let ink = $derived(readableInk(background))

/** Black or white, whichever reads better on the user's chosen colour. */
function readableInk(hex: string): string {
  const match = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex)
  if (!match) return '#000'
  const [r, g, b] = match.slice(1).map((part) => {
    const channel = Number.parseInt(part, 16) / 255
    return channel <= 0.04045
      ? channel / 12.92
      : ((channel + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.3 ? '#000' : '#fff'
}
</script>

<span
  class={`inline-flex shrink-0 items-center justify-center overflow-hidden rounded-full font-semibold select-none ${SIZE_CLASS[size]} ${className}`}
  style={`background-color: ${background}; color: ${ink};`}
  aria-hidden="true"
  {...rest}
>
  {#if src}
    <MediaImage {src} alt="" class="size-full object-cover">
      {#snippet fallback()}{initial}{/snippet}
    </MediaImage>
  {:else}
    {initial}
  {/if}
</span>
