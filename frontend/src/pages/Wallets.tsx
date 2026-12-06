import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { formatEther, getAddress, parseEther, type Address } from 'viem'
import { useToast } from '../app/toast'
import { Pill } from '../components/common/Badge'
import { Button } from '../components/common/Button'
import { Card, CardHead } from '../components/common/Card'
import { EmptyState } from '../components/common/EmptyState'
import { PageHeader } from '../components/layout/PageHeader'
import { config, etherscanUrl, hashscanUrl } from '../lib/config'
import {
  authorizeWatcher,
  balanceOf,
  createTopic,
  fund,
  getGatewayWallet,
  getRunnerWallets,
  same,
  setSigner,
  setTrader,
  traderOf,
  watcherCanWrite,
  type GatewayWallet,
  type HederaWallet,
  type RunnerWallets,
} from '../lib/live/agentWallets'
import type { EnsNode } from '../lib/live/ens'
import { connect, currentAccount, explain, hasInjectedWallet } from '../lib/live/wallet'
import { liveOnly } from '../lib/demo'
import { accountsMode, accountsNetwork, accountsToken, parseAgentAccounts } from '../lib/live/agentAccounts'
import { readAccount } from '../lib/live/hedera'
import { AgentAccounts, type AccountRow } from '../components/wallets/AgentAccounts'
import { SAMPLE_TREASURY } from '../data/mockData'
import { useParole } from '../lib/store'
import { shortHash } from '../lib/utils'

const GAS_WATCHER = parseEther('0.005')
const GAS_TRADER = parseEther('0.01')
const LOW_GAS = parseEther('0.001')

interface Status {
  watcherOk: Record<string, boolean>
  traderAgent?: Address
  watcherGas?: bigint
  traderGas?: bigint
}

export function Wallets() {
  const { live, agents, network } = useParole()
  const { push } = useToast()
  const [account, setAccount] = useState<Address | undefined>()
  const [runner, setRunner] = useState<RunnerWallets | null>(null)
  const [gateway, setGateway] = useState<GatewayWallet | null>(null)
  const [runnerError, setRunnerError] = useState<string | null>(null)
  const [status, setStatus] = useState<Status>({ watcherOk: {} })
  const [busy, setBusy] = useState<string | null>(null)
  const [topic, setTopic] = useState<string | null>(null)
  const [treasuryUsdc, setTreasuryUsdc] = useState<number | undefined>()

  const nodes: EnsNode[] = (live.snapshot?.ens?.nodes ?? []).filter((n) => n.status === 'active')

  const load = useCallback(async () => {
    try {
      setRunner(await getRunnerWallets())
      setRunnerError(null)
    } catch (e) {
      setRunnerError(e instanceof Error ? e.message : String(e))
    }
    try {
      setGateway(await getGatewayWallet())
    } catch {
      setGateway(null)
    }
  }, [])

  const reachable = live.active && config.runnerEnabled
  useEffect(() => {
    if (!reachable) return
    void load()
    void currentAccount().then(setAccount).catch(() => undefined)
    const id = window.setInterval(() => void load(), 15000)
    return () => window.clearInterval(id)
  }, [load, reachable])

  const nodeKey = nodes.map((n) => `${n.name}:${n.records?.raw.quarantined ?? ''}:${n.records?.signer ?? ''}`).join('|')
  useEffect(() => {
    if (!runner) return
    let stop = false
    void (async () => {
      const watcherOk: Record<string, boolean> = {}
      for (const node of nodes) watcherOk[node.name] = await watcherCanWrite(node, runner.watcher)
      const traderAgent = runner.trader_account ? await traderOf(runner.trader_account) : undefined
      const [watcherGas, traderGas] = await Promise.all([balanceOf(runner.watcher), balanceOf(runner.trader)]).catch(() => [undefined, undefined])
      if (!stop) setStatus({ watcherOk, traderAgent, watcherGas, traderGas })
    })()
    return () => {
      stop = true
    }
  }, [runner?.watcher, runner?.trader, runner?.trader_account, nodeKey])

  const treasuryId = runner?.hedera.account_id ?? undefined
  useEffect(() => {
    if (!treasuryId) return
    let stop = false
    void readAccount(treasuryId)
      .then((a) => {
        if (!stop) setTreasuryUsdc(a.token)
      })
      .catch(() => undefined)
    return () => {
      stop = true
    }
  }, [treasuryId, runner])

  if (!reachable) {
    const sampleRows: AccountRow[] = agents
      .filter((a) => a.hedera)
      .map((a) => ({ agent: a.id, ...a.hedera, quarantined: Boolean(a.parole?.reason) }))
    return (
      <>
        <PageHeader title="Wallets" />
        <div className="space-y-6">
          {!live.active && sampleRows.length > 0 && (
            <AgentAccounts
              treasury={{ ...SAMPLE_TREASURY, status: 'ready' }}
              rows={sampleRows}
              network={network}
              hint={`Sample data. Each agent pays from its own Hedera account with its own key and pulls ${config.assetSymbol} from the treasury only up to its allowance. Quarantine shrinks the allowance on the ledger.`}
            />
          )}
          <Card>
            <EmptyState
              title={live.active ? 'The agent runner is off' : 'Live wallets need a runner'}
              body={live.active ? 'Start the agent runner and set VITE_RUNNER_URL.' : liveOnly('the wallets Parole created')}
            />
          </Card>
        </div>
      </>
    )
  }

  const allowances = live.snapshot?.treasuryAllowances ?? []
  const ledgerAllowance = (spender?: string) =>
    spender ? allowances.find((a) => a.spender === spender && a.tokenId === config.assetTokenId)?.amount : undefined
  const accountsOff = runner ? accountsMode(runner) === 'off' : false
  const runnerNetwork = runner ? (accountsNetwork(runner) ?? config.hederaNetwork) : config.hederaNetwork
  const runnerToken = runner ? accountsToken(runner) : undefined
  const ownQuarantine = (name?: string) => Boolean(name && live.nodes[name]?.records?.quarantined)
  const reported = runner && !accountsOff ? parseAgentAccounts(runner) : []
  const accountRows: AccountRow[] = reported.map((a) => {
    const agent = agents.find((g) => g.id === a.agent)
    return {
      ...a,
      allowance: ledgerAllowance(a.accountId) ?? a.allowance,
      normalAllowance: a.normalAllowance ?? agent?.hedera?.normalAllowance,
      quarantined: a.quarantined ?? agent?.hedera?.quarantined ?? ownQuarantine(a.agent),
    }
  })
  for (const a of accountsOff ? [] : allowances) {
    if (a.tokenId !== config.assetTokenId || accountRows.some((r) => r.accountId === a.spender)) continue
    const agent = agents.find((g) => g.hedera?.accountId === a.spender)
    accountRows.push({
      agent: agent?.id,
      accountId: a.spender,
      allowance: a.amount,
      quarantined: agent?.hedera?.quarantined ?? ownQuarantine(agent?.id),
    })
  }

  async function act(label: string, run: () => Promise<string | void>) {
    setBusy(label)
    try {
      const note = await run()
      push({ tone: 'success', title: label, body: note || 'Done.' })
      await load()
      void live.refresh({ force: true })
    } catch (e) {
      push({ tone: 'blocked', title: label, body: explain(e, 'the root wallet') })
    } finally {
      setBusy(null)
    }
  }

  const signerMissing = runner ? nodes.filter((n) => runner.signers[n.name] && !same(n.records?.signer, runner.signers[n.name])) : []
  const watcherMissing = runner ? nodes.filter((n) => n.resolver && status.watcherOk[n.name] === false) : []
  const traderWrong = Boolean(runner?.trader_account && status.traderAgent && !same(status.traderAgent, runner.trader))
  const gasMissing = (runner && [
    status.watcherGas !== undefined && status.watcherGas < LOW_GAS ? 'watcher' : null,
    runner.trading && status.traderGas !== undefined && status.traderGas < LOW_GAS ? 'trader' : null,
  ].filter(Boolean)) as string[]
  const todo = signerMissing.length + watcherMissing.length + (traderWrong ? 1 : 0) + (gasMissing?.length ?? 0)

  async function authorizeAll() {
    if (!runner) return
    await act('Authorize the agent wallets', async () => {
      if (!account) setAccount(await connect())
      const done: string[] = []
      for (const node of signerMissing) {
        await setSigner(node, runner.signers[node.name])
        done.push(`signer for ${node.name}`)
      }
      for (const node of watcherMissing) {
        const r = await authorizeWatcher(getAddress(node.resolver!.toLowerCase()), runner.watcher)
        done.push(`watcher on ${node.name}${r.revoked.length ? ` (old watcher removed)` : ''}`)
      }
      if (traderWrong && runner.trader_account) {
        await setTrader(runner.trader_account, runner.trader)
        done.push('trading key')
      }
      if (status.watcherGas !== undefined && status.watcherGas < LOW_GAS) {
        await fund(runner.watcher, GAS_WATCHER)
        done.push('watcher gas')
      }
      if (runner.trading && status.traderGas !== undefined && status.traderGas < LOW_GAS) {
        await fund(runner.trader, GAS_TRADER)
        done.push('trader gas')
      }
      return done.length ? `Approved: ${done.join(', ')}.` : 'Nothing was missing.'
    })
  }

  return (
    <>
      <PageHeader
        title="Wallets"
        subtitle="You are root: your browser wallet owns the tree and approves everything. Parole created every other wallet itself and keeps their keys in a file on its own server, never in env and never in this page."
      />

      <div className="space-y-6">
        <Card>
          <CardHead
            title="Root (your wallet)"
            hint={`The wallet that deployed the tree on ${config.ensNetworkLabel}. It signs every approval on this page.`}
            action={
              account ? (
                <AddressLink address={account} />
              ) : (
                <Button variant="primary" disabled={!hasInjectedWallet()} onClick={() => void connect().then(setAccount).catch((e) => push({ tone: 'blocked', title: 'Connect', body: explain(e) }))}>
                  {hasInjectedWallet() ? 'Connect wallet' : 'No browser wallet found'}
                </Button>
              )
            }
          />
        </Card>

        {runnerError && (
          <Card>
            <p className="text-[12.5px] text-blocked">{runnerError}</p>
          </Card>
        )}

        {runner && (
          <Card>
            <CardHead
              title={`Ethereum wallets Parole created (${config.ensNetworkLabel})`}
              hint={`Key file on the runner: ${runner.key_file}`}
              action={
                <Button variant="primary" disabled={busy !== null || todo === 0} onClick={() => void authorizeAll()}>
                  {busy === 'Authorize the agent wallets' ? 'Approving in your wallet…' : todo === 0 ? 'All authorized' : `Authorize ${todo} item${todo === 1 ? '' : 's'}`}
                </Button>
              }
            />
            <div className="mt-4 divide-y divide-hairline">
              <Row
                title="Watcher"
                what="Writes quarantined on a name. It can't change any other record."
                address={runner.watcher}
                checks={[
                  ...nodes.map((n) => ({ label: n.name, ok: status.watcherOk[n.name] })),
                  { label: gasLabel(status.watcherGas), ok: status.watcherGas === undefined ? undefined : status.watcherGas >= LOW_GAS },
                ]}
                actions={
                  <Button size="sm" disabled={busy !== null} onClick={() => void act('Send gas to the watcher', async () => void (await fund(runner.watcher, GAS_WATCHER)))}>
                    Send {formatEther(GAS_WATCHER)} ETH
                  </Button>
                }
              />
              <Row
                title="Trader"
                what="The only key that can ask the trading account to swap. The money stays in the account."
                address={runner.trader}
                checks={
                  runner.trader_account
                    ? [
                        { label: `account ${shortHash(runner.trader_account, 6, 4)}`, ok: status.traderAgent ? same(status.traderAgent, runner.trader) : undefined },
                        { label: gasLabel(status.traderGas), ok: status.traderGas === undefined ? undefined : status.traderGas >= LOW_GAS },
                      ]
                    : [{ label: 'set PAROLE_ACCOUNT on the runner', ok: undefined }]
                }
                actions={
                  <Button size="sm" disabled={busy !== null} onClick={() => void act('Send gas to the trader', async () => void (await fund(runner.trader, GAS_TRADER)))}>
                    Send {formatEther(GAS_TRADER)} ETH
                  </Button>
                }
              />
              {Object.entries(runner.signers).map(([name, signer]) => {
                const node = nodes.find((n) => n.name === name)
                return (
                  <Row
                    key={name}
                    title={`Payment signer · ${name}`}
                    what="Signs each payment so the gateway knows it really comes from this agent. Holds no money."
                    address={signer}
                    checks={[{ label: node ? 'signer record' : 'not in the tree', ok: node ? same(node.records?.signer, signer) : undefined }]}
                  />
                )
              })}
            </div>
          </Card>
        )}

        <Card>
          <CardHead
            title={`Hedera wallets Parole created (${config.hederaNetwork})`}
            hint="Fund each one from any Hedera wallet (HashPack, an exchange). Send a few HBAR to the address first; Parole activates the account and opens it to USDC by itself, then send USDC."
          />
          <div className="mt-4 divide-y divide-hairline">
            {runner && (
              <HederaRow
                title="Treasury (runner)"
                what={`Holds the ${config.assetSymbol} and records quarantines. Each agent pays from its own account below and pulls from here up to its allowance; with PAROLE_AGENT_ACCOUNTS=off this wallet pays for every agent.`}
                wallet={runner.hedera}
              />
            )}
            {gateway ? (
              <HederaRow title="Gateway wallet" what="Pays the tiny fee for each receipt and refusal on the public log." wallet={gateway.hedera} />
            ) : (
              <p className="py-3 text-[12.5px] text-muted">The gateway didn't answer, so its wallet isn't shown.</p>
            )}
          </div>
        </Card>

        {runner && (
          <AgentAccounts
            treasury={{
              accountId: runner.hedera.account_id ?? undefined,
              evmAddress: runner.hedera.evm_address,
              usdcBalance: treasuryUsdc,
              status: runner.hedera.status,
            }}
            rows={accountRows}
            network={runnerNetwork}
            warning={
              runnerToken && runnerToken !== config.assetTokenId
                ? `The runner funds agents in ${runnerToken}, but this page reads ${config.assetSymbol} as ${config.assetTokenId}, so ledger allowances are not shown and the figures come from the runner.`
                : undefined
            }
            hint={`Each agent pays from its own account with its own key. The treasury grants it a ${config.assetSymbol} allowance (the budget left on its name); quarantine shrinks it on Hedera. Allowances are read from the mirror node when it answers.`}
            empty={
              accountsOff
                ? 'PAROLE_AGENT_ACCOUNTS is off on the runner, so the treasury pays for every agent from the shared wallet.'
                : "The runner didn't report any agent accounts and the treasury has granted no allowances yet."
            }
          />
        )}

        {gateway && runner && (
          <Card>
            <CardHead
              title="Public audit log (HCS topic)"
              hint="Both Parole wallets can write to it; nobody else can."
              action={
                gateway.topic || topic ? (
                  <a href={hashscanUrl('topic', gateway.topic ?? topic ?? '')} target="_blank" rel="noreferrer" className="font-mono text-[12.5px] underline-offset-4 hover:underline">
                    {gateway.topic ?? topic}
                  </a>
                ) : (
                  <Button
                    disabled={busy !== null || gateway.hedera.status !== 'ready'}
                    onClick={() => void act('Create the audit topic', async () => {
                      const id = await createTopic([runner.hedera.public_key])
                      setTopic(id)
                      return `Topic ${id} created. Set HCS_TOPIC_ID=${id} on the gateway and the runner, and VITE_HCS_TOPIC_ID here.`
                    })}
                  >
                    {gateway.hedera.status === 'ready' ? 'Create topic' : 'Fund the gateway wallet first'}
                  </Button>
                )
              }
            />
            {topic && !gateway.topic && (
              <p className="mt-3 text-[12.5px] text-warn">Set HCS_TOPIC_ID={topic} on the gateway and the runner, then restart them.</p>
            )}
          </Card>
        )}
      </div>
    </>
  )
}

function gasLabel(balance?: bigint): string {
  return balance === undefined ? 'gas' : `${Number(formatEther(balance)).toFixed(4)} ETH gas`
}

function AddressLink({ address }: { address: string }) {
  return (
    <a href={etherscanUrl('address', address)} target="_blank" rel="noreferrer" className="font-mono text-[12.5px] text-ink-dim underline-offset-4 hover:text-ink hover:underline focus-visible:outline-2 focus-visible:outline-authority/60">
      {shortHash(address, 8, 6)}
    </a>
  )
}

function Row({
  title,
  what,
  address,
  checks,
  actions,
}: {
  title: string
  what: string
  address: string
  checks: Array<{ label: string; ok?: boolean }>
  actions?: ReactNode
}) {
  return (
    <div className="flex flex-col gap-2 py-3 md:flex-row md:items-center md:justify-between">
      <div className="min-w-0">
        <div className="flex items-center gap-2 text-[13px] font-medium text-ink">
          {title} <AddressLink address={address} />
        </div>
        <p className="mt-0.5 text-[12px] text-muted">{what}</p>
        <div className="mt-1.5 flex flex-wrap gap-1.5">
          {checks.map((c) => (
            <Pill key={c.label} tone={c.ok === undefined ? 'neutral' : c.ok ? 'authority' : 'warn'}>
              {c.ok === undefined ? '…' : c.ok ? '✓' : '✗'} {c.label}
            </Pill>
          ))}
        </div>
      </div>
      {actions && <div className="shrink-0">{actions}</div>}
    </div>
  )
}

function HederaRow({ title, what, wallet }: { title: string; what: string; wallet: HederaWallet }) {
  const tone = wallet.status === 'ready' ? 'authority' : wallet.status === 'activating' ? 'delegated' : 'warn'
  const text = wallet.status === 'ready' ? 'ready' : wallet.status === 'activating' ? 'activating' : 'send HBAR to activate'
  return (
    <div className="flex flex-col gap-2 py-3 md:flex-row md:items-center md:justify-between">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-ink">
          {title}
          {wallet.account_id ? (
            <a href={hashscanUrl('account', wallet.account_id)} target="_blank" rel="noreferrer" className="font-mono text-[12.5px] text-ink-dim underline-offset-4 hover:text-ink hover:underline">
              {wallet.account_id}
            </a>
          ) : null}
          <Pill tone={tone}>{text}</Pill>
        </div>
        <p className="mt-0.5 text-[12px] text-muted">{what}</p>
        <p className="mt-1 font-mono text-[12px] text-ink-dim">
          Send to {wallet.evm_address}
          <button
            type="button"
            className="press ml-2 px-1 text-muted hover:text-ink focus-visible:outline-2 focus-visible:outline-authority/60 active:opacity-70"
            onClick={() => void navigator.clipboard?.writeText(wallet.evm_address)}
          >
            copy
          </button>
        </p>
        {wallet.error && <p className="mt-1 text-[12px] text-blocked">{wallet.error}</p>}
      </div>
    </div>
  )
}
