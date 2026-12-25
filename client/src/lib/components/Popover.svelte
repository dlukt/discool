<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import type { Snippet } from 'svelte'
import type { Attachment } from 'svelte/attachments'
import { portal } from '$lib/portal'

const VIEWPORT_MARGIN_PX = 8

type Props = {
  /** Viewport coordinates of the anchor point. */
  x: number
  y: number
  /** Which horizontal edge of the popover sits on `x`. */
  align?: 'start' | 'end'
  role?: 'menu' | 'dialog'
  label: string
  testid?: string
  class?: string
  onclose: () => void
  children: Snippet
}

let {
  x,
  y,
  align = 'start',
  role = 'menu',
  label,
  testid,
  class: className = 'min-w-48 p-2',
  onclose,
  children,
}: Props = $props()

let root = $state<HTMLDivElement | null>(null)

function menuItems(): HTMLElement[] {
  return [
    ...(root?.querySelectorAll<HTMLElement>(
      '[role="menuitem"]:not([disabled])',
    ) ?? []),
  ]
}

// Keep the popover on screen, also when a section inside it expands.
const place: Attachment<HTMLElement> = (node) => {
  const position = () => {
    // Layout size: the opening animation must not affect the measurement.
    const { offsetWidth: width, offsetHeight: height } = node
    const left = align === 'end' ? x - width : x
    const maxLeft = window.innerWidth - width - VIEWPORT_MARGIN_PX
    const maxTop = window.innerHeight - height - VIEWPORT_MARGIN_PX
    node.style.left = `${Math.max(VIEWPORT_MARGIN_PX, Math.min(left, maxLeft))}px`
    node.style.top = `${Math.max(VIEWPORT_MARGIN_PX, Math.min(y, maxTop))}px`
  }
  position()
  if (typeof ResizeObserver === 'undefined') return
  const observer = new ResizeObserver(position)
  observer.observe(node)
  return () => observer.disconnect()
}

const holdFocus: Attachment<HTMLElement> = (node) => {
  const opener = document.activeElement
  node.focus({ preventScroll: true })
  return () => {
    const active = document.activeElement
    const focusIsLost = active === document.body || node.contains(active)
    if (focusIsLost && opener instanceof HTMLElement && opener.isConnected) {
      opener.focus({ preventScroll: true })
    }
  }
}

function handleOutsidePointer(event: PointerEvent): void {
  const target = event.target
  if (!(target instanceof Element) || root?.contains(target)) return
  // Let an open trigger's own click handler toggle the popover shut; closing it
  // here first would make that click reopen it.
  if (target.closest('[aria-haspopup][aria-expanded="true"]')) return
  onclose()
}

function handleKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    onclose()
    return
  }
  if (role !== 'menu') return
  if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
  const items = menuItems()
  if (items.length === 0) return
  event.preventDefault()
  const index = items.indexOf(document.activeElement as HTMLElement)
  const delta = event.key === 'ArrowDown' ? 1 : -1
  const start = index < 0 && delta < 0 ? 0 : index
  items[(start + delta + items.length) % items.length]?.focus()
}
</script>

<svelte:window onpointerdown={handleOutsidePointer} onresize={onclose} />

<div
  bind:this={root}
  {@attach portal}
  {@attach place}
  {@attach holdFocus}
  class={`fixed z-40 max-h-[calc(100dvh-1rem)] overflow-y-auto rounded-lg border bg-popover text-foreground shadow-xl outline-none motion-safe:animate-in motion-safe:fade-in motion-safe:duration-100 ${className}`}
  {role}
  aria-label={label}
  tabindex="-1"
  data-testid={testid}
  onkeydown={handleKeydown}
>
  {@render children()}
</div>
