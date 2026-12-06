import { useEffect, type ReactNode } from 'react'
import { cx } from '../../lib/utils'

export function Modal({
  open,
  onClose,
  children,
  labelledBy,
  width = 'max-w-lg',
}: {
  open: boolean
  onClose: () => void
  children: ReactNode
  labelledBy?: string
  width?: string
}) {
  useEffect(() => {
    if (!open) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose()
    }
    document.addEventListener('keydown', onKey)
    document.body.style.overflow = 'hidden'
    return () => {
      document.removeEventListener('keydown', onKey)
      document.body.style.overflow = ''
    }
  }, [open, onClose])

  if (!open) return null

  return (
    <div className="fixed inset-0 z-60 flex items-start justify-center overflow-y-auto p-4 sm:p-8">
      <button
        type="button"
        aria-label="Close"
        onClick={onClose}
        className="fixed inset-0 bg-ink/25"
      />
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        className={cx(
          'animate-enter relative my-auto w-full bg-surface p-[3px] shadow-[var(--shadow-floating)]',
          width,
        )}
      >
        {children}
      </div>
    </div>
  )
}

export function ModalHead({
  title,
  hint,
  onClose,
  id,
  children,
}: {
  title: ReactNode
  hint?: ReactNode
  onClose: () => void
  id?: string
  children?: ReactNode
}) {
  return (
    <header className="border-b border-hairline pb-4">
      <div className="titlebar flex min-h-[26px] items-center justify-between gap-3 py-0.5 pr-[3px] pl-2">
        <h2 id={id} className="min-w-0 truncate text-[12px] leading-5 font-bold text-white">
          {title}
        </h2>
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
      {(hint || children) && (
        <div className="min-w-0 px-5 pt-4">
          {hint && <p className="text-[13px] leading-5 text-muted">{hint}</p>}
          {children}
        </div>
      )}
    </header>
  )
}

export function ModalFoot({ children }: { children: ReactNode }) {
  return (
    <footer className="flex items-center justify-between gap-3 border-t border-hairline px-5 py-3">
      {children}
    </footer>
  )
}
