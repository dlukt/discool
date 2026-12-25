<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Icon from '$lib/components/Icon.svelte'
import { routerLink } from '$lib/routerLink'

type Props = {
  active: 'settings' | 'admin'
  isAdmin: boolean
  onLogout: () => void
}

let { active, isAdmin, onLogout }: Props = $props()

function itemClass(selected: boolean): string {
  return `flex h-9 items-center gap-2 rounded-lg px-2 text-base font-medium ${
    selected
      ? 'bg-selected text-heading'
      : 'text-muted-foreground hover:bg-white/5 hover:text-foreground'
  }`
}
</script>

<nav
  class="flex h-full flex-col gap-0.5 overflow-y-auto px-2 pt-4 pb-2"
  aria-label="Settings"
  data-testid="settings-nav"
>
  <h2 class="px-2 pb-1 text-sm font-medium text-muted-foreground">
    User settings
  </h2>
  <a
    class={itemClass(active === 'settings')}
    href="/settings"
    aria-current={active === 'settings' ? 'page' : undefined}
    {@attach routerLink}
  >
    <Icon name="user" />
    My account
  </a>
  {#if isAdmin}
    <h2 class="px-2 pt-4 pb-1 text-sm font-medium text-muted-foreground">
      Instance
    </h2>
    <a
      class={itemClass(active === 'admin')}
      href="/admin"
      aria-current={active === 'admin' ? 'page' : undefined}
      {@attach routerLink}
    >
      <Icon name="shield" />
      Administration
    </a>
  {/if}
  <hr class="mx-2 my-3" />
  <button
    type="button"
    class="flex h-9 items-center gap-2 rounded-lg px-2 text-left text-base font-medium text-danger hover:bg-destructive/15"
    onclick={onLogout}
  >
    <Icon name="logout" />
    Log out
  </button>
</nav>
