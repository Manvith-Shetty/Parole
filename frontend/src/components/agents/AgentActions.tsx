import { useState } from 'react'
import { useToast } from '../../app/toast'
import { useRestore } from '../../hooks/useRestore'
import { config } from '../../lib/config'
import { explain } from '../../lib/live/wallet'
import { useParole } from '../../lib/store'
import type { Agent, AgentStatus } from '../../lib/types'
import { Button } from '../common/Button'

export function RevokeOrRestore({
  agent,
  status,
  onRevoke,
  className,
}: {
  agent: Agent
  status: AgentStatus
  onRevoke: (agent: Agent) => void
  className?: string
}) {
  const { live } = useParole()
  const { restore, pending } = useRestore()

  if (live.active && (status === 'revoked' || status === 'expired')) {
    return (
      <Button
        variant="primary"
        className={className}
        disabled={pending === agent.id}
        onClick={() => restore(agent)}
      >
        {pending === agent.id ? 'Confirm in your wallet…' : 'Restore authority'}
      </Button>
    )
  }

  return (
    <Button
      variant="danger"
      className={className}
      disabled={status === 'revoked'}
      onClick={() => onRevoke(agent)}
    >
      Revoke agent
    </Button>
  )
}

export function QuarantineToggle({ agent, status }: { agent: Agent; status: AgentStatus }) {
  const { live } = useParole()
  const { push } = useToast()
  const [busy, setBusy] = useState(false)
  const mandate = agent.mandate
  if (!live.active || !mandate || !mandate.resolver || status === 'revoked' || status === 'expired') return null
  const inherited = Boolean(mandate.quarantinedBy && mandate.quarantinedBy !== agent.id)
  if (inherited) return null
  const quarantined = Boolean(mandate.quarantined)

  async function toggle() {
    setBusy(true)
    try {
      if (!live.account) await live.connect()
      await live.quarantine(agent.id, quarantined ? null : 'manual:owner')
      push({
        tone: quarantined ? 'success' : 'info',
        title: quarantined ? 'Quarantine cleared' : 'Agent quarantined',
        body: quarantined
          ? `${agent.name} is back to its full mandate.`
          : `${agent.name} can now only use ${mandate!.quarantineAllows.join(', ') || 'nothing'} until it is cleared. Written on ${config.ensNetworkLabel}.`,
      })
    } catch (error) {
      push({ tone: 'blocked', title: 'Quarantine not changed', body: explain(error, agent.account) })
    } finally {
      setBusy(false)
    }
  }

  return (
    <Button variant="secondary" disabled={busy} onClick={toggle}>
      {busy ? 'Confirm in your wallet…' : quarantined ? 'Clear quarantine' : 'Quarantine'}
    </Button>
  )
}
