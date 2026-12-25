<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { type IconName, icons } from './icons'

type Props = {
  name: IconName
  class?: string
}

let { name, class: className = 'size-5' }: Props = $props()
</script>

<svg
  viewBox="0 0 24 24"
  fill="currentColor"
  class={`shrink-0 ${className}`}
  aria-hidden="true"
>
  <path d={icons[name]} />
</svg>
