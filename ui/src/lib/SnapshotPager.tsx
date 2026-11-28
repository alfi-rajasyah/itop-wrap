import { ChevronLeftIcon, ChevronRightIcon, IconButton } from '@/components/kit'
import type { Pager } from '@/backend'
import { cn } from '@/lib/utils'

/**
 * The pager Rust describes (LIST-49): nothing, "12 tickets", or ‹ "21–40 of 556" ›. The label
 * and the enabled arrows come from the snapshot. `size`: "footer" in a list's footer (11.5 px,
 * like the footer's other text), "table" under an organization's or a person's tickets (12 px).
 */
export function SnapshotPager({ pager, onPage, size = 'footer' }: { pager: Pager; onPage: (page: number) => void; size?: 'footer' | 'table' }) {
  const text = size === 'table' ? 'text-[12px]' : 'text-[11.5px]'
  if (pager.type === 'none') return null
  if (pager.type === 'count') return <span className={cn(text, 'tabular-nums text-ink-2')}>{pager.text}</span>
  return (
    <nav aria-label="Pages" className="flex items-center gap-0.5">
      <IconButton
        label="Previous page"
        icon={<ChevronLeftIcon strokeWidth={2} />}
        size="sm"
        disabled={!pager.canPrevious}
        onClick={() => onPage(pager.page - 1)}
      />
      <span className={cn(text, size === 'table' ? 'min-w-[88px]' : 'min-w-[96px]', 'text-center tabular-nums text-ink-2')} aria-live="polite">
        {pager.label}
      </span>
      <IconButton
        label="Next page"
        icon={<ChevronRightIcon strokeWidth={2} />}
        size="sm"
        disabled={!pager.canNext}
        onClick={() => onPage(pager.page + 1)}
      />
    </nav>
  )
}
