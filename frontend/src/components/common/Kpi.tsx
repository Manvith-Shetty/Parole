import type { ReactNode } from 'react'
import { cx } from '../../lib/utils'

export function Kpi({
  label,
  value,
  footnote,
  tone = 'text-ink',
  chart,
}: {
  label: string
  value: ReactNode
  footnote?: ReactNode
  tone?: string
  chart?: ReactNode
}) {
  return (
    <div className="window flex flex-col justify-between p-4">
      <p className="text-[12px] font-bold text-ink-dim">{label}</p>
      <p className={cx('numeric well mt-2 px-2.5 py-2 text-[24px] leading-none font-bold', tone)}>{value}</p>
      <div className="mt-3 min-h-[18px]">
        {chart}
        {footnote && <p className="text-[12px] leading-4 text-muted">{footnote}</p>}
      </div>
    </div>
  )
}
