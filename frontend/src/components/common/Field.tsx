import { useState, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes } from 'react'
import { cx } from '../../lib/utils'
import { config } from '../../lib/config'

const CONTROL =
  'well w-full px-2.5 text-[13px] text-ink placeholder:text-faint focus:outline focus:outline-1 focus:outline-dotted focus:outline-ink focus:-outline-offset-4'

export function Label({
  children,
  hint,
  htmlFor,
}: {
  children: ReactNode
  hint?: ReactNode
  htmlFor?: string
}) {
  return (
    <div className="mb-1.5 flex items-baseline justify-between gap-3">
      <label htmlFor={htmlFor} className="text-[12.5px] font-medium text-ink-dim">
        {children}
      </label>
      {hint && <span className="text-[12px] text-faint">{hint}</span>}
    </div>
  )
}

export function TextInput({ className, ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return <input className={cx(CONTROL, 'h-8', className)} {...rest} />
}

function sanitizeDecimal(raw: string, decimals: number): string {
  const cleaned = raw.replace(/[^0-9.]/g, '')
  const dot = cleaned.indexOf('.')
  if (dot === -1) return cleaned
  const whole = cleaned.slice(0, dot)
  const fraction = cleaned.slice(dot + 1).replace(/\./g, '').slice(0, decimals)
  return `${whole}.${fraction}`
}

function parseDecimal(text: string): number | '' {
  return text === '' || text === '.' ? '' : Number(text)
}

function useDecimalText(value: number | '', decimals: number) {
  const [text, setText] = useState(value === '' ? '' : String(value))
  const shown = parseDecimal(text) === value ? text : value === '' ? '' : String(value)
  const accept = (raw: string) => {
    const next = sanitizeDecimal(raw, decimals)
    setText(next)
    return parseDecimal(next)
  }
  return { shown, accept }
}

export function DecimalInput({
  value,
  onValueChange,
  decimals = config.assetDecimals,
  className,
  ...rest
}: Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange'> & {
  value: number | ''
  onValueChange: (value: number | '') => void
  decimals?: number
}) {
  const { shown, accept } = useDecimalText(value, decimals)
  return (
    <input
      inputMode="decimal"
      value={shown}
      onChange={(e) => onValueChange(accept(e.target.value))}
      className={cx(CONTROL, 'numeric h-8', className)}
      {...rest}
    />
  )
}

export function MoneyInput({
  value,
  onValueChange,
  max,
  id,
  invalid,
  decimals = config.assetDecimals,
}: {
  value: number | ''
  onValueChange: (value: number | '') => void
  max?: number
  id?: string
  invalid?: boolean
  decimals?: number
}) {
  const { shown, accept } = useDecimalText(value, decimals)
  return (
    <div
      className={cx(
        'well flex h-10 items-center focus-within:outline focus-within:outline-1 focus-within:outline-dotted focus-within:outline-ink focus-within:-outline-offset-4',
        invalid && 'outline outline-2 outline-blocked',
      )}
    >
      <span className="numeric pl-3 text-[15px] text-faint">$</span>
      <input
        id={id}
        inputMode="decimal"
        value={shown}
        max={max}
        placeholder="0.00"
        onChange={(e) => onValueChange(accept(e.target.value))}
        className="numeric h-full w-full bg-transparent px-2 text-[17px] font-semibold text-ink placeholder:text-faint focus:outline-none"
      />
    </div>
  )
}

export function Select({
  className,
  children,
  ...rest
}: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <div className="relative">
      <select className={cx(CONTROL, 'h-8 appearance-none pr-8', className)} {...rest}>
        {children}
      </select>
      <svg
        viewBox="0 0 12 12"
        className="pointer-events-none absolute top-[3px] right-[3px] h-[calc(100%-6px)] w-[18px] bg-surface p-[5px] text-ink shadow-[var(--shadow-raised)]"
        aria-hidden
      >
        <path d="M2 4h8L6 8.5z" fill="currentColor" />
      </svg>
    </div>
  )
}

export function Textarea(rest: InputHTMLAttributes<HTMLTextAreaElement>) {
  return (
    <textarea
      className={cx(CONTROL, 'min-h-[72px] resize-none py-2 leading-5')}
      {...(rest as object)}
    />
  )
}

export function Checkbox({
  checked,
  onChange,
  label,
  hint,
  disabled,
}: {
  checked: boolean
  onChange: (checked: boolean) => void
  label: ReactNode
  hint?: ReactNode
  disabled?: boolean
}) {
  return (
    <label
      className={cx(
        'flex cursor-pointer items-start gap-3 border p-3 has-[:focus-visible]:outline-1 has-[:focus-visible]:outline-dotted has-[:focus-visible]:outline-ink active:bg-hairline/40',
        disabled && 'cursor-not-allowed opacity-45',
        checked
          ? 'border-line bg-sunken hover:bg-raised'
          : 'border-hairline bg-sunken hover:border-line hover:bg-raised',
      )}
    >
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
        className="sr-only"
      />
      <span
        aria-hidden
        className={cx(
          'well mt-px flex h-[15px] w-[15px] shrink-0 items-center justify-center text-ink',
        )}
      >
        {checked && (
          <svg viewBox="0 0 12 12" className="h-3 w-3">
            <path d="M2.5 6.2 4.8 8.5 9.5 3.8" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        )}
      </span>
      <span className="min-w-0">
        <span className="block text-[13px] text-ink">{label}</span>
        {hint && <span className="mt-0.5 block text-[12px] leading-4 text-muted">{hint}</span>}
      </span>
    </label>
  )
}

export function Radio({
  checked,
  onChange,
  label,
  hint,
}: {
  checked: boolean
  onChange: () => void
  label: ReactNode
  hint?: ReactNode
}) {
  return (
    <label
      className={cx(
        'flex cursor-pointer items-start gap-3 border p-3 has-[:focus-visible]:outline-1 has-[:focus-visible]:outline-dotted has-[:focus-visible]:outline-ink active:bg-hairline/40',
        checked
          ? 'border-line bg-sunken hover:bg-raised'
          : 'border-hairline bg-sunken hover:border-line hover:bg-raised',
      )}
    >
      <input type="radio" checked={checked} onChange={onChange} className="sr-only" />
      <span
        aria-hidden
        className={cx(
          'mt-px flex h-4 w-4 shrink-0 items-center justify-center rounded-full border border-line-strong bg-sunken shadow-[inset_1px_1px_0_#9a98a3]',
        )}
      >
        {checked && <span className="h-1.5 w-1.5 rounded-full bg-ink" />}
      </span>
      <span className="min-w-0">
        <span className="block text-[13px] text-ink">{label}</span>
        {hint && <span className="mt-0.5 block text-[12px] leading-4 text-muted">{hint}</span>}
      </span>
    </label>
  )
}
