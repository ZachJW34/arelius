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
export type Capabilities = {
  input: string | null
  input_unavailable?: string
  power: Power[]
  actions: Action[]
  boots: string[]
  wake_broadcasts: string[]
  metrics: boolean
  gpu: boolean
}
export type Runtime = { service: boolean; started_at: number }
export type Host = {
  agent_id: string
  api_version: number
  version: string
  platform: string
  name: string
  kind: Kind
  environment: string
  runtime?: Runtime
  capabilities: Capabilities
  metrics: Metrics | null
}
export type Health = {
  status: 'unknown' | 'online' | 'offline' | 'degraded' | 'unauthorized' | 'incompatible' | 'conflict'
  detail: string | null
  last_seen: number | null
  latency_ms: number | null
}
export type Environment = Health & {
  agent_id: string
  environment: string
  url: string
  http_status?: number | null
  checked_at?: number | null
  failures?: number
  last_runtime?: Runtime | null
  platform?: string | null
}
export type Wake = { mac: string; relay: string; broadcast: string }
export type Device = {
  id: string
  name: string
  kind: Kind
  address: string
  can_wake: boolean
  host: Host | null
  lastEnvironment?: string
  health?: Health
  environments?: Environment[]
  wake?: Wake | null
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
export type Frame = { time: number; metrics: Metrics; agent?: string }
export type Timeline = Record<string, Frame[]>

export const powerLabels = { restart: 'Restart', shutdown: 'Shut down', suspend: 'Suspend' }
export const gib = 1024 ** 3

export async function api(token: string, device?: Device, command?: Command) {
  const target = device ? `/${encodeURIComponent(device.id)}` : ''
  const query = device?.host
    ? `?${new URLSearchParams({ expected: device.host.environment, agent_id: device.host.agent_id })}`
    : ''
  return request(token, `/api/devices${target}${query}`, command ? 'POST' : 'GET', command)
}
async function request(token: string, path: string, method: string, body?: unknown) {
  const response = await fetch(path, {
    method,
    headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    redirect: 'error',
    signal: AbortSignal.timeout(method === 'GET' ? 5000 : 37000),
  })
  if (response.status === 401) throw Error('Access token rejected.')
  if (!response.ok)
    throw Error((await response.text()).slice(0, 32768) || `Request failed (${response.status})`)
  return response
}
export async function registry<T = void>(
  token: string,
  path: string,
  method = 'POST',
  body?: unknown,
): Promise<T> {
  const res = await request(token, `/api/registry${path}`, method, body)
  return res.status === 204 ? (undefined as T) : res.json()
}
export async function loadDevices(token: string): Promise<Device[]> {
  const response = await api(token)
  if (!response.headers.get('Content-Type')?.includes('application/json'))
    throw Error('Agent API unavailable. Start the Rust service first.')
  const rows: (Device & Health)[] = await response.json()
  if (rows[0]?.host?.api_version !== 2) throw Error('This dashboard requires Arelius API version 2.')
  return rows.map((d) => {
    const last = d.environments?.filter((e) => e.last_seen).sort((a, b) => b.last_seen! - a.last_seen!)[0]
    const { status, detail, last_seen, latency_ms } = d
    return { ...d, health: { status, detail, last_seen, latency_ms }, lastEnvironment: last?.environment }
  })
}
export function record(previous: Timeline, devices: Device[], time: number) {
  const next: Timeline = Object.create(null)
  for (const d of devices) {
    const metrics = d.host?.metrics
    if (!metrics) {
      next[d.id] = []
      continue
    }
    const agent = d.host?.agent_id
    const frames = Object.hasOwn(previous, d.id) ? previous[d.id] : []
    next[d.id] = [
      ...frames.filter((f) => f.time > time - 300000 && (!f.agent || f.agent === agent)),
      { time, metrics, agent },
    ]
  }
  return next
}
