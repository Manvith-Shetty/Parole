import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { useToast } from '../../app/toast'
import { config, etherscanUrl, NETWORK_LABEL, profile, switchNetwork } from '../../lib/config'
import { explain } from '../../lib/live/wallet'
import { useParole } from '../../lib/store'
import { cx } from '../../lib/utils'
import { Wordmark } from './Sidebar'
import { IconSearch } from './icons'

export const WALLET_ADDRESS = '0x8f3a…c921'

export function Topbar({
  onOpenCommand,
  onOpenNav,
}: {
  onOpenCommand: () => void
  onOpenNav: () => void
}) {
  const { network, setNetwork, demoMode, setDemoMode, live } = useParole()
  const testnet = network === 'hedera-testnet'

  return (
    <header className="window sticky top-3 z-30 flex h-12 items-center gap-2 px-2.5">
      <button
        type="button"
        onClick={onOpenNav}
        aria-label="Open navigation"
        className="bevel-btn flex h-8 w-8 items-center justify-center text-ink lg:hidden"
      >
        <svg viewBox="0 0 16 16" className="h-4 w-4" aria-hidden>
          <path d="M2.5 4.5h11M2.5 8h11M2.5 11.5h11" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
        </svg>
      </button>

      <span className="lg:hidden">
        <Wordmark compact />
      </span>

      <button
        type="button"
        onClick={onOpenCommand}
        className="well group hidden h-8 w-full max-w-sm items-center gap-2.5 px-2.5 text-left hover:bg-raised focus-visible:outline-offset-[-4px] active:bg-hairline/40 sm:flex"
      >
        <IconSearch className="h-3.5 w-3.5 text-ink-dim" />
        <span className="flex-1 truncate text-[12.5px] text-muted group-hover:text-ink-dim">
          Search agents, transactions, policies...
        </span>
        <kbd className="border border-line bg-surface px-1.5 py-0.5 font-mono text-[10.5px] text-muted">
          ⌘K
        </kbd>
      </button>

      <div className="flex flex-1 items-center justify-end gap-2">
        <button
          type="button"
          onClick={onOpenCommand}
          aria-label="Search"
          className="bevel-btn flex h-8 w-8 items-center justify-center text-ink sm:hidden"
        >
          <IconSearch className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => setDemoMode(!demoMode)}
          aria-pressed={demoMode}
          title={demoMode ? 'Showing sample data. Click to switch to live data.' : 'Switch to sample data'}
          className={cx(
            'bevel-btn h-8 items-center gap-2 px-3 text-[12px]',
            demoMode
              ? 'inline-flex bg-delegated-dim! font-bold text-delegated!'
              : 'hidden md:inline-flex',
          )}
        >
          {demoMode ? 'Sample data' : 'Demo Mode'}
          <span className={cx('h-2 w-2 rounded-full', demoMode ? 'bg-delegated' : 'bg-idle')} />
        </button>

        {live.active ? (
          <>
            <Dropdown
              label={
                <>
                  <span
                    className={cx(
                      'h-1.5 w-1.5 rounded-full',
                      live.errors.ens || live.errors.hcs ? 'bg-warn' : 'animate-pulse-dot bg-authority',
                    )}
                  />
                  <span className={cx('font-bold', profile === 'mainnet' ? 'text-warn' : 'text-ink')}>
                    {profile === 'mainnet' ? 'Mainnet' : 'Testnet'}
                  </span>
                  <span className="hidden text-muted lg:inline">
                    {config.hederaNetworkName} · {config.ensNetworkLabel}
                  </span>
                  <Chevron />
                </>
              }
              className="hidden sm:inline-flex"
              items={[
                {
                  label: 'Testnet (Hedera testnet · Sepolia)',
                  active: profile === 'testnet',
                  onSelect: () => profile !== 'testnet' && switchNetwork('testnet'),
                },
                {
                  label: 'Mainnet (real money)',
                  active: profile === 'mainnet',
                  onSelect: () => {
                    if (profile === 'mainnet') return
                    if (window.confirm('Switch to mainnet? Payments and trades there spend real USDC and ETH.')) switchNetwork('mainnet')
                  },
                },
              ]}
            />
            <WalletButton />
          </>
        ) : (
          <>
            <Dropdown
              label={
                <>
                  <span className="h-1.5 w-1.5 rounded-full bg-delegated" />
                  {NETWORK_LABEL[network]}
                  <Chevron />
                </>
              }
              className="hidden sm:inline-flex"
              items={[
                { label: NETWORK_LABEL['hedera-testnet'], active: testnet, onSelect: () => setNetwork('hedera-testnet') },
                { label: NETWORK_LABEL['hedera-mainnet'], active: !testnet, onSelect: () => setNetwork('hedera-mainnet') },
              ]}
            />
            <div
              title="A sample wallet. Nothing is connected."
              className="well hidden h-8 items-center gap-2 px-2.5 text-[12px] text-ink-dim md:flex"
            >
              <span className="text-muted">Sample</span>
              <span className="font-mono text-[11.5px]">{WALLET_ADDRESS}</span>
            </div>
          </>
        )}

        <UserMenu />
      </div>
    </header>
  )
}

function WalletButton() {
  const { live } = useParole()
  const { push } = useToast()
  const [busy, setBusy] = useState(false)

  if (live.account) {
    return (
      <a
        href={etherscanUrl('address', live.account)}
        target="_blank"
        rel="noreferrer"
        title={`Signs tree changes on ${config.ensNetworkLabel}`}
        className="bevel-btn hidden h-8 items-center gap-2 px-2.5 text-[12px] md:inline-flex"
      >
        <span className="font-mono text-[11.5px]">
          {live.account.slice(0, 6)}…{live.account.slice(-4)}
        </span>
        <span className="h-1.5 w-1.5 rounded-full bg-authority" aria-label="Connected" />
      </a>
    )
  }

  return (
    <button
      type="button"
      disabled={busy}
      onClick={async () => {
        if (!live.hasWallet) {
          push({
            tone: 'info',
            title: 'No browser wallet found',
            body: `Install MetaMask to revoke, renew or create agents on ${config.ensNetworkLabel}. Reading the tree needs no wallet.`,
          })
          return
        }
        setBusy(true)
        try {
          await live.connect()
        } catch (error) {
          push({ tone: 'blocked', title: 'Wallet not connected', body: explain(error) })
        } finally {
          setBusy(false)
        }
      }}
      className="bevel-btn hidden h-8 items-center gap-2 px-3 text-[12px] font-bold disabled:opacity-50 md:inline-flex"
    >
      {busy ? 'Connecting…' : 'Connect wallet'}
    </button>
  )
}

function Chevron() {
  return (
    <svg viewBox="0 0 12 12" className="h-2.5 w-2.5 text-ink" aria-hidden>
      <path d="M2 4h8L6 8.5z" fill="currentColor" />
    </svg>
  )
}

function useDismiss(open: boolean, close: () => void) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) close()
    }
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && close()
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open, close])
  return ref
}

function Dropdown({
  label,
  items,
  className,
}: {
  label: React.ReactNode
  items: { label: string; active?: boolean; onSelect: () => void }[]
  className?: string
}) {
  const [open, setOpen] = useState(false)
  const ref = useDismiss(open, () => setOpen(false))
  return (
    <div ref={ref} className={cx('relative', className)}>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="bevel-btn inline-flex h-8 items-center gap-2 px-2.5 text-[12px]"
      >
        {label}
      </button>
      {open && (
        <div className="absolute top-9 right-0 z-40 w-56 bg-surface p-[3px] shadow-[var(--shadow-floating)]">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              onClick={() => {
                item.onSelect()
                setOpen(false)
              }}
              className="flex w-full items-center justify-between px-3 py-1.5 text-left text-[12.5px] text-ink hover:bg-accent hover:text-white focus-visible:bg-accent focus-visible:text-white active:bg-accent/90"
            >
              {item.label}
              {item.active && <span aria-label="selected">●</span>}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

function UserMenu() {
  const navigate = useNavigate()
  const [open, setOpen] = useState(false)
  const ref = useDismiss(open, () => setOpen(false))
  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        aria-label="Account menu"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="bevel-btn flex h-8 w-8 items-center justify-center text-[11px] font-bold"
      >
        MS
      </button>
      {open && (
        <div className="absolute top-9 right-0 z-40 w-44 bg-surface p-[3px] shadow-[var(--shadow-floating)]">
          {[
            { label: 'Settings', to: '/settings' },
            { label: 'Activity', to: '/activity' },
          ].map((item) => (
            <button
              key={item.label}
              type="button"
              onClick={() => {
                setOpen(false)
                navigate(item.to)
              }}
              className="block w-full px-3 py-1.5 text-left text-[12.5px] text-ink hover:bg-accent hover:text-white focus-visible:bg-accent focus-visible:text-white active:bg-accent/90"
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
