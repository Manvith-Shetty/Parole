import { useEffect, useState } from 'react'
import type { Agent } from '../../lib/types'
import { hashscanUrl, liveHederaNetwork } from '../../lib/config'
import { useParole } from '../../lib/store'
import { cx, formatUtc, timeFromNow } from '../../lib/utils'
import { Card, CardHead } from '../common/Card'
import { IconExternal } from '../layout/icons'

export function ParoleDateCard({ agent, className }: { agent: Agent; className?: string }) {
  const { network } = useParole()
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 30_000)
    return () => window.clearInterval(timer)
  }, [])

  const parole = agent.parole
  if (!parole) return null
  const inherited = parole.by && parole.by !== agent.id
  const passed = Date.parse(parole.releaseAt) <= now
  const relative = passed ? 'passed, release pending' : timeFromNow(parole.releaseAt, now)

  return (
    <Card className={className}>
      <CardHead
        title="Parole date"
        hint={
          inherited
            ? `Set on ${parole.by}, which holds the quarantine. Hedera fires the release at this time.`
            : 'Hedera fires the release at this time. If the quarantine is cleared first, the release is ignored.'
        }
      />
      <div className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-2">
        <p className="text-[15px] text-ink">
          <span className="numeric font-semibold">{formatUtc(parole.releaseAt)}</span>{' '}
          <span className={cx('text-[12.5px]', passed ? 'text-muted' : 'text-warn')}>{relative}</span>
        </p>
        {parole.scheduleId && (
          <a
            href={hashscanUrl('schedule', parole.scheduleId, agent.mandate ? liveHederaNetwork : network)}
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1.5 font-mono text-[12.5px] text-ink-dim underline-offset-4 hover:text-ink hover:underline focus-visible:underline active:opacity-70"
          >
            Schedule {parole.scheduleId} on HashScan
            <IconExternal className="h-3.5 w-3.5 shrink-0" />
          </a>
        )}
      </div>
      {!agent.mandate && (
        <p className="mt-2 text-[12.5px] text-muted">
          Quarantined for <span className="font-mono text-ink-dim">{parole.reason}</span>
        </p>
      )}
    </Card>
  )
}
