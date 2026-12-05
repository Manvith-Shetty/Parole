import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig, loadEnv } from 'vite'

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '')
  const gatewayUrl = env.GATEWAY_PROXY_TARGET || 'http://localhost:4021'
  const runnerUrl = env.RUNNER_PROXY_TARGET || 'http://localhost:4030'

  return {
    plugins: [react(), tailwindcss()],
    server: {
      proxy: {
        '/api': {
          target: gatewayUrl,
          changeOrigin: true,
          rewrite: (path) => path.replace(/^\/api/, ''),
        },
        '/runner': {
          target: runnerUrl,
          changeOrigin: true,
          rewrite: (path) => path.replace(/^\/runner/, ''),
        },
      },
    },
  }
})
