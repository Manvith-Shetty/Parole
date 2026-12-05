import { useCallback, useEffect, useRef, useState } from 'react'
import { config } from '../config'
import { getManifest, getReceipts, getRefusals, getSpent } from '../gateway/api'
import type { Receipt, Refusal, ServiceManifest, SpentReport } from '../gateway/types'
import type { LiveSnapshot, SourceKey } from './adapter'
import { loadTree } from './ens'
import { readAccount, readTopic } from './hedera'
import { getProviders, getRunner, type ProviderEntry, type RunnerInfo } from './runner'

function message(error: unknown): string {
  if (error instanceof Error) return (error as Error & { shortMessage?: string }).shortMessage ?? error.message
  return String(error)
}

const BACKOFF_CAP_MS = 5 * 60_000

interface GatewayRound {
  manifest: ServiceManifest
  receipts?: Receipt[]
  refusals?: Refusal[]
  spent?: SpentReport
}

async function readGateway(): Promise<GatewayRound> {
  const manifest = await getManifest()
  const [receipts, refusals, spent] = await Promise.allSettled([getReceipts(), getRefusals(), getSpent()])
  return {
    manifest,
    receipts: receipts.status === 'fulfilled' ? receipts.value : undefined,
    refusals: refusals.status === 'fulfilled' ? refusals.value : undefined,
    spent: spent.status === 'fulfilled' ? spent.value : undefined,
  }
}

interface RunnerRound {
  providers: ProviderEntry[]
  info?: RunnerInfo
}

async function readRunner(): Promise<RunnerRound> {
  const [providers, info] = await Promise.all([getProviders(), getRunner().catch(() => undefined)])
  return { providers, info }
}

export interface RefreshOptions {
  force?: boolean
  throughBlock?: bigint
}

export function useLiveData(enabled: boolean) {
  const [snapshot, setSnapshot] = useState<LiveSnapshot | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const inFlight = useRef<Promise<void> | null>(null)
  const last = useRef<LiveSnapshot | null>(null)
  const gateway = useRef({ failures: 0, retryAt: 0, error: undefined as string | undefined })
  const runner = useRef({ failures: 0, retryAt: 0 })

  const load = useCallback(async ({ force = false, throughBlock }: RefreshOptions) => {
    setRefreshing(true)
    const prev = last.current
    const errors: Partial<Record<SourceKey, string>> = {}

    const g = gateway.current
    const askGateway = config.gatewayEnabled && (force || Date.now() >= g.retryAt)

    const r = runner.current
    const askRunner = config.runnerEnabled && (force || Date.now() >= r.retryAt)

    const [ens, gw, listed] = await Promise.allSettled([
      loadTree({ fresh: force, throughBlock }),
      askGateway ? readGateway() : Promise.resolve(null),
      askRunner ? readRunner() : Promise.resolve(null),
    ])
    let providers: ProviderEntry[] | undefined = prev?.providers
    let runnerInfo: RunnerInfo | undefined = prev?.runner
    if (listed.status === 'fulfilled' && listed.value) {
      providers = listed.value.providers
      runnerInfo = listed.value.info ?? runnerInfo
      r.failures = 0
      r.retryAt = 0
    } else if (listed.status === 'rejected') {
      r.failures += 1
      r.retryAt = Date.now() + Math.min(config.pollMs * 2 ** r.failures, BACKOFF_CAP_MS)
      providers = undefined
    }
    if (ens.status === 'rejected') errors.ens = message(ens.reason)

    let round: GatewayRound | null = null
    if (gw.status === 'fulfilled' && gw.value) {
      round = gw.value
      g.failures = 0
      g.retryAt = 0
      g.error = undefined
    } else if (gw.status === 'rejected') {
      g.failures += 1
      const wait = Math.min(config.pollMs * 2 ** g.failures, BACKOFF_CAP_MS)
      g.retryAt = Date.now() + wait
      g.error = `${message(gw.reason)}. Retrying in ${Math.round(wait / 1000)}s`
    }
    if (config.gatewayEnabled && g.error) errors.gateway = g.error

    const manifestValue = round?.manifest ?? prev?.manifest
    const topicId = config.hcsTopicId || manifestValue?.receipts_topic || runnerInfo?.topic || undefined
    const payerAccount = config.payerAccount || runnerInfo?.payer || undefined

    const [topic, payer] = await Promise.allSettled([
      topicId ? readTopic(topicId) : Promise.resolve([]),
      payerAccount ? readAccount(payerAccount) : Promise.reject(new Error('No payer account configured')),
    ])
    if (topic.status === 'rejected') errors.hcs = message(topic.reason)
    if (payer.status === 'rejected') errors.payer = message(payer.reason)

    const next: LiveSnapshot = {
      ens: ens.status === 'fulfilled' ? ens.value : prev?.ens,
      scanErrors: ens.status === 'fulfilled' ? ens.value.scanErrors : [],
      manifest: manifestValue,
      gatewayReceipts: round?.receipts ?? prev?.gatewayReceipts ?? [],
      gatewayRefusals: round?.refusals ?? prev?.gatewayRefusals ?? [],
      spent: round ? round.spent : prev?.spent,
      topic: topic.status === 'fulfilled' ? topic.value : (prev?.topic ?? []),
      topicId,
      payer: payer.status === 'fulfilled' ? payer.value : prev?.payer,
      providers,
      runner: runnerInfo,
      errors,
      fetchedAt: Date.now(),
    }
    last.current = next
    setSnapshot(next)
    setRefreshing(false)
  }, [])

  const refresh = useCallback(
    async (options: RefreshOptions = {}) => {
      if (inFlight.current) {
        if (!options.force) return inFlight.current
        await inFlight.current.catch(() => undefined)
      }
      const run = load(options)
      inFlight.current = run
      try {
        await run
      } finally {
        if (inFlight.current === run) inFlight.current = null
      }
    },
    [load],
  )

  useEffect(() => {
    if (!enabled) return
    void refresh()
    const timer = setInterval(() => {
      if (!document.hidden) void refresh()
    }, config.pollMs)
    const onVisible = () => {
      if (!document.hidden) void refresh()
    }
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', onVisible)
    }
  }, [enabled, refresh])

  return { snapshot, refreshing, refresh }
}
