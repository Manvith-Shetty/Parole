import type { ReactNode } from 'react'
import { cx } from '../../lib/utils'

export function EmptyState({
  title,
  body,
  action,
  className,
}: {
  title: string
  body: string
  action?: ReactNode
  className?: string
}) {
  return (
    <div
      className={cx(
        'well flex flex-col items-center justify-center px-6 py-10 text-center',
        className,
      )}
    >
      <p className="text-[14px] font-bold text-ink">{title}</p>
      <p className="mt-1.5 max-w-[38ch] text-[13px] leading-5 text-muted">{body}</p>
      {action && <div className="mt-4">{action}</div>}
    </div>
  )
}
