import { useCallback, useEffect, useMemo, useState } from 'react'
import { Card, CardHead } from '../common/Card'
import { Button } from '../common/Button'
import { Checkbox, Label, TextInput } from '../common/Field'
import { useToast } from '../../app/toast'
import type { TokenKind } from '../../lib/auth/adminToken'
import { cx } from '../../lib/utils'
import {
  AI_TARGETS,
  forgetAiProvider,
  getAiSettings,
  LockedError,
  saveAiProvider,
  type AiSettings,
  type ProviderId,
  type ProviderInfo,
} from '../../lib/live/aiProviders'

const ORDER: { id: ProviderId; short: string; keyHint: string; keyUrl?: string; model: string; models: string[] }[] = [
  {
    id: 'anthropic',
    short: 'Claude',
    keyHint: 'Starts with sk-ant-',
    keyUrl: 'https://console.anthropic.com/settings/keys',
    model: 'claude-opus-5-5',
    models: ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5'],
  },
  { id: 'openai', short: 'OpenAI', keyHint: 'Starts with sk-', keyUrl: 'https://platform.openai.com/api-keys', model: 'gpt-4.1-mini', models: ['gpt-4.1-mini', 'gpt-4.1'] },
  {
    id: 'huggingface',
    short: 'Hugging Face',
    keyHint: 'Access token, starts with hf_',
    keyUrl: 'https://huggingface.co/settings/tokens',
    model: 'meta-llama/Llama-3.1-8B-Instruct,auto',
    models: ['meta-llama/Llama-3.1-8B-Instruct,auto', 'google/gemma-3-27b-it,auto', 'auto'],
  },
  { id: 'custom', short: 'Custom', keyHint: 'Optional, sent as a bearer token', model: 'auto', models: ['auto'] },
]

type Loaded = { settings?: AiSettings; error?: string; locked?: boolean }

function describeTarget(loaded: Loaded | undefined): { text: string; tone: 'ok' | 'warn' | 'muted' } {
  if (!loaded) return { text: 'Loading…', tone: 'muted' }
  if (loaded.locked) return { text: 'Locked. Needs its admin token to see or change it', tone: 'muted' }
  if (loaded.error) return { text: loaded.error, tone: 'warn' }
  const s = loaded.settings
  if (!s?.active) return { text: s?.error ?? 'No provider connected, so it falls back to rules or the stub', tone: 'warn' }
  const provider = s.providers.find((p) => p.id === s.active)
  const where = s.source === 'environment' ? 'from env' : 'from this dashboard'
  if (s.error) return { text: `${provider?.label ?? s.active}: ${s.error}`, tone: 'warn' }
  return { text: `${provider?.label ?? s.active} · ${s.model ?? 'picking a model'} · ${where}`, tone: 'ok' }
}

export function AiProviders() {
  const { push } = useToast()
  const [loaded, setLoaded] = useState<Partial<Record<TokenKind, Loaded>>>({})
  const [provider, setProvider] = useState<ProviderId>('anthropic')
  const [apiKey, setApiKey] = useState('')
  const [model, setModel] = useState('')
  const [baseUrl, setBaseUrl] = useState('')
  const [targets, setTargets] = useState<Record<TokenKind, boolean>>({ runner: true, gateway: true })
  const [busy, setBusy] = useState(false)

  const fetchOne = useCallback(async (kind: TokenKind, ask: boolean): Promise<Loaded> => {
    try {
      return { settings: await getAiSettings(kind, ask) }
    } catch (e) {
      if (e instanceof LockedError) return { locked: true }
      return { error: e instanceof Error ? e.message : String(e) }
    }
  }, [])

  const load = useCallback(async () => {
    const entries = await Promise.all(AI_TARGETS.map(async ({ kind }) => [kind, await fetchOne(kind, false)] as const))
    setLoaded(Object.fromEntries(entries))
    const active = entries.map(([, l]) => l.settings?.active).find(Boolean)
    if (active) setProvider(active)
  }, [fetchOne])

  async function unlock(kind: TokenKind) {
    const one = await fetchOne(kind, true)
    setLoaded((prev) => ({ ...prev, [kind]: one }))
    if (one.settings?.active) setProvider(one.settings.active)
  }

  useEffect(() => {
    void load()
  }, [load])

  const saved: ProviderInfo | undefined = useMemo(() => {
    for (const { kind } of AI_TARGETS) {
      const found = loaded[kind]?.settings?.providers.find((p) => p.id === provider && p.configured)
      if (found) return found
    }
    return loaded.runner?.settings?.providers.find((p) => p.id === provider) ?? loaded.gateway?.settings?.providers.find((p) => p.id === provider)
  }, [loaded, provider])

  useEffect(() => {
    setApiKey('')
    setModel(saved?.model ?? '')
    setBaseUrl(saved?.base_url ?? '')
  }, [provider, saved?.model, saved?.base_url])

  const meta = ORDER.find((o) => o.id === provider) ?? ORDER[0]
  const defaultModel = saved?.default_model ?? meta.model
  const suggestions = saved?.suggested_models ?? meta.models
  const chosen = AI_TARGETS.filter((t) => targets[t.kind])
  const configuredSomewhere = AI_TARGETS.some(({ kind }) => loaded[kind]?.settings?.providers.some((p) => p.id === provider && p.configured))
  const needsKey = (saved?.needs_key ?? provider !== 'custom') && !saved?.configured
  const canSave = chosen.length > 0 && !busy && (!needsKey || apiKey.trim() !== '') && (provider !== 'custom' || baseUrl.trim() !== '')

  async function connect() {
    setBusy(true)
    const failures: string[] = []
    for (const { kind, label } of chosen) {
      try {
        const settings = await saveAiProvider(kind, {
          provider,
          api_key: apiKey.trim() || undefined,
          model: model.trim() || undefined,
          base_url: provider === 'custom' ? baseUrl.trim() : undefined,
        })
        setLoaded((prev) => ({ ...prev, [kind]: { settings } }))
      } catch (e) {
        failures.push(`${label}: ${e instanceof Error ? e.message : String(e)}`)
      }
    }
    setBusy(false)
    setApiKey('')
    if (failures.length === 0) push({ tone: 'success', title: `${meta.short} connected`, body: `Checked the key and model, then saved on ${chosen.map((c) => c.label.toLowerCase()).join(' and ')}.` })
    else push({ tone: 'blocked', title: `${meta.short} not connected everywhere`, body: failures.join(' · ') })
  }

  async function disconnect() {
    setBusy(true)
    const failures: string[] = []
    for (const { kind, label } of AI_TARGETS) {
      if (!loaded[kind]?.settings?.providers.some((p) => p.id === provider && p.configured)) continue
      try {
        const settings = await forgetAiProvider(kind, provider)
        setLoaded((prev) => ({ ...prev, [kind]: { settings } }))
      } catch (e) {
        failures.push(`${label}: ${e instanceof Error ? e.message : String(e)}`)
      }
    }
    setBusy(false)
    if (failures.length === 0) push({ tone: 'info', title: `${meta.short} removed`, body: 'The saved key was deleted from the servers.' })
    else push({ tone: 'blocked', title: 'Not removed everywhere', body: failures.join(' · ') })
  }

  return (
    <Card>
      <CardHead
        title="AI provider"
        hint="The model your agents and your gateway use. Keys are checked, then kept on your own servers next to the wallet key file. They never stay in this page and never go in env."
        action={
          <Button size="sm" disabled={busy} onClick={() => void load()}>
            Refresh
          </Button>
        }
      />

      <ul className="mt-3 divide-y divide-hairline">
        {AI_TARGETS.map(({ kind, label, use }) => {
          const status = describeTarget(loaded[kind])
          return (
            <li key={kind} className="flex items-start justify-between gap-4 py-2.5">
              <span className="min-w-0">
                <span className="block text-[13px] text-ink">{label}</span>
                <span className="block text-[12px] text-faint">{use}</span>
              </span>
              <span className="flex max-w-[60%] items-center gap-3">
                <span className={cx('text-right text-[12.5px]', status.tone === 'ok' ? 'text-authority' : status.tone === 'warn' ? 'text-warn' : 'text-muted')}>
                  {status.text}
                </span>
                {loaded[kind]?.locked && (
                  <Button size="sm" onClick={() => void unlock(kind)}>
                    Unlock
                  </Button>
                )}
              </span>
            </li>
          )
        })}
      </ul>

      <div role="tablist" aria-label="AI provider" className="mt-4 grid grid-cols-2 gap-1 rounded-lg border border-line bg-sunken p-1 sm:grid-cols-4">
        {ORDER.map((o) => {
          const active = AI_TARGETS.some(({ kind }) => loaded[kind]?.settings?.active === o.id)
          return (
            <button
              key={o.id}
              role="tab"
              aria-selected={provider === o.id}
              onClick={() => setProvider(o.id)}
              className={cx(
                'press relative rounded-md px-3 py-1.5 text-[12.5px] focus-visible:outline-2 focus-visible:outline-authority/60',
                provider === o.id ? 'bg-raised text-ink shadow-[var(--shadow-raised)]' : 'text-muted hover:text-ink',
              )}
            >
              {o.short}
              {active && <span className="absolute top-1.5 right-1.5 h-1.5 w-1.5 rounded-full bg-authority" aria-label="in use" />}
            </button>
          )
        })}
      </div>

      <div className="mt-4 grid gap-4">
        <div>
          <Label htmlFor="ai-key" hint={meta.keyUrl ? <a href={meta.keyUrl} target="_blank" rel="noreferrer" className="rounded-sm hover:text-authority focus-visible:outline-2 focus-visible:outline-authority/60 active:opacity-70">Get a key</a> : undefined}>
            {provider === 'huggingface' ? 'Access token' : 'API key'}
          </Label>
          <TextInput
            id="ai-key"
            type="password"
            autoComplete="off"
            spellCheck={false}
            value={apiKey}
            onChange={(e) => setApiKey(e.target.value)}
            placeholder={saved?.key ? `Saved ${saved.key}. Leave empty to keep it` : meta.keyHint}
          />
        </div>

        {provider === 'custom' && (
          <div>
            <Label htmlFor="ai-base" hint="Any OpenAI-compatible server: Ollama, vLLM, LM Studio, OpenRouter">
              Base URL
            </Label>
            <TextInput id="ai-base" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="http://localhost:11434/v1" spellCheck={false} />
          </div>
        )}

        <div>
          <Label htmlFor="ai-model" hint={defaultModel ? `Default: ${defaultModel}` : undefined}>
            Model
          </Label>
          <TextInput id="ai-model" list="ai-models" value={model} onChange={(e) => setModel(e.target.value)} placeholder={defaultModel} spellCheck={false} />
          <datalist id="ai-models">
            {suggestions.map((s) => (
              <option key={s} value={s} />
            ))}
          </datalist>
          {provider === 'anthropic' && (
            <p className="mt-1.5 text-[12px] text-faint">Opus is the most capable. Sonnet and Haiku cost less per token. Short answers run with low effort.</p>
          )}
          {provider === 'huggingface' && (
            <p className="mt-1.5 text-[12px] text-faint">A comma list is tried in order. Add auto to fall back to the cheapest live model.</p>
          )}
        </div>

        <div className="grid gap-2 sm:grid-cols-2">
          {AI_TARGETS.map(({ kind, label }) => (
            <Checkbox key={kind} checked={targets[kind]} onChange={(value) => setTargets((t) => ({ ...t, [kind]: value }))} label={`Use on the ${label.toLowerCase()}`} />
          ))}
        </div>

        <div className="flex flex-wrap items-center justify-end gap-2">
          {configuredSomewhere && (
            <Button variant="danger" size="sm" disabled={busy} onClick={() => void disconnect()}>
              Remove {meta.short}
            </Button>
          )}
          <Button variant="primary" size="sm" disabled={!canSave} onClick={() => void connect()}>
            {busy ? 'Checking…' : configuredSomewhere ? `Update ${meta.short}` : `Connect ${meta.short}`}
          </Button>
        </div>
      </div>
    </Card>
  )
}
