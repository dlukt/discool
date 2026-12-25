<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Icon from '$lib/components/Icon.svelte'
import { type ToastVariant, toastState } from '$lib/feedback/toastStore.svelte'

function classesForVariant(variant: ToastVariant): string {
  if (variant === 'error') {
    return 'border-l-destructive'
  }
  if (variant === 'success') {
    return 'border-l-positive'
  }
  return 'border-l-primary'
}

function handleFocusOut(event: FocusEvent, toastId: string): void {
  const currentTarget = event.currentTarget as HTMLElement | null
  const nextTarget = event.relatedTarget
  if (currentTarget && nextTarget instanceof Node) {
    if (currentTarget.contains(nextTarget)) {
      return
    }
  }
  toastState.resume(toastId)
}

let visibleToasts = $derived.by(() => {
  const _toastVersion = toastState.version
  void _toastVersion
  return toastState.toasts
})
</script>

<div
  class="pointer-events-none fixed right-4 bottom-20 z-60 flex w-full max-w-sm flex-col gap-2 px-3 sm:px-0"
  data-testid="toast-viewport"
  aria-live="polite"
  aria-atomic="false"
>
  {#each visibleToasts as toast (toast.id)}
    <section
      class={`pointer-events-auto rounded-lg border border-l-4 bg-popover p-3 text-foreground shadow-xl ${classesForVariant(toast.variant)}`}
      role={toast.variant === 'error' ? 'alert' : 'status'}
      data-testid="toast-item"
      onmouseenter={() => toastState.pause(toast.id)}
      onmouseleave={() => toastState.resume(toast.id)}
      onfocusin={() => toastState.pause(toast.id)}
      onfocusout={(event) => handleFocusOut(event, toast.id)}
    >
      <div class="flex items-start gap-2">
        <p class="min-w-0 flex-1 text-sm">{toast.message}</p>
        <button
          type="button"
          class="icon-btn -my-1 -mr-1"
          onclick={() => toastState.dismiss(toast.id)}
          aria-label="Dismiss notification"
          data-testid="toast-dismiss"
        >
          <Icon name="close" class="size-4.5" />
        </button>
      </div>

      {#if toast.actionLabel && toast.onAction}
        <div class="mt-2 flex justify-end">
          <button
            type="button"
            class="btn btn-secondary btn-sm"
            onclick={() => toastState.runAction(toast.id)}
            data-testid="toast-action"
          >
            {toast.actionLabel}
          </button>
        </div>
      {/if}
    </section>
  {/each}
</div>
