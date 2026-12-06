import { useParole } from '../../lib/store'
import { config } from '../../lib/config'
import { Button } from '../common/Button'

const SOURCE_LABEL = {
  ens: `ENS tree (${config.ensNetworkLabel})`,
  hcs: 'HCS topic (Hedera mirror node)',
  gateway: 'Gateway',
  payer: 'Shared wallet balance',
} as const

export function LiveNotice() {
  const { live, setDemoMode } = useParole()
  if (!live.active || !live.ready) return null

  const errors = Object.entries(live.errors).filter(
    ([key]) => key !== 'gateway' || live.errors.hcs,
  ) as Array<[keyof typeof SOURCE_LABEL, string]>
  if (errors.length === 0 && live.warnings.length === 0) return null

  return (
    <div className="mb-6 space-y-2">
      {errors.map(([key, error]) => (
        <div
          key={key}
          className="window flex flex-wrap items-center justify-between gap-3 border-l-4 border-warn px-4 py-3 text-[13px] text-warn"
        >
          <p className="min-w-0 flex-1">
            <span className="font-medium">{SOURCE_LABEL[key]} didn't answer.</span>{' '}
            <span className="text-ink-dim">Showing the last data it returned. {error}</span>
          </p>
          {key === 'ens' && (
            <Button size="sm" onClick={() => setDemoMode(true)}>
              Show sample data
            </Button>
          )}
        </div>
      ))}
      {live.warnings.map((warning) => (
        <p
          key={warning}
          className="copy window border-l-4 border-warn px-4 py-3 text-[13px] text-ink-dim"
        >
          <span className="font-medium text-warn">Heads up — </span>
          {warning}
        </p>
      ))}
    </div>
  )
}
