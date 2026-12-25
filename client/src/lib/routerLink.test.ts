import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { routerLink } from './routerLink'

describe('routerLink', () => {
  const onclick = vi.fn()
  let link: HTMLAnchorElement
  let label: HTMLSpanElement
  let detach: (() => void) | undefined

  beforeEach(() => {
    onclick.mockClear()
    history.replaceState({}, '', '/start')
    link = document.createElement('a')
    link.href = '/lobby/standup'
    label = document.createElement('span')
    link.append(label)
    document.body.append(link)
    detach = routerLink(link) as (() => void) | undefined
    link.addEventListener('click', onclick)
  })

  afterEach(() => {
    detach?.()
    link.remove()
    vi.restoreAllMocks()
  })

  it.each([
    ['a plain click', 'Linux x86_64', {}],
    ['Meta, which only Apple systems use for tabs', 'Win32', { metaKey: true }],
    ['Alt', 'MacIntel', { altKey: true }],
  ])('navigates in place on %s', (_name, platform, modifiers) => {
    vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform)
    label.dispatchEvent(
      new MouseEvent('click', {
        bubbles: true,
        cancelable: true,
        ...modifiers,
      }),
    )
    expect(location.pathname).toBe('/lobby/standup')
    expect(onclick).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['Ctrl', 'Linux x86_64', { ctrlKey: true }],
    ['Shift', 'Linux x86_64', { shiftKey: true }],
    ['Cmd', 'MacIntel', { metaKey: true }],
  ])('leaves a click with %s to the browser', (_name, platform, modifiers) => {
    vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform)
    for (const target of [label, link]) {
      const event = new MouseEvent('click', {
        bubbles: true,
        cancelable: true,
        ...modifiers,
      })
      const preventDefault = vi.spyOn(event, 'preventDefault')
      target.dispatchEvent(event)
      expect(preventDefault).not.toHaveBeenCalled()
    }
    expect(location.pathname).toBe('/start')
    expect(onclick).not.toHaveBeenCalled()
  })
})
