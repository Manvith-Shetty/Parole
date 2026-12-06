import { useEffect, useState } from 'react'
import { matchPath, useLocation } from 'react-router-dom'
import { NETWORK_LABEL, profile } from '../../lib/config'
import { useParole } from '../../lib/store'
import { cx } from '../../lib/utils'
import { NAV } from './Sidebar'

function useClock() {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), 30_000)
    return () => clearInterval(timer)
  }, [])
  return now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false })
}

export function Taskbar({ onStart, startLabel }: { onStart: () => void; startLabel: string }) {
  const { pathname } = useLocation()
  const { network, live } = useParole()
  const clock = useClock()
  const current =
    NAV.find(({ to, end }) => matchPath({ path: to, end: !!end }, pathname)) ??
    NAV.find(({ to }) => to !== '/' && pathname.startsWith(to)) ??
    NAV[0]
  const Icon = current.Icon
  const networkLabel = live.active ? (profile === 'mainnet' ? 'Mainnet' : 'Testnet') : NETWORK_LABEL[network]

  return (
    <footer className="fixed inset-x-0 bottom-0 z-[46] flex h-9 items-center gap-1.5 bg-surface px-1 shadow-[inset_0_1px_#ffffff,0_-1px_#9a98a3]">
      <button
        type="button"
        onClick={onStart}
        title={startLabel}
        aria-label={startLabel}
        className="bevel-btn flex h-[28px] shrink-0 items-center gap-1.5 px-2 text-[12.5px] font-bold"
      >
        <img src="/parole-logo.svg" alt="" className="h-4 w-4 object-cover" />
        <span>Parole</span>
      </button>
      <span aria-hidden className="mx-0.5 h-6 border-l border-line shadow-[1px_0_#ffffff]" />
      <div
        aria-current="page"
        className="flex h-[28px] min-w-0 items-center gap-2 bg-[repeating-conic-gradient(#f6f5f8_0%_25%,#e4e2e8_0%_50%)] bg-[length:2px_2px] px-2.5 text-[12.5px] font-bold text-ink shadow-[var(--shadow-pressed)] sm:w-44"
      >
        <Icon className="h-4 w-4 shrink-0 text-accent" />
        <span className="truncate">{current.label}</span>
      </div>
      <div className="well ml-auto flex h-[28px] shrink-0 items-center gap-3 px-2.5 text-[12px]">
        <span className="hidden items-center gap-1.5 sm:flex">
          <span className={cx('h-2 w-2 rounded-full', live.active ? 'bg-authority' : 'bg-delegated')} />
          <span className="font-bold text-ink">{networkLabel}</span>
          <span className={cx('font-bold', live.active ? 'text-authority' : 'text-delegated')}>
            {live.active ? 'Live' : 'Sample data'}
          </span>
        </span>
        <span className="numeric text-ink">{clock}</span>
      </div>
    </footer>
  )
}
