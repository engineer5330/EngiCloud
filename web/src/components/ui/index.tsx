import { type ReactNode, type ComponentProps, useState } from 'react'
import * as Dialog from '@radix-ui/react-dialog'
import * as Dropdown from '@radix-ui/react-dropdown-menu'
import * as Tooltip from '@radix-ui/react-tooltip'
import * as SwitchPrimitive from '@radix-ui/react-switch'
import { Inbox, LoaderCircle, Search, X, Check } from 'lucide-react'
import { useT, statusNames } from '@/locales'
import type { Status } from '@/types'
import { Button } from './button'
import { cn } from '@/utils/cn'

export function Tip({ text, children }: { text: string; children: ReactNode }) {
  return (
    <Tooltip.Root>
      <Tooltip.Trigger asChild>{children}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content className="tooltip" sideOffset={6}>
          {text}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}
export function IconButton({
  label,
  children,
  ...props
}: ComponentProps<typeof Button> & { label: string }) {
  return (
    <Tip text={label}>
      <Button variant="ghost" size="icon" aria-label={label} {...props}>
        {children}
      </Button>
    </Tip>
  )
}
export function Menu({
  trigger,
  children,
  align = 'end',
  className,
}: {
  trigger: ReactNode
  children: ReactNode
  align?: 'start' | 'end'
  className?: string
}) {
  return (
    <Dropdown.Root modal={false}>
      <Dropdown.Trigger asChild>{trigger}</Dropdown.Trigger>
      <Dropdown.Portal>
        <Dropdown.Content
          align={align}
          sideOffset={6}
          collisionPadding={10}
          className={cn('menu', className)}
        >
          {children}
        </Dropdown.Content>
      </Dropdown.Portal>
    </Dropdown.Root>
  )
}
export function Item({
  children,
  onClick,
  active,
  danger,
}: {
  children: ReactNode
  onClick: () => void
  active?: boolean
  danger?: boolean
}) {
  return (
    <Dropdown.Item className={cn('menu-item', danger && 'danger')} onSelect={onClick}>
      {children}
      {active && <Check className="ml-auto" />}
    </Dropdown.Item>
  )
}
export function Modal({
  title,
  description,
  children,
  onClose,
  className,
}: {
  title: string
  description?: string
  children: ReactNode
  onClose: () => void
  className?: string
}) {
  const t = useT()
  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) onClose()
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="overlay" />
        <Dialog.Content className={cn('modal', className)} aria-describedby={undefined}>
          <div className="modal-title">
            <Dialog.Title>{title}</Dialog.Title>
            <Dialog.Close asChild>
              <Button variant="ghost" size="icon" aria-label={t('Close')}>
                <X />
              </Button>
            </Dialog.Close>
          </div>
          {description && <Dialog.Description className="muted mb-4">{description}</Dialog.Description>}
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
export function Switch({
  checked,
  onChange,
  label,
}: {
  checked: boolean
  onChange: (next: boolean) => void
  label: string
}) {
  return (
    <SwitchPrimitive.Root
      className="switch"
      aria-label={label}
      checked={checked}
      onCheckedChange={onChange}
    >
      <SwitchPrimitive.Thumb />
    </SwitchPrimitive.Root>
  )
}
export function Field({
  label,
  children,
  wide = false,
}: {
  label: string
  children: ReactNode
  wide?: boolean
}) {
  return (
    <label className={cn('field', wide && 'col-span-full')}>
      <span>{label}</span>
      {children}
    </label>
  )
}
export function Select({
  options,
  ...props
}: ComponentProps<'select'> & { options: readonly (string | [string, string])[] }) {
  return (
    <select {...props}>
      {options.map((option) => {
        const [key, label] = typeof option === 'string' ? [option, option] : option
        return (
          <option value={key} key={key}>
            {label}
          </option>
        )
      })}
    </select>
  )
}
export function SearchBox({
  value,
  onChange,
  placeholder,
}: {
  value: string
  onChange: (value: string) => void
  placeholder: string
}) {
  const t = useT()
  return (
    <div className="search-box">
      <Search />
      <input
        type="text"
        aria-label={placeholder}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
      />
      {value && (
        <button aria-label={t('Clear filters')} onClick={() => onChange('')}>
          <X />
        </button>
      )}
    </div>
  )
}
export function StatusBadge({ status }: { status: Status }) {
  const t = useT()
  return (
    <span className={'badge ' + status}>
      <i className="dot" />
      {t(statusNames[status])}
    </span>
  )
}
export function Segments<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: readonly T[]
  value: T
  onChange: (v: T) => void
  label: (v: T) => string
}) {
  return (
    <div className="segments">
      {options.map((opt) => (
        <button key={opt} type="button" aria-pressed={opt === value} onClick={() => onChange(opt)}>
          {label(opt)}
        </button>
      ))}
    </div>
  )
}
export function Empty({
  title,
  description,
  children,
}: {
  title: string
  description?: string
  children?: ReactNode
}) {
  return (
    <div className="empty">
      <Inbox />
      <h3>{title}</h3>
      {description && <p>{description}</p>}
      {children}
    </div>
  )
}
export function Skeleton({ height = 160 }: { height?: number }) {
  const t = useT()
  return <div role="status" aria-label={t('Loading')} className="skeleton" style={{ height }} />
}
export function Submit({
  children,
  busy,
  destructive = false,
  disabled = false,
}: {
  children: ReactNode
  busy?: boolean
  destructive?: boolean
  disabled?: boolean
}) {
  return (
    <Button variant={destructive ? 'destructive' : 'default'} type="submit" disabled={busy || disabled}>
      {busy && <LoaderCircle className="animate-spin" />}
      {children}
    </Button>
  )
}
export function Confirm({
  title,
  description,
  action,
  onClose,
  onConfirm,
}: {
  title: string
  description: string
  action: string
  onClose: () => void
  onConfirm: () => Promise<void>
}) {
  const t = useT(),
    [busy, setBusy] = useState(false)
  return (
    <Modal title={title} onClose={onClose} description={description} className="narrow">
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          setBusy(true)
          try {
            await onConfirm()
          } finally {
            setBusy(false)
          }
        }}
      >
        <div className="actions">
          <Button onClick={onClose}>{t('Cancel')}</Button>
          <Submit destructive busy={busy}>
            {action}
          </Submit>
        </div>
      </form>
    </Modal>
  )
}
