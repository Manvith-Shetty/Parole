import { NavLink } from 'react-router-dom'
import { config, hashscanUrl, NETWORK_LABEL } from '../../lib/config'
import { treeAsset } from '../../lib/live/adapter'
import { useParole } from '../../lib/store'
import { cx, money } from '../../lib/utils'
import {
  IconActivity,
  IconAgents,
  IconAutopilot,
  IconOverview,
  IconPolicies,
  IconServices,
  IconSettings,
  IconSpending,
  IconWallet,
} from './icons'

export const NAV = [
  { to: '/', label: 'Overview', Icon: IconOverview, end: true },
  { to: '/agents', label: 'Agents', Icon: IconAgents },
  { to: '/services', label: 'Services', Icon: IconServices },
  { to: '/autopilot', label: 'Autopilot', Icon: IconAutopilot },
  { to: '/trading', label: 'Trading', Icon: IconSpending },
  { to: '/wallets', label: 'Wallets', Icon: IconWallet },
  { to: '/policies', label: 'Policies', Icon: IconPolicies },
  { to: '/activity', label: 'Activity', Icon: IconActivity },
  { to: '/settings', label: 'Settings', Icon: IconSettings },
]

export function Sidebar({ onNavigate }: { onNavigate?: () => void }) {
  const { network, live } = useParole()

  return (
    <nav aria-label="Main" className="window flex h-full w-[240px] shrink-0 flex-col p-[3px]">
      <div className="titlebar flex h-[28px] items-center gap-2 px-1.5">
        <img src="/parole-logo.svg" alt="" className="h-[18px] w-[18px] shrink-0 object-cover" />
        <span className="text-[13px] font-bold text-white">Parole</span>
      </div>

      <ul className="flex-1 space-y-0.5 overflow-y-auto p-2">
        {NAV.map(({ to, label, Icon, end }) => (
          <li key={to}>
            <NavLink
              to={to}
              end={end}
              onClick={onNavigate}
              className={({ isActive }) =>
                cx(
                  'flex h-9 items-center gap-3 px-2.5 text-[14px] focus-visible:outline-offset-[-3px]',
                  isActive
                    ? 'bg-accent font-bold text-white'
                    : 'text-ink hover:bg-accent-soft active:bg-accent/15',
                )
              }
            >
              {({ isActive }) => (
                <>
                  <Icon className={cx('h-[18px] w-[18px] shrink-0', isActive ? 'text-white' : 'text-accent')} />
                  {label}
                </>
              )}
            </NavLink>
          </li>
        ))}
      </ul>

      <div className="well m-1 space-y-3 px-3 py-3">
        {live.active ? <LiveFooter /> : (
          <div>
            <p className="text-[11.5px] text-muted">Network</p>
            <p className="mt-1 text-[13px] font-bold text-ink">{NETWORK_LABEL[network]}</p>
            <p className="mt-0.5 flex items-center gap-1.5 text-[12px] font-bold text-delegated">
              <span className="h-1.5 w-1.5 rounded-full bg-delegated" />
              Sample data, not connected
            </p>
          </div>
        )}
      </div>
    </nav>
  )
}

function SourceLine({ label, ok, detail }: { label: string; ok: boolean; detail?: string }) {
  return (
    <p className="mt-1 flex items-center gap-1.5 text-[12.5px] text-ink" title={detail}>
      <span className={cx('h-1.5 w-1.5 shrink-0 rounded-full', ok ? 'bg-authority' : 'bg-warn')} />
      {label}
      {!ok && <span className="text-[11.5px] text-warn">unreachable</span>}
    </p>
  )
}

function LiveFooter() {
  const { live } = useParole()
  const payer = live.snapshot?.payer
  return (
    <>
      <div>
        <p className="text-[11.5px] text-muted">Network</p>
        <SourceLine label={config.hederaNetworkName} ok={!live.errors.hcs} detail={live.errors.hcs} />
        <SourceLine label={`ENS · ${config.ensChainName}`} ok={!live.errors.ens} detail={live.errors.ens} />
      </div>
      <div>
        <p className="text-[11.5px] text-muted">Shared agent wallet</p>
        {payer ? (
          <>
            <a
              href={hashscanUrl('account', payer.id)}
              target="_blank"
              rel="noreferrer"
              className="mt-1 block font-mono text-[12px] text-accent underline hover:text-ink active:opacity-70"
            >
              {payer.id}
            </a>
            <p className="numeric mt-0.5 text-[12.5px] text-ink-dim">
              {payer.associated ? `${money(payer.token ?? 0)} ${treeAsset.symbol}` : `No ${treeAsset.symbol} yet`}
              <span className="text-faint"> · {payer.hbar.toFixed(2)} HBAR</span>
            </p>
          </>
        ) : (
          <p className="mt-1 text-[12.5px] text-faint">{live.ready ? 'Unavailable' : 'Loading…'}</p>
        )}
      </div>
    </>
  )
}

export function Wordmark({ compact = false }: { compact?: boolean }) {
  return (
    <span className="flex items-center gap-2.5">
      <img
        src="/parole-logo.svg"
        alt=""
        className="h-6 w-6 shrink-0 object-cover"
      />
      {!compact && (
        <span className="text-[14px] font-bold text-ink">
          Parole
        </span>
      )}
    </span>
  )
}
