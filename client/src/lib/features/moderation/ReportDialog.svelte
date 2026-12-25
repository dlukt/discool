<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Modal from '$lib/components/Modal.svelte'
import type { ReportCategory } from './moderationApi'

type ReportDialogPayload = {
  reason: string
  category: ReportCategory | null
}

type Props = {
  open: boolean
  title: string
  description: string
  submitLabel?: string
  submitting?: boolean
  errorMessage?: string | null
  onCancel?: () => void
  onSubmit?: (payload: ReportDialogPayload) => void | Promise<void>
}

const MAX_REPORT_REASON_CHARS = 500

let {
  open,
  title,
  description,
  submitLabel = 'Submit report',
  submitting = false,
  errorMessage = null,
  onCancel,
  onSubmit,
}: Props = $props()

let reason = $state('')
let category = $state<ReportCategory | ''>('')
let localError = $state<string | null>(null)

$effect(() => {
  if (!open) return
  reason = ''
  category = ''
  localError = null
})

function closeDialog(): void {
  if (submitting) return
  onCancel?.()
}

function clearLocalError(): void {
  if (localError) localError = null
}

function submit(): void {
  if (submitting) return
  const trimmedReason = reason.trim()
  if (!trimmedReason) {
    localError = 'Reason is required.'
    return
  }
  if (trimmedReason.length > MAX_REPORT_REASON_CHARS) {
    localError = `Reason must be ${MAX_REPORT_REASON_CHARS} characters or less.`
    return
  }
  localError = null
  void onSubmit?.({
    reason: trimmedReason,
    category: category || null,
  })
}
</script>

{#if open}
  <Modal {title} {description} testid="report-dialog" onclose={closeDialog}>
    <div class="space-y-4">
      <label class="block space-y-1.5">
        <span class="text-sm font-medium">Reason</span>
        <textarea
          class="field min-h-24"
          bind:value={reason}
          data-testid="report-reason-input"
          maxlength={MAX_REPORT_REASON_CHARS}
          placeholder="Required report reason"
          oninput={clearLocalError}
        ></textarea>
      </label>
      <label class="block space-y-1.5">
        <span class="text-sm font-medium">Category (optional)</span>
        <select
          class="field"
          bind:value={category}
          data-testid="report-category-select"
          oninput={clearLocalError}
        >
          <option value="">No category</option>
          <option value="spam">Spam</option>
          <option value="harassment">Harassment</option>
          <option value="rule_violation">Rule violation</option>
          <option value="other">Other</option>
        </select>
      </label>
    </div>
    {#if localError || errorMessage}
      <p class="mt-2 text-sm text-danger" data-testid="report-error">
        {localError ?? errorMessage}
      </p>
    {/if}
    {#snippet footer()}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={closeDialog}
        disabled={submitting}
      >
        Cancel
      </button>
      <button
        type="button"
        class="btn btn-danger"
        onclick={submit}
        disabled={submitting}
        data-testid="report-submit-button"
      >
        {submitting ? 'Submitting...' : submitLabel}
      </button>
    {/snippet}
  </Modal>
{/if}
