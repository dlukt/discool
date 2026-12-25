const DAY_MS = 86_400_000

function parse(value: string): Date | null {
  const date = new Date(value)
  return Number.isNaN(date.getTime()) ? null : date
}

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

export function isSameDay(left: string, right: string): boolean {
  const a = parse(left)
  const b = parse(right)
  return a !== null && b !== null && startOfDay(a) === startOfDay(b)
}

export function formatClockTime(value: string): string {
  const date = parse(value)
  if (!date) return value
  return date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}

/** `08:40` today, `Yesterday at 08:40`, then `24/12/2026, 08:40`. */
export function formatMessageTimestamp(
  value: string,
  now = new Date(),
): string {
  const date = parse(value)
  if (!date) return value
  const time = formatClockTime(value)
  // Rounded because a day is 23 or 25 hours long when the clocks change.
  const days = Math.round((startOfDay(now) - startOfDay(date)) / DAY_MS)
  if (days === 0) return time
  if (days === 1) return `Yesterday at ${time}`
  return `${date.toLocaleDateString([], {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
  })}, ${time}`
}

export function formatDayDivider(value: string): string {
  const date = parse(value)
  if (!date) return value
  return date.toLocaleDateString([], {
    day: 'numeric',
    month: 'long',
    year: 'numeric',
  })
}
