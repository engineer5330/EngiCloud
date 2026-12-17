import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { initSettings } from './stores/preferences'
import App from './app/App'
void initSettings().then(() =>
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <App />
    </StrictMode>,
  ),
)
