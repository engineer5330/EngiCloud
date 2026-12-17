import { useState } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { toast } from 'sonner'
import { useT } from '@/locales'
import { services } from '@/services/api'
import { Button } from '@/components/ui/button'
import { Field, Submit } from '@/components/ui'
import logo from '@/assets/logo.svg'

export default function Login() {
  const t = useT(),
    nav = useNavigate()
  const [pending, busy] = useState(false)
  async function login(mail: string, password: string) {
    busy(true)
    try {
      await services.auth.login(mail, password)
      await nav({ to: '/' })
    } catch {
      toast.error(t('Something went wrong'))
    } finally {
      busy(false)
    }
  }
  return (
    <main className="login">
      <form
        className="panel padded stack"
        autoComplete="off"
        onSubmit={(e) => {
          e.preventDefault()
          const fields = new FormData(e.currentTarget)
          void login(String(fields.get('email')), String(fields.get('sample')))
          e.currentTarget.reset()
        }}
      >
        <div className="brand">
          <img src={logo} alt="" />
          EngiCloud
        </div>
        <h1>{t('Sign in to your dashboard')}</h1>
        <p className="muted">{t('Demo only. Use sample credentials. Nothing is sent to a server.')}</p>
        <Field label={t('Email')}>
          <input type="email" name="email" required placeholder="alex@example.com" autoComplete="off" />
        </Field>
        <Field label={t('Password')}>
          <input type="password" required name="sample" autoComplete="new-password" />
        </Field>
        <Submit busy={pending}>{t('Sign in')}</Submit>
        <Button disabled={pending} onClick={() => login('alex@example.com', 'demo')}>
          {t('Open demo')}
        </Button>
      </form>
    </main>
  )
}
