import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { setTokenPrompter, type TokenKind } from '../../lib/auth/adminToken'
import { Button } from '../common/Button'
import { Label, TextInput } from '../common/Field'
import { Modal, ModalFoot, ModalHead } from '../common/Modal'

interface Ask {
  kind: TokenKind
  retry: boolean
  resolve: (token: string | null) => void
}

const WHO: Record<TokenKind, { title: string; env: string }> = {
  runner: { title: 'Agent runner token', env: 'RUNNER_TOKEN' },
  gateway: { title: 'Gateway admin token', env: 'ADMIN_TOKEN' },
}

export function AdminTokenPrompt() {
  const [ask, setAsk] = useState<Ask | null>(null)
  const [value, setValue] = useState('')
  const current = useRef<Ask | null>(null)

  useEffect(() => {
    setTokenPrompter(
      (kind, retry) =>
        new Promise<string | null>((resolve) => {
          current.current?.resolve(null)
          const next = { kind, retry, resolve }
          current.current = next
          setValue('')
          setAsk(next)
        }),
    )
    return () => {
      setTokenPrompter(null)
      current.current?.resolve(null)
      current.current = null
    }
  }, [])

  const finish = useCallback((token: string | null) => {
    current.current?.resolve(token)
    current.current = null
    setAsk(null)
    setValue('')
  }, [])

  const cancel = useCallback(() => finish(null), [finish])

  function submit(e: FormEvent) {
    e.preventDefault()
    if (value.trim()) finish(value.trim())
  }

  const who = ask ? WHO[ask.kind] : WHO.runner

  return (
    <Modal open={Boolean(ask)} onClose={cancel} labelledBy="token-prompt-title" width="max-w-md">
      <form onSubmit={submit}>
        <ModalHead
          id="token-prompt-title"
          title={who.title}
          hint={
            ask?.retry
              ? 'That token was refused. Enter the current one.'
              : `This action needs the ${who.env} the service was started with. It is kept in this tab only and sent as a bearer token.`
          }
          onClose={cancel}
        />
        <div className="px-6 py-5">
          <Label htmlFor="token-prompt-input">Token</Label>
          <TextInput
            id="token-prompt-input"
            type="password"
            autoComplete="off"
            autoFocus
            value={value}
            onChange={(e) => setValue(e.target.value)}
          />
        </div>
        <ModalFoot>
          <Button type="button" variant="ghost" onClick={cancel}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" disabled={!value.trim()}>
            Continue
          </Button>
        </ModalFoot>
      </form>
    </Modal>
  )
}
