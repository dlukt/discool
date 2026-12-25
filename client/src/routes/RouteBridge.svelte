<script lang="ts">
import type { RouteResult } from '@mateothegreat/svelte5-router'
import { currentRoute } from './currentRoute.svelte'
import type { ShellMode } from './routes'

type Props = {
  route: RouteResult
  mode: ShellMode
}

let { route, mode }: Props = $props()

$effect.pre(() => {
  currentRoute.route = route
  currentRoute.mode = mode
})
</script>
