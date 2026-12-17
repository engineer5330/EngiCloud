import { useState } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { toast } from 'sonner'
import { useT } from '@/locales'
import { services, isLive } from '@/services/api'
import { initSettings } from '@/stores/preferences'
import { Button } from '@/components/ui/button'
import { Field, Submit } from '@/components/ui'
import logo from '@/assets/logo.svg'

export default function Login() {
  const t = useT(),
    nav = useNavigate()
  const [pending, busy] = useState(false)
  const setup = services.auth.setupRequired?.()
  const unavailable = services.auth.available?.() === false
  async function login(mail: string, password: string, code?: string) {
    busy(true)
    try {
      await services.auth.login(mail, password, code)
      if (isLive) await initSettings()
      await nav({ to: '/' })
    } catch (error) {
      if (error instanceof Error && error.message === '429')
        toast.error(t('Please wait before trying again.'))
      else toast.error(t(isLive ? 'Check your sign-in details.' : 'Something went wrong'))
    } finally {
      busy(false)
    }
  }
  return (
    <main className="login">
      <form
        className="panel padded stack"
        autoComplete={isLive ? 'on' : 'off'}
        onSubmit={(e) => {
          e.preventDefault()
          const fields = new FormData(e.currentTarget)
          void login(
            String(fields.get('email')),
            String(fields.get('password')),
            String(fields.get('code') ?? ''),
          )
          if (!isLive) e.currentTarget.reset()
        }}
      >
        <div className="brand">
          <img src={logo} alt="" />
          EngiCloud
        </div>
        {unavailable ? (
          <>
            <h1>{t('Core is unavailable')}</h1>
            <Button onClick={() => window.location.reload()}>{t('Retry')}</Button>
          </>
        ) : (
          <>
            <h1>{t(setup ? 'Create administrator account' : 'Sign in to your dashboard')}</h1>
            {!isLive && (
              <p className="muted">
                {t('Demo only. Use sample credentials. Nothing is sent to a server.')}
              </p>
            )}
            {setup && (
              <>
                <p className="muted">{t('Enter the one-time setup code from the Core host.')}</p>
                <Field label={t('Setup code')}>
                  <input
                    name="code"
                    type="password"
                    autoComplete="one-time-code"
                    required
                    maxLength={128}
                  />
                </Field>
              </>
            )}
            <Field label={t('Email')}>
              <input
                type="email"
                name="email"
                required
                placeholder={isLive ? 'admin@example.com' : 'alex@example.com'}
                autoComplete={isLive ? 'username' : 'off'}
              />
            </Field>
            <Field label={t('Password')}>
              <input
                type="password"
                required
                name="password"
                autoComplete={isLive && !setup ? 'current-password' : 'new-password'}
                minLength={setup ? 12 : undefined}
                maxLength={isLive ? 256 : undefined}
                placeholder={setup ? t('At least 12 characters') : undefined}
              />
            </Field>
            <Submit busy={pending}>{t(setup ? 'Create account' : 'Sign in')}</Submit>
            {!isLive && (
              <Button disabled={pending} onClick={() => login('alex@example.com', 'demo')}>
                {t('Open demo')}
              </Button>
            )}
          </>
        )}
      </form>
    </main>
  )
}
