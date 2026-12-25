import type { Attachment } from 'svelte/attachments'

/**
 * Moves an element to `<body>` so overlays escape the overflow clipping and
 * stacking contexts of the panel that opened them. The component using it must
 * have exactly one root element.
 */
export const portal: Attachment<HTMLElement> = (node) => {
  document.body.appendChild(node)
  return () => node.remove()
}
