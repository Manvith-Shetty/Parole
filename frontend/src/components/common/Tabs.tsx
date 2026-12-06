import { cx } from '../../lib/utils'

export function Tabs<T extends string>({
  tabs,
  active,
  onChange,
}: {
  tabs: { id: T; label: string; count?: number }[]
  active: T
  onChange: (id: T) => void
}) {
  return (
    <div role="tablist" className="flex flex-wrap items-end gap-0.5 border-b border-white pl-1 shadow-[0_1px_0_#9a98a3]">
      {tabs.map((tab) => {
        const selected = tab.id === active
        return (
          <button
            key={tab.id}
            role="tab"
            type="button"
            aria-selected={selected}
            onClick={() => onChange(tab.id)}
            className={cx(
              'relative flex items-center gap-1.5 border border-b-0 border-t-white border-l-white border-r-line-strong px-2 text-[12.5px] sm:px-3 text-ink focus-visible:outline-offset-[-4px]',
              selected
                ? 'z-10 -mb-px h-[30px] bg-surface pb-px font-bold'
                : 'h-[26px] bg-[#e4e2e8] hover:bg-raised active:bg-hairline',
            )}
          >
            {tab.label}
            {tab.count != null && (
              <span
                className={cx(
                  'numeric px-1 text-[11px]',
                  selected ? 'bg-accent text-white' : 'bg-sunken text-ink-dim',
                )}
              >
                {tab.count}
              </span>
            )}
          </button>
        )
      })}
    </div>
  )
}
