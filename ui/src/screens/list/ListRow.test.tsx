import { act, render, screen, waitFor, within } from '@testing-library/react'
import { createElement, type ComponentProps } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type * as Kit from '@/components/kit'
import { backendDispatch, disposeMocks, mountMock } from '@/lib/shellTesting'
import TicketListScreen from '../TicketListScreen'

// Every render of a row, by ref.
const renders = vi.hoisted(() => [] as string[])
vi.mock('@/components/kit', async (importOriginal) => {
  const kit = await importOriginal<typeof Kit>()
  return {
    ...kit,
    TicketRow: (props: ComponentProps<typeof Kit.TicketRow>) => {
      renders.push(props.ticketRef)
      return createElement(kit.TicketRow, props)
    },
  }
})
vi.mock('@/screens/TicketDetail', () => ({ default: () => null }))
vi.mock('@/screens/TicketSheets', () => ({ default: () => null }))

afterEach(disposeMocks)

describe('ListRow: the running timer', () => {
  it('a timer tick that leaves the list unchanged re-renders no row; the clock still follows', async () => {
    let now = new Date('2026-03-02T09:00:00Z')
    const { mock } = mountMock({ now: () => now })
    // The mock pushes the models whose snapshot changed, like Rust's per-second timer push.
    const tick = (seconds: number) =>
      act(() => {
        now = new Date(now.getTime() + seconds * 1000)
        ;(mock as unknown as { changed(): void }).changed()
      })
    render(<TicketListScreen scope="mine" />)
    const box = await screen.findByRole('listbox', { name: 'My tickets' })
    await backendDispatch(mock, 'timer', { type: 'start', ticketId: 'UserRequest::412' })
    const vpn = within(box).getByText('R-000412').closest('[role=option]') as HTMLElement
    await waitFor(() => expect(within(vpn).getByRole('img', { name: 'Timer running' })).toHaveTextContent('0:00'))

    renders.length = 0
    // The counter moves (00:00:01…00:00:03), the row's clock (0:00) doesn't.
    await tick(1)
    await tick(1)
    await tick(1)
    expect(renders).toEqual([])

    await tick(60)
    expect(within(vpn).getByRole('img', { name: 'Timer running' })).toHaveTextContent('0:01')
  })
})
