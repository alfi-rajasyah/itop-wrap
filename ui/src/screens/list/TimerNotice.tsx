import { useModelSelector, useSend } from '@/backend'
import { NoticeBanner, StopwatchIcon } from '@/components/kit'

/**
 * The timer's notice (TMR-20): stopwatch, the text, "Retry" when the save can be retried
 * (disabled while saving, TMR-12), and × to dismiss or discard (TMR-11). Shown above the lists
 * (LIST-69) and in the menu bar panel (MB-9).
 */
export function TimerNotice({ className }: { className?: string }) {
  // Selected, not the whole model: the timer is re-emitted every second while it runs.
  const send = useSend('timer')
  const notice = useModelSelector('timer', (timer) => timer?.notice ?? null)
  const saving = useModelSelector('timer', (timer) => timer?.saving ?? false)
  if (!notice) return null
  return (
    <NoticeBanner
      tone={notice.isError ? 'error' : 'info'}
      icon={<StopwatchIcon />}
      onRetry={notice.canRetry ? () => void send({ type: 'retry' }) : undefined}
      retryDisabled={saving}
      onDismiss={() => void send({ type: 'clearNotice' })}
      dismissLabel={notice.dismissLabel}
      className={className}
    >
      {notice.text}
    </NoticeBanner>
  )
}
