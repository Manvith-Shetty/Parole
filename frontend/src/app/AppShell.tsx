import { useEffect, useRef, useState } from 'react'
import { Outlet } from 'react-router-dom'
import { Sidebar } from '../components/layout/Sidebar'
import { Topbar } from '../components/layout/Topbar'
import { Taskbar } from '../components/layout/Taskbar'
import { CommandMenu } from '../components/layout/CommandMenu'
import { CreateAgentModal } from '../components/agents/CreateAgentModal'
import { CreateLiveAgentModal } from '../components/agents/CreateLiveAgentModal'
import { RevokeAgentModal } from '../components/agents/RevokeAgentModal'
import { RunAgentModal } from '../components/agents/RunAgentModal'
import { AgentDrawer } from '../components/agents/AgentDrawer'
import { TransactionDrawer } from '../components/activity/TransactionDrawer'
import { DemoControls } from '../components/demo/DemoControls'
import { AdminTokenPrompt } from '../components/layout/AdminTokenPrompt'
import { config } from '../lib/config'
import { explain } from '../lib/live/wallet'
import { useParole } from '../lib/store'
import { Button } from '../components/common/Button'
import { useToast } from './toast'
import { useUI } from './ui'

export function AppShell() {
  const ui = useUI()
  const { revokeAgent, index, live, demoMode, setDemoMode } = useParole()
  const { push } = useToast()
  const [navOpen, setNavOpen] = useState(false)
  const [revoking, setRevoking] = useState(false)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        ui.setCommandOpen(true)
      }
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [ui])

  useEffect(() => {
    if (!navOpen) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setNavOpen(false)
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [navOpen])

  const shown = useRef(new Set<string>())
  const scanErrors = live.active ? live.snapshot?.scanErrors : undefined
  useEffect(() => {
    for (const message of scanErrors ?? []) {
      if (shown.current.has(message)) continue
      shown.current.add(message)
      push({ tone: 'blocked', title: 'Part of the tree could not be read', body: message })
    }
  }, [scanErrors, push])

  return (
    <div className="flex min-h-screen gap-3 pb-9">
      <div className="sticky top-3 mt-3 ml-3 hidden h-[calc(100vh-36px-24px)] lg:block">
        <Sidebar />
      </div>

      {navOpen && (
        <div className="fixed inset-0 z-[45] lg:hidden">
          <button
            type="button"
            aria-label="Close navigation"
            onClick={() => setNavOpen(false)}
            className="absolute inset-0 bg-ink/25"
          />
          <div className="animate-slide-in absolute top-2 bottom-11 left-2">
            <Sidebar onNavigate={() => setNavOpen(false)} />
          </div>
        </div>
      )}

      <div className="flex min-w-0 flex-1 flex-col px-3 pt-3 lg:pl-0">
        <Topbar
          onOpenCommand={() => ui.setCommandOpen(true)}
          onOpenNav={() => setNavOpen(true)}
        />
        <main className="mx-auto w-full max-w-[1320px] flex-1 px-1 pt-5 pb-8 lg:px-3">
          {demoMode && (
            <div className="window mb-4 flex flex-wrap items-center justify-between gap-3 border-l-4 border-delegated px-4 py-3">
              <div className="copy min-w-0 flex-1 space-y-1 text-[13px] text-ink-dim">
                <p>
                  <span className="bg-delegated-dim px-1 font-bold text-delegated">Sample data.</span> The agents, payments and receipts on
                  this page are built-in sample data. Nothing here is read from or sent to {config.ensNetworkLabel} or{' '}
                  {config.hederaNetworkName}.
                </p>
                {!config.treeConfigured && (
                  <p className="text-[12.5px] text-muted">
                    To read a live tree, set <Env name="VITE_ENS_TOP_REGISTRY" />, <Env name="VITE_ENS_REGISTRAR" /> and{' '}
                    <Env name="VITE_ENS_FROM_BLOCK" /> to a deployed Parole tree, and <Env name="VITE_GATEWAY_URL" /> and{' '}
                    <Env name="VITE_RUNNER_URL" /> to your gateway and runner. The README shows how to run them locally.
                  </p>
                )}
              </div>
              {config.treeConfigured && (
                <Button size="sm" onClick={() => setDemoMode(false)}>
                  Show the live system
                </Button>
              )}
            </div>
          )}
          <Outlet />
        </main>
      </div>

      <CommandMenu
        open={ui.commandOpen}
        onClose={() => ui.setCommandOpen(false)}
        onCreateAgent={() => ui.openCreate()}
        onRunAgent={live.active && config.runnerEnabled ? () => ui.openRun() : undefined}
      />

      {live.active ? (
        <CreateLiveAgentModal
          key={ui.createOpen ? `live-${ui.createParentId ?? 'root'}` : 'live-closed'}
          open={ui.createOpen}
          onClose={ui.closeCreate}
          parentId={ui.createParentId}
        />
      ) : (
        <CreateAgentModal
          key={ui.createOpen ? `open-${ui.createParentId ?? 'root'}` : 'closed'}
          open={ui.createOpen}
          onClose={ui.closeCreate}
          parentId={ui.createParentId}
        />
      )}

      {live.active && ui.runOpen && (
        <RunAgentModal
          key={`run-${ui.runAgentId ?? 'default'}-${ui.runPreset?.job?.extend ?? ui.runPreset?.service ?? ''}`}
          open
          onClose={ui.closeRun}
          agentId={ui.runAgentId}
          preset={ui.runPreset}
        />
      )}

      <AgentDrawer
        agent={ui.agentDrawer}
        onClose={ui.closeAgent}
        onRevoke={(agent) => {
          ui.closeAgent()
          ui.openRevoke(agent)
        }}
      />

      <TransactionDrawer event={ui.eventDrawer} onClose={ui.closeEvent} />

      <AdminTokenPrompt />

      <RevokeAgentModal
        agent={ui.revokeTarget}
        onClose={ui.closeRevoke}
        busy={revoking}
        onConfirm={async (agent) => {
          if (!live.active) {
            revokeAgent(agent.id)
            ui.closeRevoke()
            push({
              tone: 'blocked',
              title: 'Agent revoked',
              body: `${agent.name} can no longer authorize spending.`,
            })
            return
          }
          setRevoking(true)
          try {
            if (!live.account) await live.connect()
            await live.revoke(agent.id)
            ui.closeRevoke()
            push({
              tone: 'blocked',
              title: 'Agent revoked',
              body: `${agent.name} can no longer authorize spending. Every agent under it is blocked too.`,
            })
          } catch (error) {
            push({ tone: 'blocked', title: 'Revoke not sent', body: explain(error, agent.account) })
          } finally {
            setRevoking(false)
          }
        }}
      />

      <Taskbar
        startLabel={navOpen ? 'Close navigation' : 'Open navigation or search'}
        onStart={() => {
          if (window.matchMedia('(min-width: 1024px)').matches) ui.setCommandOpen(true)
          else setNavOpen((v) => !v)
        }}
      />

      <DemoControls
        onRequestCreate={(parentId) => ui.openCreate(parentId)}
        onRequestRevoke={(agentId) => {
          const agent = index[agentId]
          if (agent) ui.openRevoke(agent)
        }}
      />
    </div>
  )
}

function Env({ name }: { name: string }) {
  return <code className="border border-hairline bg-sunken px-1 py-px font-mono text-[11.5px] text-ink">{name}</code>
}
