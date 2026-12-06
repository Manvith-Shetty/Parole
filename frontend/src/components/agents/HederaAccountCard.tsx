import type { ReactNode } from 'react'
import type { Agent } from '../../lib/types'
import { config, hashscanUrl, liveHederaNetwork } from '../../lib/config'
import { accountStatus, usdc } from '../../lib/live/agentAccounts'
import { useParole } from '../../lib/store'
import { cx } from '../../lib/utils'
import { Pill } from '../common/Badge'
import { Card, CardHead } from '../common/Card'
import { IconExternal } from '../layout/icons'

export function HederaAccountCard({ agent, className }: { agent: Agent; className?: string }) {
  const { network } = useParole()
  const account = agent.hedera
  if (!account) return null

  const net = agent.mandate ? liveHederaNetwork : network
  const quarantined = account.quarantined ?? Boolean(!agent.mandate && agent.parole?.reason)
  const status = accountStatus(account.status, account.error)
  const { allowance, normalAllowance, quarantineAllowance } = account

  let shrink: ReactNode = null
  if (quarantined && allowance !== undefined) {
    shrink = (
      <>
        Allowance <span className="numeric font-bold text-warn">{usdc(allowance)}</span> while quarantined
        {normalAllowance !== undefined && normalAllowance !== allowance ? (
          <>
            , <span className="numeric text-ink">{usdc(normalAllowance)}</span> normally
          </>
        ) : null}
        .
      </>
    )
  } else if (!quarantined && quarantineAllowance !== undefined && quarantineAllowance !== allowance) {
    shrink = (
      <>
        Shrinks to <span className="numeric text-ink">{usdc(quarantineAllowance)}</span> while quarantined.
      </>
    )
  }

  return (
    <Card className={className}>
      <CardHead
        title="Hedera account"
        hint={
          agent.mandate
            ? `Its own account on ${config.hederaNetworkName}. It pays with its own key and pulls ${config.assetSymbol} from the treasury up to the allowance.`
            : `Sample data. Its own account; it pulls ${config.assetSymbol} from the treasury up to the allowance.`
        }
      />
      <dl className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4">
        <Cell label="Account">
          {account.accountId ? (
            <a
              href={account.hashscan ?? hashscanUrl('account', account.accountId, net)}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 font-mono text-[12.5px] text-ink underline-offset-4 hover:underline focus-visible:underline active:opacity-70"
            >
              {account.accountId}
              <IconExternal className="h-3 w-3 shrink-0 text-faint" />
            </a>
          ) : account.evmAddress ? (
            <span className="font-mono text-[12px] text-ink-dim" title={account.evmAddress}>
              {account.evmAddress.slice(0, 8)}…{account.evmAddress.slice(-6)}
            </span>
          ) : null}
        </Cell>
        {account.usdcBalance !== undefined && (
          <Cell label={`${config.assetSymbol} balance`}>
            <span className="numeric text-[15px] font-semibold">{usdc(account.usdcBalance)}</span>
          </Cell>
        )}
        {allowance !== undefined && (
          <Cell label="Allowance">
            <span className={cx('numeric text-[15px] font-semibold', quarantined ? 'text-warn' : 'text-ink')}>{usdc(allowance)}</span>
          </Cell>
        )}
        {status && (
          <Cell label="Status">
            <Pill tone={status.tone}>{status.label}</Pill>
          </Cell>
        )}
      </dl>
      {shrink && (
        <p className={cx('mt-3 border-t border-hairline pt-3 text-[12px] leading-5', quarantined ? 'text-ink-dim' : 'text-muted')}>
          {shrink} Hedera enforces it on the ledger, not just the runner.
        </p>
      )}
      {account.error && <p className="mt-2 text-[12px] leading-5 text-blocked">{account.error}</p>}
    </Card>
  )
}

function Cell({ label, children }: { label: string; children: ReactNode }) {
  if (children === null || children === undefined) return null
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-muted">{label}</dt>
      <dd className="mt-1 truncate text-[13px] text-ink">{children}</dd>
    </div>
  )
}
