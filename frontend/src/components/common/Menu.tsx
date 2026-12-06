import { useEffect, useRef, useState } from 'react'
import { cx } from '../../lib/utils'

export interface MenuItem {
  label: string
  onSelect: () => void
  danger?: boolean
  disabled?: boolean
}

export function Menu({ items, label = 'Actions' }: { items: MenuItem[]; label?: string }) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false)
    }
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false)
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        aria-label={label}
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className={cx(
          'bevel-btn flex h-6 w-6 items-center justify-center text-ink',
        )}
      >
        <svg viewBox="0 0 4 16" className="h-3.5 w-3.5" aria-hidden>
          <circle cx="2" cy="3" r="1.4" fill="currentColor" />
          <circle cx="2" cy="8" r="1.4" fill="currentColor" />
          <circle cx="2" cy="13" r="1.4" fill="currentColor" />
        </svg>
      </button>
      {open && (
        <div className="absolute top-7 right-0 z-30 w-48 overflow-hidden bg-surface p-[3px] shadow-[var(--shadow-floating)]">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              disabled={item.disabled}
              onClick={() => {
                setOpen(false)
                item.onSelect()
              }}
              className={cx(
                'block w-full px-3 py-1.5 text-left text-[12.5px] hover:bg-accent hover:text-white focus-visible:bg-accent focus-visible:text-white active:bg-accent/90 disabled:pointer-events-none disabled:opacity-40',
                item.danger ? 'font-bold text-blocked' : 'text-ink',
              )}
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
