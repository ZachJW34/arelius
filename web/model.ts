export type Kind = 'laptop' | 'desktop' | 'server'
export type Power = 'restart' | 'shutdown' | 'suspend'
export type Action = { id: string; name: string }
export type Metrics = {
  cpu: number
  processor: string
  temperature: number | null
  memory: number
  memory_total: number
  disk: number
  disk_total: number
  uptime: number
  gpu: { name: string; usage: number; temperature: number | null; vram: number; vram_total: number } | null
}
export type Host = {
  environment: string
  input: string | null
  power: Power[]
  actions: Action[]
  boots: string[]
  metrics: Metrics | null
}
export type Device = {
  id: string
  name: string
  kind: Kind
  address: string
  can_wake: boolean
  host: Host | null
  lastEnvironment?: string
}
export type InputEvent =
  | { kind: 'move'; x: number; y: number }
  | { kind: 'click'; right: boolean }
  | { kind: 'scroll'; up: boolean }
  | { kind: 'text'; text: string }
  | { kind: 'key'; key: string }
export type Command =
  | { type: 'run'; id: string }
  | { type: 'power'; operation: Power }
  | { type: 'boot'; environment: string }
  | { type: 'wake' }
  | { type: 'input'; event: InputEvent }
export type Entry = { id: string; label: string; time: number; output: string; failed?: boolean }
export type Frame = { time: number; metrics: Metrics }
export type Timeline = Record<string, Frame[]>

export const powerLabels = { restart: 'Restart', shutdown: 'Shut down', suspend: 'Suspend' }
export const gib = 1024 ** 3

export async function api(token: string, device?: Device, command?: Command) {
  const target = device
    ? `/${encodeURIComponent(device.id)}?expected=${encodeURIComponent(device.host?.environment ?? '')}`
    : ''
  const response = await fetch(`/api/devices${target}`, {
    method: command ? 'POST' : 'GET',
    headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(command),
    signal: AbortSignal.timeout(command ? 37000 : 5000),
  })
  if (response.status === 401) throw Error('Access token rejected.')
  if (!response.ok)
    throw Error((await response.text()).slice(0, 32768) || `Request failed (${response.status})`)
  return response
}
export async function loadDevices(token: string): Promise<Device[]> {
  const response = await api(token)
  if (!response.headers.get('Content-Type')?.includes('application/json'))
    throw Error('Agent API unavailable. Start the Rust service first.')
  return response.json()
}
export function record(previous: Timeline, devices: Device[], time: number) {
  const next: Timeline = Object.create(null)
  for (const d of devices) {
    const metrics = d.host?.metrics
    if (!metrics) {
      next[d.id] = []
      continue
    }
    const frames = Object.hasOwn(previous, d.id) ? previous[d.id] : []
    next[d.id] = [...frames.filter((f) => f.time > time - 300000), { time, metrics }]
  }
  return next
}
