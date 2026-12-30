import { defineConfig } from 'vite'

export default defineConfig({
  server: {
    // The generated configuration contains controller and peer credentials.
    fs: { deny: ['**/*.toml', '.env', '.env.*', '*.{crt,pem}', '**/.git/**'] },
    proxy: { '/api': 'http://127.0.0.1:7810' },
  },
})
