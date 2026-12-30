import { useState, type CSSProperties } from 'react'
import { Activity, ChevronDown, Cpu, Database, Gpu, HardDrive, MemoryStick, Thermometer } from 'lucide-react'
import { gib, type Frame, type Metrics } from './model'

const percentage = (used: number, total: number) => (100 * used) / total
const size = (used: number, total: number) =>
  `${(used / gib).toFixed(1)} / ${Number((total / gib).toFixed(1))} GB`
const cards = {
  cpu: {
    name: 'CPU',
    icon: Cpu,
    value: (m: Metrics) => m.cpu,
    detail: (m: Metrics) => m.processor.replace(/\(R\)|\(TM\)| CPU @.*/g, ''),
    temperature: (m: Metrics) => m.temperature,
  },
  gpu: {
    name: 'GPU',
    icon: Gpu,
    value: (m: Metrics) => m.gpu!.usage,
    detail: (m: Metrics) => m.gpu!.name.replace(/GeForce | with Max-Q Design| Laptop GPU/g, ''),
    temperature: (m: Metrics) => m.gpu!.temperature,
  },
  ram: {
    name: 'RAM',
    icon: MemoryStick,
    value: (m: Metrics) => percentage(m.memory, m.memory_total),
    detail: (m: Metrics) => size(m.memory, m.memory_total),
  },
  vram: {
    name: 'VRAM',
    icon: Database,
    value: (m: Metrics) => percentage(m.gpu!.vram, m.gpu!.vram_total),
    detail: (m: Metrics) => size(m.gpu!.vram, m.gpu!.vram_total),
  },
  disk: {
    name: 'Storage',
    icon: HardDrive,
    value: (m: Metrics) => percentage(m.disk, m.disk_total),
    detail: (m: Metrics) => size(m.disk, m.disk_total),
  },
}
type Key = keyof typeof cards

function MetricCard({ id, frames, seconds }: { id: Key; frames: Frame[]; seconds: number }) {
  const data = cards[id]
  const [hover, setHover] = useState<number>()
  const samples = frames.filter(
    (f) =>
      f.time > frames.at(-1)!.time - seconds * 1000 && (f.metrics.gpu || (id !== 'gpu' && id !== 'vram')),
  )
  const current = samples.at(-1)!
  const point = samples[hover ?? -1] || current
  const temp = 'temperature' in data ? data.temperature(point.metrics) : null
  const values = samples.map((f) => data.value(f.metrics))
  const min = Math.min(...values),
    max = Math.max(...values)
  const span = Math.max(max - min, 12)
  const bottom = Math.max(0, (max + min - span) / 2 - span * 0.38)
  const coord = (n: number) => [
    (n * 240) / Math.max(values.length - 1, 1),
    64 - ((values[n] - bottom) * 41) / span,
  ]
  const path = 'M' + values.map((_, n) => coord(n).join(',')).join(' L')
  const [x, y] = coord(hover !== undefined && hover < samples.length ? hover : values.length - 1)
  return (
    <article className="metric panel" style={{ '--series': `var(--${id})` } as CSSProperties}>
      <div className="row label">
        <data.icon size={17} />
        {data.name}
        {temp != null && (
          <small className="end">
            <Thermometer size={14} />
            {Math.round(temp)}°C
          </small>
        )}
      </div>
      <strong>
        {Math.round(data.value(point.metrics))}
        <span>%</span>
      </strong>
      <p title={data.detail(point.metrics)}>
        {point === current
          ? data.detail(point.metrics)
          : `${Math.round((current.time - point.time) / 1000)}s ago`}
      </p>
      <svg
        className="spark"
        viewBox="0 0 240 68"
        preserveAspectRatio="none"
        aria-hidden
        onPointerMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect()
          setHover(Math.round(((e.clientX - r.left) / r.width) * (values.length - 1)))
        }}
        onPointerLeave={() => setHover(undefined)}
      >
        <defs>
          <linearGradient id={id} x2="0" y2="1">
            <stop stopColor="currentColor" stopOpacity=".32" />
            <stop offset="1" stopColor="currentColor" stopOpacity=".035" />
          </linearGradient>
        </defs>
        {values.length > 1 && (
          <>
            <path d={path + ' V70H0Z'} fill={`url(#${id})`} />
            <path
              d={path}
              fill="none"
              stroke="currentColor"
              strokeWidth="1.8"
              vectorEffect="non-scaling-stroke"
              strokeLinejoin="round"
            />
          </>
        )}
        {(hover !== undefined || values.length === 1) && (
          <>
            <path d={`M${x} 0V68`} stroke="currentColor" opacity=".36" />
            <circle cx={x} cy={y} r="4" fill="currentColor" />
          </>
        )}
      </svg>
    </article>
  )
}

export function LiveMetrics({ frames }: { frames: Frame[] }) {
  const [seconds, setSeconds] = useState(60)
  const latest = frames.at(-1)?.metrics
  const keys: Key[] = latest?.gpu ? ['cpu', 'gpu', 'ram', 'vram'] : ['cpu', 'ram']
  if (!latest?.gpu && latest?.disk_total) keys.push('disk')
  return (
    <section>
      <div className="section-title">
        <h2>Live metrics</h2>
        <Activity size={17} className="accent" />
        <label className="end range">
          {seconds === 60 ? 'Last 60s' : seconds === 30 ? 'Last 30s' : 'Last 5m'} <ChevronDown size={14} />
          <select
            aria-label="Chart range"
            value={seconds}
            onChange={(e) => setSeconds(Number(e.target.value))}
          >
            <option value="30">Last 30s</option>
            <option value="60">Last 60s</option>
            <option value="300">Last 5m</option>
          </select>
        </label>
      </div>
      {latest ? (
        <div className={`metric-grid count-${keys.length}`}>
          {keys.map((k) => (
            <MetricCard id={k} key={k} frames={frames} seconds={seconds} />
          ))}
        </div>
      ) : (
        <p>Waiting for the first sample…</p>
      )}
    </section>
  )
}
