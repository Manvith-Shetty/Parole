import { useState } from 'react'
import { useParole } from '../../lib/store'
import type { PaymentDecision } from '../../lib/types'
import { cx, money } from '../../lib/utils'
import { Button } from '../common/Button'
import { Select } from '../common/Field'
import { useToast } from '../../app/toast'
import { PaymentResult } from './PaymentResult'

export function DemoControls({
  onRequestCreate,
  onRequestRevoke,
}: {
  onRequestCreate: (parentId: string) => void
  onRequestRevoke: (agentId: string) => void
}) {
  const { agents, index, demoMode, requestPayment } = useParole()
  const { push } = useToast()
  const [open, setOpen] = useState(false)
  const [agentId, setAgentId] = useState('gpu')
  const [decision, setDecision] = useState<PaymentDecision | null>(null)

  if (!demoMode) return null

  const agent = index[agentId] ?? agents[0]
  const firstAllowed = agent?.permissions.find((p) => p.allowed)?.resource
  const service =
    firstAllowed === 'compute' ? 'AWS Compute' : firstAllowed === 'inference' ? 'OpenAI API' : 'Storage'

  function pay(amount: number) {
    const result = requestPayment({ agentId: agent.id, amount, service })
    setDecision(result)
    push(
      result.approved
        ? {
            tone: 'success',
            title: 'Payment authorized',
            body: `${money(amount)} authorized for ${agent.name}.`,
          }
        : {
            tone: 'blocked',
            title: 'Payment blocked',
            body: "Transaction exceeded the agent's authority.",
          },
    )
  }

  const live = agents.filter((a) => a.status !== 'revoked')

  return (
    <>
      <div className={cx('fixed left-[288px] hidden w-[262px] lg:block', open ? 'bottom-11 z-40' : 'bottom-[5px] z-[47]')}>
        {open ? (
          <div className="animate-enter overflow-hidden bg-surface p-[3px] shadow-[var(--shadow-floating)]">
            <header className="titlebar flex min-h-[26px] items-center justify-between py-0.5 pr-[3px] pl-2">
              <span className="text-[12px] font-bold text-white">Demo controls</span>
              <button
                type="button"
                onClick={() => setOpen(false)}
                aria-label="Hide demo controls"
                className="bevel-btn flex h-[18px] w-[20px] items-center justify-center text-ink"
              >
                <svg viewBox="0 0 8 8" className="h-2 w-2" aria-hidden>
                  <path d="M1 1l6 6M7 1L1 7" fill="none" stroke="currentColor" strokeWidth="1.6" />
                </svg>
              </button>
            </header>

            <div className="space-y-3 p-3.5">
              <div>
                <label className="mb-1.5 block text-[12px] text-muted" htmlFor="demo-agent">
                  Acting agent
                </label>
                <Select
                  id="demo-agent"
                  value={agent?.id}
                  onChange={(e) => setAgentId(e.target.value)}
                >
                  {live.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name}
                    </option>
                  ))}
                </Select>

              </div>

              <div className="space-y-1.5">
                <DemoButton onClick={() => pay(42.8)}>Simulate Payment</DemoButton>
                <DemoButton onClick={() => pay(750)} tone="blocked">
                  Simulate Blocked Payment
                </DemoButton>
                <DemoButton onClick={() => onRequestCreate(agent.id)}>Create Child Agent</DemoButton>
                <DemoButton onClick={() => onRequestRevoke(agent.id)} tone="blocked">
                  Revoke Agent
                </DemoButton>
              </div>
            </div>
          </div>
        ) : (
          <Button variant="secondary" size="sm" onClick={() => setOpen(true)}>
            <span className="h-1.5 w-1.5 rounded-full bg-delegated" />
            Demo controls
          </Button>
        )}
      </div>

      <PaymentResult decision={decision} onClose={() => setDecision(null)} />
    </>
  )
}

function DemoButton({
  children,
  onClick,
  tone = 'neutral',
}: {
  children: React.ReactNode
  onClick: () => void
  tone?: 'neutral' | 'blocked'
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cx(
        'bevel-btn min-h-[28px] w-full px-3 text-left text-[12.5px]',
        tone === 'blocked' ? 'text-blocked!' : '',
      )}
    >
      {children}
    </button>
  )
}
