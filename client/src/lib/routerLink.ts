import { route } from '@mateothegreat/svelte5-router'
import { fromAction } from 'svelte/attachments'

/**
 * Client-side navigation for `<a>` elements: `<a href="/x" {@attach routerLink}>`.
 *
 * The router only ships a `use:` action, which Svelte deprecated in favour of
 * attachments. Drop this wrapper once the router exports an attachment itself.
 */
export const routerLink = fromAction((node: HTMLAnchorElement) => {
  // Capturing puts this ahead of every other click handler on the link.
  node.addEventListener('click', leaveModifiedClickToBrowser, true)
  const action = route(node)
  return {
    destroy() {
      node.removeEventListener('click', leaveModifiedClickToBrowser, true)
      action?.destroy?.()
    },
  }
})

/**
 * Ctrl, Shift and, on Apple systems, Cmd open a link in a new tab or window, so
 * nothing may happen in this one. The router would navigate it regardless.
 *
 * Any other modifier can make the browser load the page in place, which would
 * end a voice call. Those stay with the router.
 */
function leaveModifiedClickToBrowser(event: MouseEvent): void {
  const isApple = /Mac|iPhone|iPad/.test(navigator.platform)
  if (event.ctrlKey || event.shiftKey || (event.metaKey && isApple)) {
    event.stopImmediatePropagation()
  }
}
