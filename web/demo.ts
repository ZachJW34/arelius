import { gib, type Device, type Command, type Entry, type Timeline, type Metrics } from './model'

const actions = [
  { id: 'steam', name: 'Launch Steam' },
  { id: 'jellyfin', name: 'Restart Jellyfin' },
  { id: 'backup', name: 'Run backup' },
  { id: 'lock', name: 'Lock screen' },
  { id: 'gpu', name: 'Check GPU' },
]
function makeHost(environment: string, server = false): NonNullable<Device['host']> {
  return {
    environment,
    agent_id: `demo-${environment}`,
    version: '0.4.0',
    api_version: 2,
    platform: environment.startsWith('Windows') ? 'windows' : 'linux',
    name: server ? 'Media Server' : 'Demo computer',
    kind: server ? 'server' : 'laptop',
    capabilities: {
      input: server ? null : 'demo',
      power: ['suspend', 'restart', 'shutdown'],
      actions: server ? actions.slice(1, 3) : actions,
      boots: server ? [] : [environment === 'Windows 11' ? 'CachyOS' : 'Windows 11'],
      wake_broadcasts: server ? ['192.168.1.255'] : [],
      metrics: true,
      gpu: !server,
    },
    metrics: {
      cpu: server ? 12 : 18,
      processor: server ? 'AMD Ryzen 5 5600G' : 'Intel Core i9-14900HX',
      temperature: server ? 37 : 54,
      memory: (server ? 9 : 21.8) * gib,
      memory_total: (server ? 32 : 64) * gib,
      disk: 312 * gib,
      disk_total: 960 * gib,
      uptime: server ? 343008 : 29701,
      gpu: server
        ? null
        : { name: 'NVIDIA RTX 5080', usage: 42, temperature: 61, vram: 6.1 * gib, vram_total: 16 * gib },
    },
  }
}
export function demoDevices(): Device[] {
  return [
    {
      id: 'legion',
      kind: 'laptop',
      name: 'Legion Pro 7i',
      address: '192.168.1.24',
      can_wake: true,
      host: makeHost('CachyOS'),
    },
    {
      id: 'desktop',
      kind: 'desktop',
      name: 'Desktop',
      address: '192.168.1.36',
      can_wake: true,
      host: null,
      lastEnvironment: 'Windows 11',
    },
    {
      id: 'media',
      kind: 'server',
      name: 'Media Server',
      address: '192.168.1.12',
      can_wake: true,
      host: makeHost('Ubuntu', true),
    },
  ]
}
export function demoActivity(): Entry[] {
  const now = Date.now()
  return [
    { id: 'legion', label: 'Launch Steam', time: now - 128000, output: 'Steam launched.' },
    { id: 'legion', label: 'Run backup', time: now - 1080000, output: 'Backup complete. 118 files copied.' },
    { id: 'media', label: 'Restart Jellyfin', time: now - 2400000, output: 'Jellyfin is running.' },
    { id: 'legion', label: 'Boot CachyOS', time: now - 29701000, output: 'CachyOS is online.' },
  ]
}

function simulate(m: Metrics, t: number): Metrics {
  const wave = (n: number) => Math.sin(t / n)
  const jitter = () => Math.random() - 0.5
  const cpu = Math.round(19 + wave(3) * 5 + wave(1.5) * 4 + jitter() * 15 + (Math.random() > 0.86 ? 20 : 0))
  const gpu = Math.round(42 + wave(3.7) * 10 + wave(1.26) * 5 + jitter() * 16)
  return {
    ...m,
    cpu,
    uptime: m.uptime + 2,
    temperature: Math.round((m.gpu ? 50 : 35) + cpu * 0.22),
    memory: m.memory_total * (0.34 + wave(7) * 0.022 + wave(2.5) * 0.013 + jitter() * 0.026),
    gpu: m.gpu && {
      ...m.gpu,
      usage: gpu,
      temperature: Math.round(51 + gpu * 0.23),
      vram: m.gpu.vram_total * (0.38 + wave(5) * 0.05 + wave(2.9) * 0.031 + jitter() * 0.033),
    },
  }
}
export function demoHistory(devices: Device[]): Timeline {
  const now = Date.now()
  return Object.fromEntries(
    devices.map((d) => {
      const m = d.host?.metrics
      return [
        d.id,
        m
          ? Array.from({ length: 150 }, (_, i) => ({
              time: now - (149 - i) * 2000,
              metrics: i === 149 ? m : simulate(m, i),
            }))
          : [],
      ]
    }),
  )
}
export function tick(devices: Device[]) {
  return devices.map((d) =>
    d.host?.metrics ? { ...d, host: { ...d.host, metrics: simulate(d.host.metrics, Date.now() / 2000) } } : d,
  )
}
export function simulateCommand(d: Device, cmd: Command): Device {
  if (cmd.type === 'wake') {
    const host = makeHost(d.lastEnvironment || 'Linux', d.kind === 'server')
    if (host.metrics) {
      host.metrics.uptime = 0
      if (d.kind === 'desktop' && host.metrics.gpu) host.metrics.gpu.name = 'NVIDIA RTX 3090'
    }
    return { ...d, host }
  }
  if (!d.host) return d
  if (cmd.type === 'power' && cmd.operation !== 'restart')
    return { ...d, lastEnvironment: d.host.environment, host: null }
  if (cmd.type === 'boot' || cmd.type === 'power') {
    const host = { ...d.host, metrics: d.host.metrics && { ...d.host.metrics, uptime: 0 } }
    if (cmd.type === 'boot') {
      host.capabilities = { ...host.capabilities, boots: [host.environment] }
      host.environment = cmd.environment
      host.platform = cmd.environment.startsWith('Windows') ? 'windows' : 'linux'
      host.agent_id = `demo-${cmd.environment}`
    }
    return { ...d, host }
  }
  return d
}
