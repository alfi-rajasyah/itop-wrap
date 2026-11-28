import type { OrgFilter, Send } from '@/backend'
import { BuildingIcon, FilterChip, Menu, type MenuEntry } from '@/components/kit'
import { ViewMenu, ViewOptionsSummary } from '@/lib/ViewMenu'

/*
 * Above the list, not scrolling (LIST-45): the org filter (My tickets, LIST-33…36), the shared
 * View menu (LIST-39…41) and the summary of what differs from the default (LIST-42, LIST-43).
 */

export function OrgFilterMenu({ filter, send }: { filter: OrgFilter; send: Send<'list:mine'> }) {
  const items: MenuEntry[] = [
    {
      kind: 'radio',
      id: 'all',
      label: 'All organizations',
      checked: filter.selected === null,
      onSelect: () => void send({ type: 'clearOrgFilter' }),
    },
    { kind: 'separator', id: 'sep' },
    ...filter.choices.map(
      (choice): MenuEntry => ({
        kind: 'radio',
        id: `org-${choice.name}`,
        label: choice.name,
        checked: choice.selected,
        onSelect: () => void send({ type: 'toggleOrg', name: choice.name }),
      }),
    ),
  ]
  return (
    <Menu
      label="Organizations"
      items={items}
      minWidth={220}
      trigger={({ ref, ...props }) => (
        <FilterChip
          ref={ref}
          icon={<BuildingIcon />}
          label={filter.label}
          active={filter.selected !== null}
          tooltip={filter.help}
          aria-label={filter.accessibilityLabel}
          maxWidth={200}
          {...props}
        />
      )}
    />
  )
}

export function ListControls({ orgFilter, send }: { orgFilter: OrgFilter; send: Send<'list:mine'> }) {
  return (
    <div className="flex shrink-0 flex-col gap-1.5 px-3 pb-2">
      <div className="flex min-w-0 items-center gap-1.5">
        {orgFilter.visible ? <OrgFilterMenu filter={orgFilter} send={send} /> : null}
        <ViewMenu />
      </div>
      <ViewOptionsSummary className="px-0.5" />
    </div>
  )
}
