import { cx } from '../../lib/utils'

export function Skeleton({ className }: { className?: string }) {
  return (
    <div
      className={cx(
        'animate-pulse rounded bg-[linear-gradient(90deg,#14171c,#1b1f26,#14171c)] bg-[length:200%_100%]',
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
