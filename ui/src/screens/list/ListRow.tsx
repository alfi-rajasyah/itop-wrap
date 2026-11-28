import { memo, type ReactNode } from 'react'
import { useModelSelector, type RowAgent, type TicketRow as Row } from '@/backend'
import { Assignee, AssignToMePill, TicketRow } from '@/components/kit'

/**
 * One ticket in My/Team tickets (LIST-52…58). Line 1: needs-you dot, ref, priority mark, age.
 * Line 2: title. Line 3: caller, then the running clock or the time spent, then the agent.
 * Everything comes from the row snapshot; the live clock from `timer.running.clock`, which only
 * the running row follows (the timer is re-emitted every second), so a tick re-renders that row
 * alone. Memoised: give it the snapshot's row and a stable `onAssignToMe`.
 */
export const ListRow = memo(function ListRow({ row, onAssignToMe }: { row: Row; onAssignToMe: (ticketId: string) => void }) {
  const t = row.ticket
  const running = row.time.type === 'running'
  const runningClock = useModelSelector('timer', (timer) => (running ? (timer?.running?.clock ?? null) : null))
  return (
    <TicketRow
      id={t.id}
      ticketRef={t.ref}
      title={t.title}
      priority={row.priorityMark === 'p1' ? 1 : row.priorityMark === 'p2' ? 2 : 4}
      needsYou={t.needsYou}
      age={row.age ?? undefined}
      ageTitle={row.openedTooltip ?? undefined}
      caller={t.callerName || undefined}
      runningLabel={running ? runningClock : null}
      total={row.time.type === 'spent' ? row.time.text : undefined}
      assignee={agentOf(row.agent, t.ref, () => onAssignToMe(t.id))}
    />
  )
})

function agentOf(agent: RowAgent, ref: string, onAssignToMe: () => void): ReactNode {
  switch (agent.type) {
    case 'hidden':
      return undefined
    case 'assignToMe':
      return <AssignToMePill ticketRef={ref} onClick={onAssignToMe} />
    case 'unassigned':
      return <Assignee unassigned />
    case 'you':
      return <span className="truncate text-[12px] text-ink-2">You</span>
    case 'name':
      return <span className="truncate text-[12px] text-ink-2">{agent.name}</span>
  }
}
