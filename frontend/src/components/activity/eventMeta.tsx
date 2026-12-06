import type { ActivityEvent, ActivityKind } from '../../lib/types'
import type { AgentIndex } from '../../lib/selectors'
import { amountIn } from '../../lib/utils'
import { usdc } from '../../lib/live/agentAccounts'

export const KIND_LABEL: Record<ActivityKind, string> = {
  'payment.approved': 'Payment settled',
  'payment.blocked': 'Payment denied',
  'agent.created': 'Child agent created',
  'authority.delegated': 'Authority delegated',
  'agent.revoked': 'Agent revoked',
  'agent.renewed': 'Authority renewed',
  'policy.changed': 'Policy changed',
  'compute.stopped': 'Container removed',
  'agent.quarantined': 'Agent quarantined',
  'agent.cleared': 'Quarantine cleared',
  'agent.released': 'Release fired on Hedera',
  'allowance.set': 'Hedera allowance',
}

export const KIND_TONE: Record<ActivityKind, { dot: string; text: string }> = {
  'payment.approved': { dot: 'bg-authority', text: 'text-authority' },
  'payment.blocked': { dot: 'bg-blocked', text: 'text-blocked' },
  'agent.created': { dot: 'bg-delegated', text: 'text-delegated' },
  'authority.delegated': { dot: 'bg-delegated', text: 'text-delegated' },
  'agent.revoked': { dot: 'bg-blocked', text: 'text-blocked' },
  'agent.renewed': { dot: 'bg-authority', text: 'text-authority' },
  'policy.changed': { dot: 'bg-warn', text: 'text-warn' },
  'compute.stopped': { dot: 'bg-idle', text: 'text-muted' },
  'agent.quarantined': { dot: 'bg-warn', text: 'text-warn' },
  'agent.cleared': { dot: 'bg-authority', text: 'text-authority' },
  'agent.released': { dot: 'bg-delegated', text: 'text-delegated' },
  'allowance.set': { dot: 'bg-delegated', text: 'text-delegated' },
}

const BECAUSE: Record<string, string> = {
  opened: 'account opened',
  quarantined: 'quarantined',
  cleared: 'quarantine cleared',
  'budget changed': 'budget changed',
}

export function allowanceBecause(because?: string): string | undefined {
  return because ? (BECAUSE[because] ?? because) : undefined
}

export function eventAmount(event: ActivityEvent): string {
  if (event.kind === 'allowance.set' && !event.assetSymbol) return usdc(event.amount ?? 0)
  return amountIn(event.amount ?? 0, event.assetSymbol)
}

export function describe(event: ActivityEvent, index: AgentIndex): string {
  const agent = index[event.agentId]?.name ?? event.agentId
  const target = event.targetAgentId ? (index[event.targetAgentId]?.name ?? event.targetAgentId) : undefined
  const amount = eventAmount(event)

  switch (event.kind) {
    case 'payment.approved':
      return `${agent} paid ${amount} to ${event.service}`
    case 'payment.blocked':
      return event.blockedBy && event.blockedBy !== event.agentId
        ? `${agent} was refused ${amount} — blocked by ${event.blockedBy}`
        : `${agent} was refused ${amount} for ${event.service}`
    case 'agent.created':
      return `${agent} created ${target ?? 'a child agent'}`
    case 'authority.delegated':
      return `${agent} delegated ${amount} to ${target ?? 'a child agent'}`
    case 'agent.revoked':
      return `${agent} lost its spending authority`
    case 'agent.renewed':
      return event.reason ?? `${agent}'s authority was renewed`
    case 'policy.changed':
      return event.reason ?? `${agent} changed a policy`
    case 'compute.stopped':
      return `${agent}'s container ${event.resource ?? ''} was removed: ${event.reason ?? 'stopped'}`
    case 'agent.quarantined':
      return `${agent} was quarantined${event.reason ? `: ${event.reason}` : ''}`
    case 'agent.cleared':
      return `${agent}'s quarantine was cleared${event.reason ? `: ${event.reason}` : ''}`
    case 'agent.released':
      return `${agent} reached its parole date${event.reason ? `, quarantined for ${event.reason}` : ''}`
    case 'allowance.set': {
      const because = allowanceBecause(event.reason)
      const head = event.amount != null ? `Allowance set to ${amount} for ${agent}` : `Allowance changed for ${agent}`
      return because ? `${head}: ${because}` : head
    }
  }
}

export function describeShort(event: ActivityEvent, index: AgentIndex): string {
  const agent = index[event.agentId]?.name ?? event.agentId
  switch (event.kind) {
    case 'payment.approved':
      return `${agent} paid ${eventAmount(event)}`
    case 'payment.blocked':
      return `${agent} payment denied`
    case 'agent.created':
      return `${agent} created child`
    case 'authority.delegated':
      return `${agent} delegated ${eventAmount(event)}`
    case 'agent.revoked':
      return `${agent} revoked`
    case 'agent.renewed':
      return `${agent} renewed`
    case 'policy.changed':
      return 'Policy changed'
    case 'compute.stopped':
      return `${agent} container removed`
    case 'agent.quarantined':
      return `${agent} quarantined`
    case 'agent.cleared':
      return `${agent} cleared`
    case 'agent.released':
      return `${agent} release fired`
    case 'allowance.set':
      return event.amount != null ? `${agent} allowance ${eventAmount(event)}` : `${agent} allowance changed`
  }
}
