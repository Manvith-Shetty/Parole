import type { ReactNode } from 'react'
import { cx } from '../../lib/utils'

export function Card({
  children,
  className,
  padded = true,
  title,
}: {
  children: ReactNode
  className?: string
  padded?: boolean
  title?: ReactNode
}) {
  if (!padded) {
    return (
      <section className={cx('window p-[3px]', className)}>
        {title && <TitleBar title={title} className="mb-[3px]" />}
        <div className="well overflow-hidden p-[2px]">{children}</div>
      </section>
    )
  }
  return <section className={cx('window p-4', className)}>{children}</section>
}

export function TitleBar({
  title,
  action,
  className,
}: {
  title: ReactNode
  action?: ReactNode
  className?: string
}) {
  return (
    <div className={cx('titlebar flex min-h-[26px] items-center justify-between gap-3 px-2 py-0.5', className)}>
      <h2 className="min-w-0 truncate text-[12px] leading-5 font-bold text-white">{title}</h2>
      {action && <div className="shrink-0">{action}</div>}
    </div>
  )
}

export function CardHead({
  title,
  hint,
  action,
  className,
}: {
  title: ReactNode
  hint?: ReactNode
  action?: ReactNode
  className?: string
}) {
  return (
    <div className={cx('-mx-[13px] -mt-[13px] mb-3', className)}>
      <TitleBar title={title} />
      {(hint || action) && (
        <div className="mt-3 flex items-start justify-between gap-4 px-[13px]">
          <div className="min-w-0">{hint && <p className="text-[12px] leading-5 text-muted">{hint}</p>}</div>
          {action && <div className="shrink-0">{action}</div>}
        </div>
      )}
    </div>
  )
}
