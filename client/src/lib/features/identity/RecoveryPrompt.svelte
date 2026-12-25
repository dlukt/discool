<script lang="ts">
type Props = {
  onstartfresh?: () => void | Promise<void>
  onrecover?: () => void | Promise<void>
}

let { onstartfresh, onrecover }: Props = $props()

let submitting = $state(false)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let errorMessage = $state<string | null>(null)

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleStartFresh() {
  if (submitting) return
  submitting = true
  errorMessage = null
  try {
    await onstartfresh?.()
  } catch (err) {
    if (err instanceof Error && err.message.trim()) {
      errorMessage = err.message
    } else {
      errorMessage = "We couldn't clear your stored data. Please try again."
    }
  } finally {
    submitting = false
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleRecover() {
  if (submitting) return
  submitting = true
  errorMessage = null
  try {
    await onrecover?.()
  } catch (err) {
    if (err instanceof Error && err.message.trim()) {
      errorMessage = err.message
    } else {
      errorMessage = "We couldn't start email recovery. Please try again."
    }
  } finally {
    submitting = false
  }
}
</script>

<main class="auth-page">
  <div class="auth-card space-y-6">
    <header class="space-y-2 text-center">
      <h1 class="text-2xl font-bold text-heading">
        Your stored identity appears to be damaged
      </h1>
      <p class="text-sm text-muted-foreground">
        We couldn't load your saved identity. This can happen if browser data was partially cleared.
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

    <div class="space-y-3">
      <button
        type="button"
        class="btn btn-primary w-full gap-2"
        onclick={() => void handleStartFresh()}
        disabled={submitting}
      >
        {#if submitting}
          <span
            class="inline-block h-4 w-4 animate-spin rounded-full border-2 border-white-foreground border-t-transparent"
            aria-hidden="true"
          ></span>
          Starting fresh...
        {:else}
          Create a new identity
        {/if}
      </button>

      <button
        type="button"
        class="btn btn-secondary w-full"
        disabled={submitting}
        onclick={() => void handleRecover()}
      >
        Recover existing identity
      </button>
    </div>
  </div>
</main>
