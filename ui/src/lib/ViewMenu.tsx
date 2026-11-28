import { FilterChip, Menu, ViewIcon, ViewSummary, type MenuEntry } from '@/components/kit'
import { useModel } from '@/backend'

/**
 * The shared "View" menu (LIST-39…43) on the `options` model: range, resolved/closed,
 * sort, page size and "Back to default view". Every title, check and the tooltip come from
 * the snapshot. Above My/Team tickets and above an organization's and a person's tickets
 * (`placement="bottom-end"` there, where it sits at the right edge).
 */
export function ViewMenu({ placement }: { placement?: 'bottom-start' | 'bottom-end' }) {
  const [options, send] = useModel('options')
  if (!options) return null
  const items: MenuEntry[] = [
    { kind: 'section', id: 's-range', label: 'Show tickets opened' },
    ...options.rangeChoices.map(
      (c): MenuEntry => ({
        kind: 'radio',
        id: `range-${c.value}`,
        label: c.title,
        checked: c.selected,
        onSelect: () => void send({ type: 'setRange', range: c.value }),
      }),
    ),
    {
      kind: 'checkbox',
      id: 'closed',
      label: 'Include resolved and closed',
      checked: options.includeClosed,
      onCheckedChange: (includeClosed) => void send({ type: 'setIncludeClosed', includeClosed }),
    },
    { kind: 'separator', id: 'sep-1' },
    { kind: 'section', id: 's-sort', label: 'Sort inside each status group' },
    ...options.sortChoices.map(
      (c): MenuEntry => ({
        kind: 'radio',
        id: `sort-${c.value}`,
        label: c.title,
        checked: c.selected,
        onSelect: () => void send({ type: 'setSort', sort: c.value }),
      }),
    ),
    { kind: 'separator', id: 'sep-2' },
    { kind: 'section', id: 's-page', label: 'Per page' },
    ...options.pageSizeChoices.map(
      (c): MenuEntry => ({
        kind: 'radio',
        id: `page-${c.value ?? 'all'}`,
        label: c.title,
        checked: c.selected,
        onSelect: () => void send({ type: 'setPageSize', pageSize: c.value }),
      }),
    ),
    ...(options.isDefault
      ? []
      : ([
          { kind: 'separator', id: 'sep-3' },
          { id: 'reset', label: 'Back to default view', onSelect: () => void send({ type: 'reset' }) },
        ] satisfies MenuEntry[])),
  ]
  return (
    <Menu
      label="View options"
      items={items}
      placement={placement}
      minWidth={250}
      trigger={({ ref, ...props }) => (
        <FilterChip
          ref={ref}
          icon={<ViewIcon />}
          label="View"
          active={!options.isDefault}
          tooltip={options.help}
          aria-label={options.accessibilityLabel}
          {...props}
        />
      )}
    />
  )
}

/** The quiet line under the controls saying how the view differs from the default (LIST-43). */
export function ViewOptionsSummary({ className }: { className?: string }) {
  const [options] = useModel('options')
  return <ViewSummary className={className}>{options?.summary ?? null}</ViewSummary>
}
