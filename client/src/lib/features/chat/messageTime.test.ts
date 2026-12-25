import { describe, expect, it } from 'vitest'
import {
  formatClockTime,
  formatMessageTimestamp,
  isSameDay,
} from './messageTime'

describe('messageTime', () => {
  const now = new Date(2026, 11, 25, 9, 30)
  const at = (day: number, hour: number) =>
    new Date(2026, 11, day, hour, 5).toISOString()

  it('shows only the time for today', () => {
    expect(formatMessageTimestamp(at(25, 0), now)).toBe(
      formatClockTime(at(25, 0)),
    )
  })

  it('names yesterday by calendar day, not by 24 hour distance', () => {
    expect(formatMessageTimestamp(at(24, 23), now)).toMatch(/^Yesterday at /)
    expect(formatMessageTimestamp(at(24, 1), now)).toMatch(/^Yesterday at /)
  })

  it('includes the date for older messages', () => {
    expect(formatMessageTimestamp(at(23, 23), now)).toContain('2026')
  })

  it('returns unparseable values unchanged', () => {
    expect(formatMessageTimestamp('soon', now)).toBe('soon')
    expect(isSameDay('soon', at(25, 0))).toBe(false)
  })

  it('compares calendar days in local time', () => {
    expect(isSameDay(at(25, 0), at(25, 23))).toBe(true)
    expect(isSameDay(at(24, 23), at(25, 0))).toBe(false)
  })
})
