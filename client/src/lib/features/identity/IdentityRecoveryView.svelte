<script lang="ts">
import { ApiError } from '$lib/api'

import { identityState } from './identityStore.svelte'

type Props = {
  token?: string | null
  oncancel?: () => void | Promise<void>
  oncleartoken?: () => void
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let { token = null, oncancel, oncleartoken }: Props = $props()

let email = $state('')
let submitting = $state(false)
let redeeming = $state(false)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let statusMessage = $state<string | null>(null)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let helpMessage = $state<string | null>(null)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let errorMessage = $state<string | null>(null)
let redeemedToken = $state<string | null>(null)

function toUserError(err: unknown): string {
  if (err instanceof ApiError) {
    if (err.message.trim()) return err.message
    return 'We could not complete recovery. Please try again.'
  }
  if (err instanceof Error && err.message.trim()) {
    return err.message
  }
  return 'We could not complete recovery. Please try again.'
}

function clearRecoveryTokenFromUrl() {
  if (typeof window === 'undefined') return
  const url = new URL(window.location.href)
  url.searchParams.delete('recovery_token')
  window.history.replaceState({}, '', `${url.pathname}${url.search}${url.hash}`)
  oncleartoken?.()
}

async function redeemWithToken(value: string) {
  redeeming = true
  submitting = false
  errorMessage = null
  statusMessage = 'Restoring your identity...'
  helpMessage = null
  try {
    await identityState.recoverIdentityByToken(value)
    clearRecoveryTokenFromUrl()
  } catch (err) {
    errorMessage = toUserError(err)
  } finally {
    redeeming = false
  }
}

$effect(() => {
  const nextToken = token?.trim() ?? ''
  if (!nextToken || nextToken === redeemedToken || redeeming) return
  redeemedToken = nextToken
  void redeemWithToken(nextToken)
})

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function onSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (submitting || redeeming) return
  const normalizedEmail = email.trim()
  if (!normalizedEmail) {
    errorMessage = 'Email is required'
    return
  }

  submitting = true
  errorMessage = null
  statusMessage = null
  helpMessage = null
  try {
    const response = await identityState.startIdentityRecovery(normalizedEmail)
    statusMessage = response.message
    helpMessage = response.helpMessage
  } catch (err) {
    errorMessage = toUserError(err)
  } finally {
    submitting = false
  }
}
</script>

<main class="auth-page">
  <div class="auth-card space-y-6">
    <header class="space-y-2 text-center">
      <h1 class="text-2xl font-bold text-heading">Recover existing identity</h1>
      <p class="text-sm text-muted-foreground">
        Enter your recovery email and we will send you a link to restore your identity.
      </p>
    </header>

    {#if errorMessage}
      <div
        class="notice notice-error"
        role="alert"
      >
        {errorMessage}
      </div>
    {/if}

    {#if statusMessage}
      <div
        class="rounded-md border border-border bg-muted p-3 text-sm text-foreground"
        role="status"
      >
        {statusMessage}
      </div>
    {/if}

    {#if helpMessage}
      <p class="text-sm text-muted-foreground">{helpMessage}</p>
    {/if}

    <form class="space-y-4" onsubmit={onSubmit} novalidate>
      <div class="space-y-2">
        <label class="text-sm font-medium" for="recovery-email">Recovery email</label>
        <input
          id="recovery-email"
          class="field"
          type="email"
          placeholder="you@example.com"
          bind:value={email}
          autocomplete="email"
          required
          disabled={submitting || redeeming}
        />
      </div>

      <button
        type="submit"
        class="btn btn-primary w-full gap-2"
        disabled={submitting || redeeming}
      >
        {#if submitting}
          <span
            class="inline-block h-4 w-4 animate-spin rounded-full border-2 border-white-foreground border-t-transparent"
            aria-hidden="true"
          ></span>
          Sending recovery email...
        {:else if redeeming}
          <span
            class="inline-block h-4 w-4 animate-spin rounded-full border-2 border-white-foreground border-t-transparent"
            aria-hidden="true"
          ></span>
          Restoring identity...
        {:else}
          Send recovery email
        {/if}
      </button>
    </form>

    <button
      type="button"
      class="btn btn-secondary w-full"
      disabled={submitting || redeeming}
      onclick={() => {
        clearRecoveryTokenFromUrl()
        void oncancel?.()
      }}
    >
      Create new identity
    </button>
  </div>
</main>
