import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig, loadEnv } from 'vite'

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '')
  const gatewayUrl = env.GATEWAY_PROXY_TARGET || 'http://localhost:4021'
  const runnerUrl = env.RUNNER_PROXY_TARGET || 'http://localhost:4030'
  const gatewayMainnet = env.GATEWAY_MAINNET_PROXY_TARGET || 'http://localhost:5021'
  const runnerMainnet = env.RUNNER_MAINNET_PROXY_TARGET || 'http://localhost:5030'

  return {
    plugins: [react(), tailwindcss()],
    server: {
      proxy: {
        '/api-mainnet': {
          target: gatewayMainnet,
          changeOrigin: true,
          rewrite: (path) => path.replace(/^\/api-mainnet/, ''),
        },
        '/runner-mainnet': {
          target: runnerMainnet,
          changeOrigin: true,
          rewrite: (path) => path.replace(/^\/runner-mainnet/, ''),
        },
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
