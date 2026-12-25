<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import { onMount, type Snippet, tick } from 'svelte'
import { portal } from '$lib/portal'
import Icon from './Icon.svelte'

const FOCUSABLE =
  'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])'

const SIZE_CLASS = {
  sm: 'max-w-[440px]',
  md: 'max-w-xl',
  lg: 'max-w-3xl',
} as const

type Props = {
  title: string
  /** Accessible dialog name; defaults to the visible title. */
  label?: string
  description?: string
  size?: keyof typeof SIZE_CLASS
  closeLabel?: string
  testid?: string
  onclose: () => void
  children: Snippet
  /** Right-aligned action row below the scrolling body. */
  footer?: Snippet
}

let {
  title,
  label,
  description,
  size = 'sm',
  closeLabel = 'Close',
  testid,
  onclose,
  children,
  footer,
}: Props = $props()

let dialog = $state<HTMLDivElement | null>(null)

onMount(() => {
  const opener = document.activeElement
  void tick().then(() => {
    if (!dialog || dialog.contains(document.activeElement)) return
    dialog.focus()
  })
  return () => {
    if (opener instanceof HTMLElement && opener.isConnected) opener.focus()
  }
})

function handleKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    onclose()
    return
  }
  if (event.key !== 'Tab' || !dialog) return
  const focusable = [...dialog.querySelectorAll<HTMLElement>(FOCUSABLE)]
  const first = focusable[0]
  const last = focusable.at(-1)
  if (!first || !last) return
  const active = document.activeElement
  if (event.shiftKey && (active === first || active === dialog)) {
    event.preventDefault()
    last.focus()
  } else if (!event.shiftKey && active === last) {
    event.preventDefault()
    first.focus()
  }
}
</script>

<div
  {@attach portal}
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 motion-safe:animate-in motion-safe:fade-in motion-safe:duration-150"
  role="presentation"
  onpointerdown={(event) => {
    if (event.target === event.currentTarget) onclose()
  }}
>
  <div
    bind:this={dialog}
    class={`flex max-h-[90dvh] w-full flex-col overflow-hidden rounded-xl border bg-popover shadow-2xl outline-none motion-safe:animate-in motion-safe:zoom-in-95 motion-safe:duration-150 ${SIZE_CLASS[size]}`}
    role="dialog"
    aria-modal="true"
    aria-label={label ?? title}
    tabindex="-1"
    data-testid={testid}
    onkeydown={handleKeydown}
  >
    <header class="flex items-start justify-between gap-4 px-6 pt-5 pb-4">
      <div class="min-w-0">
        <h2 class="text-xl font-bold text-heading">{title}</h2>
        {#if description}
          <p class="mt-1 text-sm text-muted-foreground">{description}</p>
        {/if}
      </div>
      <button
        type="button"
        class="icon-btn -mr-2"
        aria-label={closeLabel}
        onclick={onclose}
      >
        <Icon name="close" />
      </button>
    </header>
    <div class="min-h-0 flex-1 overflow-y-auto px-6 pb-6">
      {@render children()}
    </div>
    {#if footer}
      <footer class="flex justify-end gap-2 border-t bg-black/10 px-6 py-4">
        {@render footer()}
      </footer>
    {/if}
  </div>
</div>
