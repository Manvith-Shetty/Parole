import { createServer } from 'vite'

const PORT = 3000
const URL = `http://localhost:${PORT}`

try {
  await fetch(URL, { signal: AbortSignal.timeout(800) })
  console.log(`Already running at ${URL} — not starting a second instance.`)
  process.exit(0)
} catch {
}

const server = await createServer({
  server: { port: PORT, strictPort: true, host: 'localhost' },
})
await server.listen()
server.printUrls()
