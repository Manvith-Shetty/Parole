import { Link } from 'react-router-dom'
import { useParole } from '../lib/store'
import type { Policy } from '../lib/types'
import { money, resourceLabel } from '../lib/utils'
import { PageHeader } from '../components/layout/PageHeader'
import { Button } from '../components/common/Button'
import { Card, TitleBar } from '../components/common/Card'
import { Pill, QuarantineBadge } from '../components/common/Badge'
import { IconPlus } from '../components/layout/icons'
import { useToast } from '../app/toast'
import { config, etherscanUrl } from '../lib/config'
import { PolicySimulator } from '../components/policy/PolicySimulator'

export function Policies() {
  const { policies, agents, live } = useParole()
  const { push } = useToast()

  if (live.active) {
    return (
      <>
        <PageHeader
          title="Policies"
          subtitle={`Each agent's rules live in its ENS text records, read live from ${config.ensNetworkLabel}. Parole's policy engine checks every one, up the whole chain, before any payment.`}
        />
        {config.gatewayEnabled && <PolicySimulator />}
        <h2 className={`${config.gatewayEnabled ? 'mt-8' : ''} mb-3 text-[15px] font-semibold text-ink`}>Agent policies</h2>
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {policies.map((policy) => (
            <LivePolicyCard key={policy.id} policy={policy} />
          ))}
        </div>
        <p className="copy mt-4 max-w-[72ch] text-[12.5px] text-faint">
          Enforced on every payment, at every node up the chain: the name is active and not quarantined (a quarantined
          parent blocks everything under it, except the services in <span className="font-mono">quarantineAllows</span>{' '}
          up to <span className="font-mono">quarantineMaxPerCall</span>), remaining authority (the node's{' '}
          <span className="font-mono">budget</span> minus everything its subtree has spent), the per-request limit (
          <span className="font-mono">maxPerCall</span>), the spend rate (<span className="font-mono">ratePerMinute</span>
          ), the service category (<span className="font-mono">allowedServices</span>), the payment asset (
          <span className="font-mono">allowedAssets</span>), and expiry or revocation. Swaps are capped on-chain by{' '}
          <span className="font-mono">swapBudget</span> and <span className="font-mono">swapMaxPerCall</span>.
        </p>
      </>
    )
  }

  return (
    <>
      <PageHeader
        title="Policies"
        subtitle="Define what agents can and cannot spend on."
        action={
          <Button
            variant="primary"
            onClick={() =>
              push({
                tone: 'info',
                title: 'Policy editor is next',
                body: 'Policies are read-only in this build. Limits can still be tightened per agent when you create one.',
              })
            }
          >
            <IconPlus className="h-3.5 w-3.5" />
            Create Policy
          </Button>
        }
      />

      <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
        {policies.map((policy) => {
          const users = agents.filter((a) => a.policyId === policy.id)
          return (
            <Card key={policy.id} className="flex flex-col">
              <div className="-mx-[13px] -mt-[13px]">
                <TitleBar
                  title={policy.name}
                  action={
                    <Pill tone={policy.active ? 'authority' : 'neutral'}>
                      {policy.active ? 'Active' : 'Inactive'}
                    </Pill>
                  }
                />
              </div>

              <dl className="mt-4 space-y-2">
                <Line label="Max transaction" value={money(policy.maxTransaction)} />
                <Line label="Daily limit" value={money(policy.dailyLimit)} />
                <Line label="Monthly limit" value={money(policy.monthlyLimit)} />
              </dl>

              <div className="mt-4">
                <p className="mb-2 text-[12px] text-faint">Allowed services</p>
                <div className="flex flex-wrap gap-1.5">
                  {policy.services.map((service) => (
                    <Pill key={service}>{resourceLabel(service)}</Pill>
                  ))}
                </div>
              </div>

              <footer className="mt-auto flex items-center justify-between gap-3 border-t border-hairline pt-4 text-[12.5px]">
                <span className="text-muted">
                  {users.length === 0
                    ? 'No agents using this policy'
                    : `${users.length} agent${users.length > 1 ? 's' : ''} using this policy`}
                </span>
                <button
                  type="button"
                  onClick={() =>
                    push({
                      tone: 'info',
                      title: 'Policy editor is next',
                      body: `${policy.name} is read-only in this build.`,
                    })
                  }
                  className="press text-muted hover:text-authority"
                >
                  Edit →
                </button>
              </footer>
            </Card>
          )
        })}
      </div>
    </>
  )
}

function LivePolicyCard({ policy }: { policy: Policy }) {
  const records = policy.live!
  const agent = useParole().index[policy.name]
  return (
    <Card className="flex flex-col">
      <div className="-mx-[13px] -mt-[13px]">
        <TitleBar
          title={
            <Link to={`/agents/${policy.name}`} className="font-mono text-white underline-offset-2 hover:underline">
              {policy.name}
            </Link>
          }
          action={
            <span className="flex flex-wrap items-center justify-end gap-1.5">
              {agent && <QuarantineBadge agent={agent} size="sm" />}
              <Pill tone={policy.active ? 'authority' : 'neutral'}>{policy.active ? 'Active' : 'Inactive'}</Pill>
            </span>
          }
        />
      </div>

      <dl className="mt-4 space-y-2">
        <Line label="budget" value={money(records.budget)} mono />
        <Line label="maxPerCall" value={money(records.maxPerCall)} mono />
        <Line label="ratePerMinute" value={money(records.ratePerMinute)} mono />
        {records.swapBudget !== undefined && <Line label="swapBudget" value={money(records.swapBudget)} mono />}
        {records.swapMaxPerCall !== undefined && <Line label="swapMaxPerCall" value={money(records.swapMaxPerCall)} mono />}
        <Line label="allowedAssets" value={records.allowedAssets.join(', ') || 'None set'} mono />
      </dl>

      <dl className="mt-4 space-y-2 border-t border-hairline pt-4">
        <Line
          label="quarantined"
          value={records.quarantined ? (records.quarantinedBy && records.quarantinedBy !== policy.name ? `via ${records.quarantinedBy}` : records.quarantined) : 'no'}
          mono
          muted={!records.quarantined}
        />
        <Line label="quarantineAllows" value={records.quarantineAllows.join(', ') || 'nothing'} mono muted />
        <Line label="quarantineMaxPerCall" value={money(records.quarantineMaxPerCall)} mono muted />
        {records.quarantineSwapMaxPerCall !== undefined && (
          <Line label="quarantineSwapMaxPerCall" value={money(records.quarantineSwapMaxPerCall)} mono muted />
        )}
      </dl>

      <div className="mt-4">
        <p className="mb-2 font-mono text-[12px] text-faint">allowedServices</p>
        <div className="flex flex-wrap gap-1.5">
          {records.allowedServices.length === 0 ? (
            <span className="text-[12.5px] text-faint">None set</span>
          ) : (
            records.allowedServices.map((service) => <Pill key={service}>{service}</Pill>)
          )}
        </div>
      </div>

      {records.resolver && (
        <footer className="mt-auto border-t border-hairline pt-4 text-[12.5px]">
          <a
            href={etherscanUrl('address', records.resolver)}
            target="_blank"
            rel="noreferrer"
            className="press text-muted hover:text-authority"
          >
            Resolver {records.resolver.slice(0, 6)}…{records.resolver.slice(-4)} →
          </a>
        </footer>
      )}
    </Card>
  )
}

function Line({ label, value, mono, muted }: { label: string; value: string; mono?: boolean; muted?: boolean }) {
  return (
    <div className="flex items-baseline justify-between gap-4">
      <dt className={`text-[12.5px] ${mono ? 'font-mono' : ''} ${muted ? 'text-faint' : 'text-muted'}`}>{label}</dt>
      <dd className="numeric min-w-0 truncate text-right text-[13px] text-ink" title={value}>{value}</dd>
    </div>
  )
}
