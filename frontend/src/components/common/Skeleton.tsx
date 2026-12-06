import { cx } from '../../lib/utils'

export function Skeleton({ className }: { className?: string }) {
  return (
    <div
      className={cx(
        'animate-pulse bg-hairline/70',
        className,
      )}
    />
  )
}

export function SkeletonKpis() {
  return (
    <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
      {Array.from({ length: 4 }, (_, i) => (
        <Skeleton key={i} className="h-[122px] w-full rounded-xl" />
      ))}
    </div>
  )
}
