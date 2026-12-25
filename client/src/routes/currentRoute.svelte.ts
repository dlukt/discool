import type { RouteResult } from '@mateothegreat/svelte5-router'
import type { ShellMode } from './routes'

/**
 * The matched route, published by `RouteBridge` and read by `App`.
 *
 * The router renders its component inside `{#key path}`, so anything it mounts
 * is torn down on every navigation. Mounting the shell there rebuilt the whole
 * UI (and lost every scroll position) on each channel click. Instead the router
 * mounts a component that only records the match, and the shell stays mounted.
 */
export const currentRoute = $state<{
  route: RouteResult | null
  mode: ShellMode
}>({ route: null, mode: 'home' })
