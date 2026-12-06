import type { ReactNode } from 'react'
import type { Agent, AgentStatus } from '../../lib/types'
import { cx, STATUS_LABEL, STATUS_TONE } from '../../lib/utils'

export function StatusBadge({
  status,
  size = 'md',
}: {
  status: AgentStatus
  size?: 'sm' | 'md'
}) {
  const tone = STATUS_TONE[status]
  return (
    <span
      className={cx(
        'inline-flex items-center gap-1.5 border border-current/40 bg-sunken font-bold',
        tone.text,
        size === 'sm' ? 'h-5 px-1.5 text-[11px]' : 'h-[22px] px-2 text-[11.5px]',
      )}
    >
      <StatusDot status={status} />
      {STATUS_LABEL[status]}
    </span>
  )
}

function StatusDot({ status, live = false }: { status: AgentStatus; live?: boolean }) {
  const tone = STATUS_TONE[status]
  return (
    <span className="relative inline-flex h-1.5 w-1.5 shrink-0">
      <span className={cx('h-1.5 w-1.5 rounded-full', tone.dot)} />
      {live && (
        <span className={cx('animate-ring absolute inset-0 rounded-full', tone.dot)} />
      )}
    </span>
  )
}

export function Pill({
  children,
  tone = 'neutral',
  className,
}: {
  children: ReactNode
  tone?: 'neutral' | 'authority' | 'delegated' | 'warn' | 'blocked'
  className?: string
}) {
  const tones = {
    neutral: 'border-line bg-sunken text-ink-dim',
    authority: 'border-authority/45 bg-authority-dim text-authority',
    delegated: 'border-delegated/45 bg-delegated-dim text-delegated',
    warn: 'border-warn/45 bg-warn-dim text-warn',
    blocked: 'border-blocked/45 bg-blocked-dim text-blocked',
  }
  return (
    <span
      className={cx(
        'inline-flex h-5 items-center border px-1.5 text-[11px] font-bold',
        tones[tone],
        className,
      )}
    >
      {children}
    </span>
  )
}

export function QuarantineBadge({ agent, size = 'md' }: { agent: Agent; size?: 'sm' | 'md' }) {
  const mandate = agent.mandate
  const reason = mandate ? mandate.quarantined : agent.parole?.reason
  if (!reason) return null
  const by = mandate ? mandate.quarantinedBy : agent.parole?.by
  const inherited = by && by !== agent.id
  return (
    <span
      title={`${inherited ? `${by} is quarantined` : 'Quarantined'}: ${reason}`}
      className={cx(
        'inline-flex items-center gap-1.5 border border-warn/45 bg-warn-dim font-bold text-warn',
        size === 'sm' ? 'h-5 px-2 text-[11.5px]' : 'h-6 px-2.5 text-[12px]',
      )}
    >
      <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-warn" />
      {inherited ? 'Quarantined via parent' : 'Quarantined'}
    </span>
  )
}

export function TraitPills({ agent, className }: { agent: Agent; className?: string }) {
  const mandate = agent.mandate
  if (!mandate) return null
  const traits: Array<{ label: string; tone: 'delegated' | 'warn' | 'authority' }> = []
  if (mandate.locked) traits.push({ label: 'Records locked', tone: 'warn' })
  if (mandate.transferable) traits.push({ label: 'Transferable', tone: 'authority' })
  if (traits.length === 0) return null
  return (
    <span className={cx('flex flex-wrap gap-1', className)}>
      {traits.map((t) => (
        <Pill key={t.label} tone={t.tone}>
          {t.label}
        </Pill>
      ))}
    </span>
  )
}
