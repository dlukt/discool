/**
 * Unsent text per conversation. Lives outside `MessageArea` because switching
 * between the phone and desktop layout (rotating a phone) replaces it.
 */
export const drafts = new Map<string, string>()

/** Call when the session ends, so drafts never reach the next user. */
export function clearDrafts(): void {
  drafts.clear()
}
