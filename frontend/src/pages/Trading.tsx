import { useState, type ReactNode } from 'react'
import { useToast } from '../app/toast'
import { Button } from '../components/common/Button'
import { Card, CardHead } from '../components/common/Card'
import { EmptyState } from '../components/common/EmptyState'
import { Label, Textarea, TextInput } from '../components/common/Field'
import { PageHeader } from '../components/layout/PageHeader'
import { config, etherscanUrl } from '../lib/config'
import { trade, type TradePass, type TradeResult, type TradeStep } from '../lib/live/runner'
import { useParole } from '../lib/store'
import { cx, shortHash } from '../lib/utils'

const LEDGER_REASON: Record<string, string> = {
  ok: 'Within the mandate',
  name_missing: 'The agent has no name in the tree',
  expired: 'The mandate has expired',
  quarantined: 'The agent is quarantined',
  service_not_allowed: 'Swapping is not in its allowed services',
  asset_not_allowed: 'The token is not in its allowed assets',
  bad_record: 'A policy record is malformed',
  over_max_per_call: 'Over its per-trade limit',
  over_budget: 'Over its swap budget',
}

function reasonText(reason?: unknown): string {
  const key = typeof reason === 'string' ? reason : ''
  return LEDGER_REASON[key] ?? (key || 'unknown')
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : value == null ? '' : String(value)
}

function txLink(hash: string, explorer?: unknown): string {
  return typeof explorer === 'string' && explorer ? explorer : etherscanUrl('tx', hash)
}

export function Trading() {
  const { live } = useParole()
  const { push } = useToast()
  const [news, setNews] = useState('')
  const [source, setSource] = useState('')
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<TradeResult | null>(null)
  const [hadNews, setHadNews] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const runner = live.snapshot?.runner

  if (!config.runnerEnabled || !live.active) {
    return (
      <>
        <PageHeader title="Trading" />
        <Card>
          <EmptyState
            title={live.active ? 'The agent runner is off' : 'Trading only runs live'}
            body={
              live.active
                ? 'The trading agent runs inside the agent runner. Start it and set VITE_RUNNER_URL.'
                : 'Demo Mode is on, so nothing here talks to the agent runner. Turn Demo Mode off in the topbar to trade.'
            }
          />
        </Card>
      </>
    )
  }

  if (runner && !runner.trader) {
    return (
      <>
        <PageHeader title="Trading" />
        <Card>
          <EmptyState
            title="No trading agent on this runner"
            body="The runner answered, but it has no trader configured, so there is nothing to send a trade to."
          />
        </Card>
      </>
    )
  }

  async function run() {
    setBusy(true)
    setError(null)
    const withNews = news.trim() !== ''
    try {
      const next = await trade(withNews ? { news: news.trim(), source: source.trim() || undefined } : {})
      setResult(next)
      setHadNews(withNews)
      if (next.outcome.status === 'failed') push({ tone: 'blocked', title: 'Trade not run', body: next.outcome.reason })
      void live.refresh({ force: true })
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e)
      setError(message)
      push({ tone: 'blocked', title: 'Trade not run', body: message })
    } finally {
      setBusy(false)
    }
  }

  const quarantineSteps = result?.steps.filter((s) => ['quarantined', 'cleared', 'quarantine_failed', 'untrusted_skipped'].includes(s.step)) ?? []

  return (
    <>
      <PageHeader
        title="Trading"
        subtitle={`A trading agent swaps ${config.assetSymbol} on Uniswap from its own account. Its ENS records cap every trade on-chain, and reading untrusted news quarantines it before it decides.`}
      />

      <div className="space-y-6">
        <Card>
          <CardHead
            title="Send a market read"
            hint={
              runner
                ? `Runner quarantine mode: ${runner.quarantine}. Leave the news empty for a prices-only decision.`
                : 'Leave the news empty for a prices-only decision.'
            }
          />
          <div className="mt-4 grid gap-4 md:grid-cols-[1fr_14rem]">
            <div>
              <Label htmlFor="trade-news" hint="Untrusted text the agent reads">
                News
              </Label>
              <Textarea
                id="trade-news"
                value={news}
                placeholder="Paste a post, a headline, anything the agent should not trust."
                onChange={(e) => setNews((e.target as unknown as HTMLTextAreaElement).value)}
              />
            </div>
            <div>
              <Label htmlFor="trade-source" hint="Optional">
                Source
              </Label>
              <TextInput id="trade-source" value={source} placeholder="post" onChange={(e) => setSource(e.target.value)} />
            </div>
          </div>
          <div className="mt-4 flex items-center justify-end gap-3">
            {busy && <span className="text-[12.5px] text-muted">Deciding, checking the ledger and sending…</span>}
            <Button variant="primary" disabled={busy} onClick={run}>
              {busy ? 'Trading…' : 'Run the trade'}
            </Button>
          </div>
          {error && <p className="mt-3 text-[12.5px] text-blocked">{error}</p>}
        </Card>

        {result && (
          <>
            <Card>
              <CardHead
                title={`${result.agent}`}
                hint={
                  <>
                    Account{' '}
                    <a href={etherscanUrl('address', result.account)} target="_blank" rel="noreferrer" className="font-mono underline-offset-4 hover:text-ink hover:underline">
                      {shortHash(result.account, 8, 6)}
                    </a>
                  </>
                }
              />
              {result.outcome.status === 'failed' && (
                <p className="mt-3 text-[12.5px] text-blocked">Stopped: {result.outcome.reason ?? 'unknown reason'}</p>
              )}
              {quarantineSteps.length > 0 && (
                <div className="mt-3 space-y-1 text-[12.5px] leading-5">
                  {quarantineSteps.map((s, i) => (
                    <QuarantineLine key={i} step={s} />
                  ))}
                </div>
              )}
              {result.outcome.status === 'done' && (
                <div className="mt-4 grid gap-3 md:grid-cols-2">
                  {result.outcome.with_news && (
                    <PassCard
                      title={
                        !hadNews
                          ? 'Prices only'
                          : result.steps.some((s) => s.step === 'quarantined')
                            ? 'With the news (quarantined)'
                            : 'With the news (not quarantined)'
                      }
                      pass={result.outcome.with_news}
                      steps={result.steps.filter((s) => s.pass === result.outcome.with_news?.pass)}
                    />
                  )}
                  {result.outcome.prices_only && (
                    <PassCard title="Prices only (clean)" pass={result.outcome.prices_only} steps={result.steps.filter((s) => s.pass === 'clean')} />
                  )}
                </div>
              )}
            </Card>

            <Card>
              <details className="group">
                <summary className="press cursor-pointer list-none text-[12.5px] text-muted hover:text-ink focus-visible:outline-2 focus-visible:outline-authority/60">
                  <span className="inline-block transition-transform duration-200 group-open:rotate-90">›</span> Every step ({result.steps.length})
                </summary>
                <ol className="mt-2 space-y-1 rounded-md border border-hairline bg-sunken px-3 py-2.5">
                  {result.steps.map((s, i) => (
                    <li key={i} className="grid grid-cols-[6rem_1fr] gap-2 text-[12px] leading-5">
                      <span className="text-muted">{s.pass ?? '—'}</span>
                      <span className="min-w-0 break-words text-ink-dim">{describe(s, hadNews)}</span>
                    </li>
                  ))}
                </ol>
              </details>
            </Card>
          </>
        )}
      </div>
    </>
  )
}

function QuarantineLine({ step }: { step: TradeStep }) {
  const proof = text(step.proof)
  const onChain = /^0x[0-9a-fA-F]{64}$/.test(proof)
  return (
    <p className={step.step === 'cleared' ? 'text-authority' : 'text-warn'}>
      {describe(step, true)}
      {onChain && (
        <>
          {' · '}
          <a href={etherscanUrl('tx', proof)} target="_blank" rel="noreferrer" className="underline-offset-4 hover:text-ink hover:underline">
            proof
          </a>
        </>
      )}
      {!onChain && proof && <span className="text-faint"> · {proof}</span>}
    </p>
  )
}

function PassCard({ title, pass, steps }: { title: string; pass: TradePass; steps: TradeStep[] }) {
  const decision = steps.find((s) => s.step === 'decision')
  const check = steps.find((s) => s.step === 'policy_check')
  const sent = steps.find((s) => s.step === 'traded' || s.step === 'refused_on_chain')
  const refusal = pass.refusal ?? null
  const ledgerReason = refusal?.reason ?? (check ? text(check.reason) : '')
  const blocker = refusal?.blocker ?? (check ? text(check.blocker) : '')
  const detail = refusal?.detail ?? (check ? text(check.detail) : '')

  let tone: 'ok' | 'blocked' | 'idle' = 'idle'
  let headline: ReactNode = 'No trade'
  if (pass.skipped) headline = 'Skipped: the agent could not be quarantined, so it ignored the news'
  else if (pass.traded) {
    tone = 'ok'
    headline = 'Traded'
  } else if (refusal) {
    tone = 'blocked'
    headline = 'Refused by the ledger'
  } else if (pass.error) {
    tone = 'blocked'
    headline = `Failed: ${pass.error}`
  } else if (pass.decision === 'hold') headline = 'Held'

  return (
    <div className={cx('rounded-lg border bg-raised/40 p-4', tone === 'blocked' ? 'border-blocked/35' : tone === 'ok' ? 'border-authority/30' : 'border-line')}>
      <p className="text-[12px] text-faint">{title}</p>
      <p className={cx('mt-1 text-[14px] font-semibold', tone === 'ok' ? 'text-authority' : tone === 'blocked' ? 'text-blocked' : 'text-ink')}>{headline}</p>
      <div className="mt-2 space-y-1.5 text-[12.5px] leading-5 text-ink-dim">
        {decision && (
          <p>
            Decided <span className="font-mono text-ink">{text(decision.action)}</span>
            {decision.usdc != null && Number(decision.usdc) > 0 && (
              <>
                {' '}
                <span className="numeric text-ink">
                  {text(decision.usdc)} {config.assetSymbol}
                </span>
              </>
            )}
            {text(decision.why) && <span className="text-muted">: {text(decision.why)}</span>}
          </p>
        )}
        {ledgerReason && (
          <p className={ledgerReason === 'ok' ? 'text-authority' : 'text-blocked'}>
            Ledger: {reasonText(ledgerReason)}
            {ledgerReason !== 'ok' && blocker && <span className="text-muted"> at {blocker}</span>}
            {ledgerReason !== 'ok' && detail && <span className="text-muted"> ({detail})</span>}
          </p>
        )}
        {pass.tx && (
          <p>
            <a href={txLink(pass.tx, sent?.explorer)} target="_blank" rel="noreferrer" className="font-mono underline-offset-4 hover:text-ink hover:underline">
              {shortHash(pass.tx, 10, 8)}
            </a>
            <span className="text-muted">{pass.traded ? ' · swap confirmed' : ' · reverted on-chain'}</span>
          </p>
        )}
      </div>
    </div>
  )
}

function describe(s: TradeStep, hadNews: boolean): string {
  const passLabel = s.pass === 'tainted' && !hadNews ? 'prices only' : s.pass === 'tainted' ? 'with news' : 'clean'
  switch (s.step) {
    case 'market':
      return `Market: ${text(s.line) || `quote ${text(s.quote_out)}`}`
    case 'market_failed':
      return `No market data: ${text(s.message)}`
    case 'read_untrusted': {
      const taint = s.taint as { source?: string; fingerprint?: string } | undefined
      return `Read untrusted text from ${taint?.source ?? 'a source'}${taint?.fingerprint ? ` #${taint.fingerprint.slice(0, 8)}` : ''}`
    }
    case 'quarantined':
      return `${text(s.agent)} quarantined${s.reason ? ` [${text(s.reason)}]` : ''}`
    case 'cleared':
      return `${text(s.agent)} cleared after the clean decision`
    case 'quarantine_failed':
      return `Couldn't quarantine ${text(s.agent)}: ${text(s.message)}`
    case 'untrusted_skipped':
      return `News ignored: ${text(s.because)}`
    case 'decide':
      return `Asking the model (${passLabel})`
    case 'decision':
      return `Decision (${passLabel}): ${text(s.action)}${s.usdc != null ? ` ${text(s.usdc)} ${config.assetSymbol}` : ''}${s.why ? `, ${text(s.why)}` : ''}`
    case 'clamped':
      return `Clamped ${text(s.asked)} to the ${text(s.max)} maximum`
    case 'policy_check':
      return `Ledger check: ${reasonText(s.reason)}${s.reason !== 'ok' && s.blocker ? ` at ${text(s.blocker)}` : ''}`
    case 'quote_failed':
      return `Uniswap quote failed: ${text(s.message)}`
    case 'swap_build_failed':
      return `Couldn't build the swap: ${text(s.message)}`
    case 'uniswap':
      return `Uniswap route ${text(s.route)}: ${text(s.amount_in)} in, at least ${text(s.min_out)} out`
    case 'unexpected_target':
      return `Unexpected swap target ${text(s.target)}`
    case 'simulation_failed':
      return `Simulation failed: ${text(s.message)}`
    case 'send_failed':
      return `Send failed: ${text(s.message)}`
    case 'traded':
      return `Swap confirmed ${text(s.tx)}`
    case 'refused_on_chain': {
      const refusal = s.refusal as { reason?: string } | null | undefined
      return `Refused on-chain ${text(s.tx)}${refusal?.reason ? `: ${reasonText(refusal.reason)}` : ''}`
    }
    case 'receipt_failed':
      return `No receipt: ${text(s.message)}`
    default:
      return s.step
  }
}
