import { useEffect, type ReactNode } from 'react'

export function Drawer({
  open,
  onClose,
  title,
  subtitle,
  children,
  footer,
}: {
  open: boolean
  onClose: () => void
  title: ReactNode
  subtitle?: ReactNode
  children: ReactNode
  footer?: ReactNode
}) {
  useEffect(() => {
    if (!open) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [open, onClose])

  if (!open) return null

  return (
    <div className="fixed inset-0 z-50">
      <button
        type="button"
        aria-label="Close panel"
        onClick={onClose}
        className="absolute inset-0 bg-ink/25"
      />
      <aside
        role="dialog"
        aria-modal="true"
        className="animate-slide-in absolute top-0 right-0 flex h-full w-[min(26rem,100vw)] flex-col bg-surface p-[3px] shadow-[var(--shadow-floating)]"
      >
        <header className="border-b border-hairline">
          <div className="titlebar flex min-h-[26px] items-center justify-between gap-3 py-0.5 pr-[3px] pl-2">
            <h2 className="min-w-0 truncate text-[12px] leading-5 font-bold text-white">{title}</h2>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close"
              className="bevel-btn flex h-[18px] w-[20px] shrink-0 items-center justify-center text-ink"
            >
              <svg viewBox="0 0 8 8" className="h-2 w-2" aria-hidden>
                <path d="M1 1l6 6M7 1L1 7" fill="none" stroke="currentColor" strokeWidth="1.6" />
              </svg>
            </button>
          </div>
          {subtitle && <div className="px-4 py-3">{subtitle}</div>}
        </header>
        <div className="flex-1 overflow-y-auto px-4 py-4">{children}</div>
        {footer && <footer className="border-t border-hairline px-4 py-3">{footer}</footer>}
      </aside>
    </div>
  )
}

export function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-4 border-b border-hairline py-2.5 last:border-0">
      <dt className="text-[12.5px] text-muted">{label}</dt>
      <dd className="min-w-0 text-right text-[13px] text-ink">{children}</dd>
    </div>
  )
}
