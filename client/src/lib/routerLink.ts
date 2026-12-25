import { route } from '@mateothegreat/svelte5-router'
import { fromAction } from 'svelte/attachments'

/**
 * Client-side navigation for `<a>` elements: `<a href="/x" {@attach routerLink}>`.
 *
 * The router only ships a `use:` action, which Svelte deprecated in favour of
 * attachments. Drop this wrapper once the router exports an attachment itself.
 */
export const routerLink = fromAction((node: HTMLAnchorElement) => route(node))
