import type { ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { NETWORK_LABEL, config, hashscanUrl } from '../../lib/config'
import { accountStatus, usdc } from '../../lib/live/agentAccounts'
import { useParole } from '../../lib/store'
import { cx } from '../../lib/utils'
import { Pill } from '../common/Badge'
import { Card, CardHead } from '../common/Card'

export interface AccountRow {
  agent?: string
  accountId?: string
  evmAddress?: string
  usdcBalance?: number
  allowance?: number
  normalAllowance?: number
  status?: string
  error?: string
  quarantined?: boolean
  hashscan?: string
}

export function AgentAccounts({
  treasury,
  rows,
  network,
  hint,
  empty,
  warning,
}: {
  treasury?: AccountRow
  rows: AccountRow[]
  network: string
  hint: ReactNode
  empty?: ReactNode
  warning?: ReactNode
}) {
  const { index } = useParole()
  const label = NETWORK_LABEL[network.includes('mainnet') ? 'hedera-mainnet' : 'hedera-testnet']

  return (
    <Card>
      <CardHead title={`Agent accounts on ${label}`} hint={hint} />
      {warning && <p className="mb-3 text-[12.5px] leading-5 text-warn">{warning}</p>}
      <div className="overflow-x-auto">
        <table className="w-full min-w-[640px] border-collapse">
          <thead>
            <tr className="border-b border-line text-left">
              {['Account', 'Hedera id', `${config.assetSymbol} held`, 'Allowance', 'Status'].map((head, i) => (
                <th key={head} className={cx('pr-4 pb-2 text-[12px] font-normal text-faint', (i === 2 || i === 3) && 'text-right')}>
                  {head}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {treasury && (
              <tr className="border-b border-hairline">
                <td className="py-2.5 pr-4">
                  <span className="block text-[13px] font-bold text-ink">Treasury</span>
                  <span className="block text-[11.5px] text-faint">Holds the {config.assetSymbol}, grants the allowances</span>
                </td>
                <td className="py-2.5 pr-4">
                  <AccountLink row={treasury} network={network} />
                </td>
                <td className="numeric py-2.5 pr-4 text-right text-[13px] text-ink">
                  {treasury.usdcBalance !== undefined ? usdc(treasury.usdcBalance) : null}
                </td>
                <td className="py-2.5 pr-4 text-right text-[12px] text-faint">grantor</td>
                <td className="py-2.5">
                  <StatusPill row={treasury} />
                </td>
              </tr>
            )}
            {rows.map((row, i) => {
              const agent = row.agent ? index[row.agent] : undefined
              return (
                <tr key={row.agent || row.accountId || i} className="border-b border-hairline last:border-0">
                  <td className="py-2.5 pr-4 pl-3">
                    {agent ? (
                      <Link
                        to={`/agents/${agent.id}`}
                        className="text-[13px] text-ink underline-offset-4 hover:text-authority hover:underline focus-visible:underline active:opacity-70"
                      >
                        {agent.name}
                      </Link>
                    ) : (
                      <span className="font-mono text-[12.5px] text-ink">{row.agent || 'Unknown agent'}</span>
                    )}
                    {row.error && <span className="block max-w-[32ch] text-[11.5px] text-blocked">{row.error}</span>}
                  </td>
                  <td className="py-2.5 pr-4">
                    <AccountLink row={row} network={network} />
                  </td>
                  <td className="numeric py-2.5 pr-4 text-right text-[13px] text-ink">
                    {row.usdcBalance !== undefined ? usdc(row.usdcBalance) : null}
                  </td>
                  <td className="py-2.5 pr-4 text-right">
                    {row.allowance !== undefined && (
                      <span className={cx('numeric block text-[13px]', row.quarantined ? 'font-bold text-warn' : 'text-ink')}>
                        {usdc(row.allowance)}
                      </span>
                    )}
                    {row.quarantined && row.normalAllowance !== undefined && row.normalAllowance !== row.allowance && (
                      <span className="numeric block text-[11.5px] text-faint">{usdc(row.normalAllowance)} normally</span>
                    )}
                  </td>
                  <td className="py-2.5">
                    <StatusPill row={row} />
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
      {rows.length === 0 && empty && <p className="mt-3 text-[12.5px] text-muted">{empty}</p>}
    </Card>
  )
}

function AccountLink({ row, network }: { row: AccountRow; network: string }) {
  if (row.accountId) {
    return (
      <a
        href={row.hashscan ?? hashscanUrl('account', row.accountId, network)}
        target="_blank"
        rel="noreferrer"
        className="font-mono text-[12.5px] text-ink-dim underline-offset-4 hover:text-ink hover:underline focus-visible:underline active:opacity-70"
      >
        {row.accountId}
      </a>
    )
  }
  if (row.evmAddress) {
    return (
      <span className="font-mono text-[12px] text-faint" title={row.evmAddress}>
        {row.evmAddress.slice(0, 8)}…{row.evmAddress.slice(-6)}
      </span>
    )
  }
  return null
}

function StatusPill({ row }: { row: AccountRow }) {
  const status = accountStatus(row.status, row.error)
  return status ? <Pill tone={status.tone}>{status.label}</Pill> : null
}
