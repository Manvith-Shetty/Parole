import type { ButtonHTMLAttributes, ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { cx } from '../../lib/utils'

type Variant = 'primary' | 'secondary' | 'ghost' | 'danger'
type Size = 'sm' | 'md'

const VARIANTS: Record<Variant, string> = {
  primary: 'bevel-btn font-bold border border-ink',
  secondary: 'bevel-btn',
  ghost: 'bevel-btn',
  danger: 'bevel-btn font-bold text-blocked!',
}

const SIZES: Record<Size, string> = {
  sm: 'min-h-[26px] px-3 text-[12px] gap-1.5',
  md: 'min-h-[30px] px-[14px] text-[12.5px] gap-2',
}

const BASE =
  'inline-flex items-center justify-center whitespace-nowrap select-none disabled:pointer-events-none disabled:opacity-50 disabled:text-faint'

export function Button({
  variant = 'secondary',
  size = 'md',
  className,
  children,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: Size }) {
  return (
    <button className={cx(BASE, VARIANTS[variant], SIZES[size], className)} {...rest}>
      {children}
    </button>
  )
}

export function ButtonLink({
  to,
  variant = 'secondary',
  size = 'md',
  className,
  children,
}: {
  to: string
  variant?: Variant
  size?: Size
  className?: string
  children: ReactNode
}) {
  return (
    <Link to={to} className={cx(BASE, VARIANTS[variant], SIZES[size], className)}>
      {children}
    </Link>
  )
}
