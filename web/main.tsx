import { useEffect, useRef, useState, type ReactNode } from 'react'
import { createRoot } from 'react-dom/client'
import {
  Archive,
  ArrowRight,
  Check,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  CircleX,
  Clock3,
  CodeXml,
  Cpu,
  EllipsisVertical,
  HardDrive,
  History,
  Laptop,
  LayoutDashboard,
  Lock,
  Menu,
  Monitor,
  Moon,
  MousePointer2,
  Network,
  Palette,
  Play,
  Plug,
  Plus,
  Power as PowerIcon,
  Radio,
  RotateCw,
  Server,
  Settings,
  Settings2,
  SquareTerminal,
  Stethoscope,
  X,
  Zap,
} from 'lucide-react'
import '@fontsource-variable/inter'
import '@fontsource/ibm-plex-mono/latin-500.css'
import {
  api,
  loadDevices,
  powerLabels,
  record,
  type Command,
  type Device,
  type Entry,
  type Timeline,
} from './model'
import { demoActivity, demoDevices, demoHistory, simulateCommand, tick } from './demo'
import Hardware from './Hardware'
import { LiveMetrics } from './Metrics'
import { Remote } from './Remote'
import { Details, Registration, lastSeen, statusLabel } from './Devices'
import './style.css'

const styles = import.meta.glob('./skins/*.css', { eager: true })
const skins = ['Basic', ...Object.keys(styles).map((path) => path.slice('./skins/'.length, -4))]

const views = { Overview: LayoutDashboard, Actions: SquareTerminal, Activity: History }
type View = keyof typeof views
const icons = { laptop: Laptop, desktop: Monitor, server: Server }
const powers = { restart: RotateCw, shutdown: PowerIcon, suspend: Moon }
type Operation = { label: string; command: Command; icon: string }
type Modal =
  | 'connection'
  | 'remote'
  | 'add'
  | 'settings'
  | { manage: string; page: 'actions' | 'details' | 'diagnostics' }
  | { operation: Operation }
  | { entry: Entry }

function uptime(time: number) {
  return `${time >= 86400 ? `${Math.floor(time / 86400)}d ` : ''}${Math.floor(time / 3600) % 24}h ${Math.floor(time / 60) % 60}m`
}
function ago(time: number) {
  const s = (Date.now() - time) / 1000
  if (s < 60) return 'Just now'
  if (s < 3600) return `${Math.floor(s / 60)} min ago`
  if (s < 86400) return `${Math.floor(s / 3600)} hr ago`
  return `${Math.floor(s / 86400)}d ago`
}
function Logo() {
  return (
    <div className="logo">
      <svg width="34" height="34" viewBox="0 0 36 34" fill="currentColor" aria-hidden>
        <path d="M0 32 16 2h7L7 32zm12 0 13-24 11 24h-8l-4-10-5 10" />
      </svg>
      Arelius
    </div>
  )
}
function ActionIcon({ id }: { id: string }) {
  if (id === 'windows')
    return (
      <svg width="21" height="21" viewBox="0 0 21 21" fill="#56acff">
        <path d="M1 1h9v9H1zm10.5 0H20v9h-8.5zM1 11.5h9V20H1zm10.5 0H20V20h-8.5z" />
      </svg>
    )
  if (id === 'steam')
    return (
      <svg width="24" height="24" viewBox="0 0 24 24" fill="currentColor">
        <circle cx="12" cy="12" r="11" />
        <g stroke="var(--surface)" fill="none">
          <circle cx="16" cy="8" r="4" strokeWidth="1.4" />
          <circle cx="16" cy="8" r="2.6" fill="var(--surface)" stroke="none" />
          <path d="m8 16 6-6M1 13l7 3" strokeWidth="3" />
          <circle cx="8" cy="16" r="3" strokeWidth="1.25" />
        </g>
      </svg>
    )
  if (id === 'jellyfin')
    return (
      <svg width="25" height="25" viewBox="0 0 26 26">
        <defs>
          <linearGradient id="jelly">
            <stop stopColor="#c477ee" />
            <stop offset="1" stopColor="#35c6fb" />
          </linearGradient>
        </defs>
        <path
          stroke="url(#jelly)"
          strokeWidth="2.4"
          fill="none"
          d="M12 3Q4 14 2 22Q13 24 24 22Q22 14 14 3Q13 2 12 3Z"
        />
        <path fill="url(#jelly)" d="M13 10 9 18H17Z" />
      </svg>
    )
  const Icon =
    (
      { backup: Archive, lock: Lock, gpu: Cpu, disk: HardDrive, uptime: Clock3, boot: RotateCw } as Record<
        string,
        typeof Archive
      >
    )[id] || CodeXml
  return <Icon size={21} className={id === 'backup' ? 'amber' : 'accent'} />
}
function Dialog({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const el = ref.current!
    el.showModal()
    return () => el.close()
  }, [])
  return (
    <dialog
      aria-label={title}
      ref={ref}
      onCancel={(e) => {
        e.preventDefault()
        close()
      }}
      onClick={(e) => {
        if (e.target === ref.current) close()
      }}
    >
      <div className="modal-body">
        <div className="row">
          <h2>{title}</h2>
          <button aria-label="Close" className="icon end" onClick={close}>
            <X size={19} />
          </button>
        </div>
        {children}
      </div>
    </dialog>
  )
}
function Connect({ connected, onConnect }: { connected: boolean; onConnect: (token: string) => void }) {
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  if (connected)
    return (
      <>
        <p>
          This tab is using the agent at {location.origin}. Disconnect to clear its token and return to the
          demo.
        </p>
        <button onClick={() => onConnect('')}>Disconnect</button>
      </>
    )
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault()
        const token = String(new FormData(e.currentTarget).get('token')).trim()
        setBusy(true)
        try {
          await loadDevices(token)
          onConnect(token)
        } catch (e) {
          setError(String(e))
          setBusy(false)
        }
      }}
    >
      <p>
        Demo mode uses simulated devices. To see live data, start Arelius and open the controller served by
        your agent.
      </p>
      <pre>cargo run -- init{'\n'}cargo run -- serve</pre>
      <p>
        Enter the token from <code>arelius.toml</code> for {location.host}. It stays in this tab until you
        disconnect or close it.
      </p>
      <input
        name="token"
        type="password"
        aria-label="Access token"
        placeholder="Access token"
        autoComplete="off"
        required
      />
      {error && <p className="error">{error}</p>}
      <button className="primary wide" disabled={busy}>
        <Plug size={16} />
        {busy ? 'Connecting…' : 'Connect agent'}
      </button>
    </form>
  )
}
function Dashboard({ token, onConnect }: { token: string; onConnect: (token: string) => void }) {
  const demo = !token
  const [skin, setSkin] = useState(
    () => skins.find((name) => name === localStorage.getItem('skin')) ?? 'Basic',
  )
  const [view, setView] = useState<View>('Overview')
  const [selected, select] = useState('')
  const [devices, setDevices] = useState<Device[]>(() => (demo ? demoDevices() : []))
  const [timeline, setTimeline] = useState<Timeline>(() => (demo ? demoHistory(devices) : {}))
  const [activity, setActivity] = useState<Entry[]>(() => (demo ? demoActivity() : []))
  const [menu, setMenu] = useState('')
  const [drawer, setDrawer] = useState(false)
  const [modal, setModal] = useState<Modal | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const current = useRef(devices)
  const revision = useRef(0)
  const device = devices.find((d) => d.id === selected) || devices[0]
  const managementModal = modal && typeof modal === 'object' && 'manage' in modal ? modal : null
  const managed = devices.find((d) => d.id === managementModal?.manage)
  const host = device?.host
  const caps = host?.capabilities
  const close = () => {
    if (!busy) setModal(null)
  }
  const toggle = (id: string) => setMenu((old) => (old === id ? '' : id))
  const open = (content: Modal) => {
    setMenu('')
    setDrawer(false)
    setModal(content)
  }
  const confirm = (operation: Operation) => open({ operation })
  const changeView = (next: View) => {
    setView(next)
    setMenu('')
    setDrawer(false)
  }
  function update(list: Device[]) {
    current.current = list
    setDevices(list)
    setTimeline((old) => record(old, list, Date.now()))
  }
  async function changed(id?: string) {
    const list = await loadDevices(token)
    revision.current++
    update(list)
    setError('')
    if (id) {
      select(id)
      changeView('Overview')
    }
  }
  const management = { token, devices, changed, close }
  useEffect(() => {
    let cancelled = false
    let timer: number
    async function poll() {
      const before = revision.current
      try {
        const list = demo ? tick(current.current) : await loadDevices(token)
        if (!cancelled && before === revision.current) {
          update(list)
          setError('')
        }
      } catch (e) {
        if (!cancelled && before === revision.current) setError(String(e))
      }
      if (!cancelled) timer = window.setTimeout(poll, 2000)
    }
    timer = window.setTimeout(poll, demo ? 2000 : 0)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [token, demo])
  // An open confirmation or touchpad belongs to one boot session only.
  useEffect(() => {
    setMenu('')
    setModal((old) =>
      old === 'remote' || (old && typeof old === 'object' && 'operation' in old) ? null : old,
    )
  }, [device?.id, host?.agent_id, host?.environment, error])
  useEffect(() => {
    if (managementModal && !managed) setModal(null)
  }, [managementModal, managed])
  useEffect(() => {
    const click = (e: PointerEvent) => {
      if (!(e.target as Element).closest('.drop')) setMenu('')
    }
    const esc = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setMenu('')
        setDrawer(false)
      }
    }
    document.addEventListener('pointerdown', click)
    document.addEventListener('keydown', esc)
    return () => {
      document.removeEventListener('pointerdown', click)
      document.removeEventListener('keydown', esc)
    }
  }, [])

  const boots =
    caps?.boots.map((environment) => ({
      command: { type: 'boot', environment } as Command,
      icon: environment.startsWith('Windows') ? 'windows' : 'boot',
      label: `Boot ${environment.replace(/^Windows \d+$/, 'Windows')}`,
    })) || []
  const actions: Operation[] = [
    ...boots,
    ...(caps?.actions.map(({ id, name }) => ({
      command: { type: 'run', id } as Command,
      label: name,
      icon: id,
    })) || []),
  ]
  const power = caps?.power || []
  const environment = host?.environment
  async function run({ label, command }: Operation) {
    setBusy(true)
    const entry: Entry = { id: device.id, label, time: Date.now(), output: '' }
    try {
      if (demo) {
        update(devices.map((d) => (d === device ? simulateCommand(d, command) : d)))
        entry.output = `Simulated: ${label} on ${device.name}.`
      } else {
        entry.output = (await (await api(token, device, command)).text()).trim() || 'Command completed.'
      }
    } catch (e) {
      entry.output = String(e)
      entry.failed = true
    }
    setBusy(false)
    setActivity((old) => [entry, ...old].slice(0, 100))
    setModal({ entry })
  }
  const connection = () => open('connection')
  function actionList() {
    return (
      <section>
        <div className="section-title">
          <h2>{view === 'Overview' ? 'Quick actions' : `Actions · ${device.name}`}</h2>
          {view === 'Overview' && actions.length > 4 && (
            <button className="link end" onClick={() => changeView('Actions')}>
              All actions <ArrowRight size={15} />
            </button>
          )}
        </div>
        {actions.length ? (
          <div className="action-grid">
            {actions.slice(0, view === 'Overview' ? 4 : undefined).map((a) => (
              <button
                className="action panel"
                key={`${a.command.type}-${a.command.type === 'run' ? a.command.id : a.label}`}
                onClick={() => confirm(a)}
              >
                <ActionIcon id={a.icon} />
                <span>{a.label}</span>
                <Play size={14} className="end" />
              </button>
            ))}
          </div>
        ) : (
          <p>Add an action to this agent’s configuration to see it here.</p>
        )}
      </section>
    )
  }
  function history() {
    return (
      <section>
        <div className="section-title">
          <h2>{view === 'Overview' ? 'Recent activity' : 'Activity'}</h2>
          {view === 'Overview' && activity.length > 0 && (
            <button className="link end" onClick={() => changeView('Activity')}>
              View all <ArrowRight size={15} />
            </button>
          )}
        </div>
        {activity.length ? (
          <div className="events panel">
            {activity.slice(0, view === 'Overview' ? 3 : undefined).map((entry, i) => {
              const source = devices.find((d) => d.id === entry.id)
              const Icon = source ? icons[source.kind] : Monitor
              return (
                <button className="event" key={i} onClick={() => open({ entry })}>
                  <span>
                    {entry.failed ? (
                      <CircleX className="error" size={17} />
                    ) : (
                      <CircleCheck className="accent" size={17} />
                    )}
                    {entry.label}
                  </span>
                  <small>
                    <Icon size={15} />
                    {source?.name || entry.id}
                  </small>
                  <time title={new Date(entry.time).toLocaleString()}>{ago(entry.time)}</time>
                  <ChevronRight size={15} />
                </button>
              )
            })}
          </div>
        ) : (
          <p>Commands you run in this tab will appear here.</p>
        )}
      </section>
    )
  }
  const skinMenu = (
    <div className="drop">
      <button className="plain skin-button" aria-label="Change skin" onClick={() => toggle('skin')}>
        <Palette size={17} />
        <span>{skin}</span>
        <ChevronDown size={14} />
      </button>
      {menu === 'skin' && (
        <div className="popup right">
          {skins.map((s) => (
            <button
              key={s}
              onClick={() => {
                localStorage.setItem('skin', s)
                setSkin(s)
                setMenu('')
              }}
            >
              {s}
              {s === skin && <Check className="accent end" size={15} />}
            </button>
          ))}
        </div>
      )}
    </div>
  )

  return (
    <div className="app" data-skin={skin}>
      <header>
        <button className="icon menu-toggle" aria-label="Devices" onClick={() => setDrawer(true)}>
          <Menu />
        </button>
        <Logo />
        <nav>
          {(Object.keys(views) as View[]).map((v) => {
            const Icon = views[v]
            return (
              <button key={v} className={view === v ? 'active' : ''} onClick={() => changeView(v)}>
                <Icon size={17} />
                {v}
              </button>
            )
          })}
        </nav>
        <div className="tools row end">
          <button className="plain connect" onClick={connection}>
            <i className={demo ? 'dot demo' : error ? 'dot' : 'dot online'} />
            {demo ? 'Demo mode' : error ? 'Disconnected' : 'Connected'}
          </button>
          <span className="divider" />
          {skinMenu}
          <button className="icon" aria-label="Settings" onClick={() => open('settings')}>
            <Settings size={19} />
          </button>
        </div>
      </header>
      {drawer && <div className="shade" onClick={() => setDrawer(false)} />}
      <aside className={`sidebar ${drawer ? 'visible' : ''}`}>
        <div className="side-heading row">
          <h2>Devices</h2>
          <small className="end">{devices.filter((d) => d.host).length} online</small>
        </div>
        {devices.map((d) => {
          const Icon = icons[d.kind]
          return (
            <div key={d.id} className={`device ${d === device ? 'selected' : ''}`}>
              <button
                className="plain device-select"
                aria-current={d === device}
                onClick={() => {
                  select(d.id)
                  changeView('Overview')
                }}
              >
                <Icon size={23} />
                <span>
                  <b>{d.name}</b>
                  <small>
                    {d.health && d.health.status !== 'online'
                      ? statusLabel(d.health.status)
                      : d.host?.environment || d.lastEnvironment || 'Offline'}
                  </small>
                </span>
                <i
                  title={d.health ? statusLabel(d.health.status) : d.host ? 'Online' : 'Offline'}
                  className={`dot end ${d.health && ['conflict', 'unauthorized', 'incompatible', 'degraded'].includes(d.health.status) ? 'demo' : d.host ? 'online' : ''}`}
                />
              </button>
              <button
                className="icon device-menu"
                aria-label={`Manage ${d.name}`}
                aria-haspopup="dialog"
                onClick={() => open({ manage: d.id, page: 'actions' })}
              >
                <EllipsisVertical size={19} />
              </button>
            </div>
          )
        })}
        <button className="add" onClick={() => open('add')}>
          <Plus size={17} />
          Add device
        </button>
        <div className="sidebar-footer">
          <button onClick={connection} className="plain">
            <Plug size={17} />
            {demo ? 'Connect agent' : 'Agent connection'}
            <ChevronRight size={15} className="end" />
          </button>
        </div>
      </aside>
      <main>
        {error ? (
          <div className="panel offline">
            <p className="error">Connection lost. {error}</p>
            <button onClick={connection}>Agent connection</button>
          </div>
        ) : !device ? (
          <p>Connecting…</p>
        ) : view === 'Activity' ? (
          history()
        ) : (
          <>
            <div className={`hero panel ${host ? '' : 'asleep'}`}>
              <Hardware kind={device.kind} />
              <div className="hero-body">
                <div className="row device-title">
                  <h1>{device.name}</h1>
                  <span
                    className={`status ${device.health && device.health.status !== 'online' ? 'warning' : ''}`}
                  >
                    <i className={`dot ${host ? 'online' : ''}`} />
                    {device.health ? statusLabel(device.health.status) : host ? 'Online' : 'Offline'}
                  </span>
                </div>
                <div className="meta row">
                  {(environment || device.lastEnvironment) && (
                    <>
                      <div className="drop">
                        <button className="plain os" disabled={!boots.length} onClick={() => toggle('os')}>
                          {environment?.startsWith('Windows') ? <Monitor size={15} /> : <Cpu size={16} />}
                          {environment || device.lastEnvironment}
                          {boots.length > 0 && <ChevronDown size={14} />}
                        </button>
                        {menu === 'os' && (
                          <div className="popup">
                            <small>Boot environment</small>
                            <button disabled>
                              {environment}
                              <Check size={15} className="end accent" />
                            </button>
                            {boots.map((b) => (
                              <button key={b.label} onClick={() => confirm(b)}>
                                {b.command.type === 'boot' && b.command.environment}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                      <span className="divider" />
                    </>
                  )}
                  <span>
                    <Network size={15} />
                    {device.address}
                  </span>
                  {host?.metrics && (
                    <>
                      <span className="divider" />
                      <span>
                        <Clock3 size={15} />
                        {uptime(host.metrics.uptime)}
                      </span>
                    </>
                  )}
                  {device.health?.latency_ms != null && <span>{device.health.latency_ms} ms</span>}
                </div>
                {!host && device.health && (
                  <p className="diagnostic">
                    {lastSeen(device.health.last_seen)}
                    {device.health.detail && ` · ${device.health.detail}`}
                  </p>
                )}
                {caps?.input_unavailable && (
                  <p className="diagnostic" role="status">
                    Remote input unavailable. {caps.input_unavailable}
                  </p>
                )}
                <div className="row controls">
                  {host ? (
                    <>
                      {caps?.input && (
                        <button
                          className="primary"
                          disabled={!!caps.input_unavailable}
                          onClick={() => open('remote')}
                        >
                          <MousePointer2 size={17} />
                          Remote input
                        </button>
                      )}
                      {power.length > 0 && (
                        <div className="drop">
                          <button onClick={() => toggle('power')}>
                            <PowerIcon size={16} />
                            Power
                            <ChevronDown size={14} />
                          </button>
                          {menu === 'power' && (
                            <div className="popup">
                              {power.map((operation) => {
                                const Icon = powers[operation]
                                return (
                                  <button
                                    key={operation}
                                    onClick={() =>
                                      confirm({
                                        command: { type: 'power', operation },
                                        icon: 'power',
                                        label: powerLabels[operation],
                                      })
                                    }
                                  >
                                    <Icon size={15} />
                                    {powerLabels[operation]}
                                  </button>
                                )
                              })}
                            </div>
                          )}
                        </div>
                      )}
                    </>
                  ) : device.can_wake ? (
                    <button
                      className="primary"
                      onClick={() =>
                        confirm({ command: { type: 'wake' }, label: 'Wake device', icon: 'wake' })
                      }
                    >
                      <Zap size={16} />
                      Wake device
                    </button>
                  ) : null}
                  {!demo && (
                    <button
                      className="details-btn"
                      onClick={() => open({ manage: device.id, page: 'details' })}
                    >
                      <Settings2 size={16} />
                      Device details
                    </button>
                  )}
                  {!demo && (!host || caps?.input_unavailable || device.health?.status === 'degraded') && (
                    <button onClick={() => open({ manage: device.id, page: 'diagnostics' })}>
                      <Stethoscope size={16} />
                      Diagnostics
                    </button>
                  )}
                </div>
              </div>
            </div>
            {host && view === 'Overview' && (
              <LiveMetrics key={device.id} frames={timeline[device.id] || []} />
            )}
            {host && actionList()}
            {view === 'Overview' && history()}
          </>
        )}
      </main>
      {modal === 'connection' && (
        <Dialog title="Agent connection" close={close}>
          <Connect connected={!demo} onConnect={onConnect} />
        </Dialog>
      )}
      {modal === 'add' && (
        <Dialog title="Add device" close={close}>
          {demo ? (
            <>
              <p>Connect to your local controller to register and manage devices.</p>
              <button className="primary" onClick={connection}>
                Connect agent <ArrowRight size={16} />
              </button>
            </>
          ) : (
            <Registration {...management} />
          )}
        </Dialog>
      )}
      {managementModal && managed && (
        <Dialog title={managed.name} close={close}>
          <Details {...management} device={managed} initialPage={managementModal.page} />
        </Dialog>
      )}
      {modal === 'settings' && (
        <Dialog title="Settings" close={close}>
          <p>
            Arelius v{devices[0]?.host?.version || '0.4.0'} · {demo ? 'Simulated devices' : location.host}
          </p>
          <button className="wide" onClick={connection}>
            <Radio size={16} />
            Agent connection
            <ChevronRight className="end" size={16} />
          </button>
          <button className="wide" onClick={() => open('add')}>
            <Plus size={16} />
            Add device
            <ChevronRight className="end" size={16} />
          </button>
          <p>Metrics refresh every 2 seconds. Activity is held in memory for this session.</p>
          <button
            disabled={!activity.length}
            onClick={() => {
              setActivity([])
              close()
            }}
          >
            Clear activity
          </button>
        </Dialog>
      )}
      {modal === 'remote' && (
        <Dialog title={`Remote input · ${device.name}`} close={close}>
          {error || !host ? (
            <p className="error">Device unavailable.</p>
          ) : caps?.input_unavailable ? (
            <p role="status">Remote input unavailable. {caps.input_unavailable}</p>
          ) : caps?.input ? (
            <Remote
              demo={demo}
              backend={caps.input}
              send={async (event) => {
                if (!demo) await api(token, device, { type: 'input', event })
              }}
            />
          ) : (
            <p>
              Remote input is disabled. Set <code>input = &quot;sendinput&quot;</code> on Windows or{' '}
              <code>input = &quot;uinput&quot;</code> on Linux with access to <code>/dev/uinput</code>.
              Restart the agent in your desktop session. Linux also supports xdotool and ydotool.
            </p>
          )}
        </Dialog>
      )}
      {modal && typeof modal === 'object' && 'operation' in modal && (
        <Dialog title={modal.operation.label} close={close}>
          <p>
            {demo ? 'Simulate this command' : 'Run this command'} on <b>{device.name}</b>?
          </p>
          {modal.operation.command.type === 'boot' && (
            <p>
              This will restart the machine and select {modal.operation.command.environment} for the next
              boot.
            </p>
          )}
          <div className="row">
            <button className="end" disabled={busy} onClick={close}>
              Cancel
            </button>
            <button className="primary" disabled={busy || !!error} onClick={() => run(modal.operation)}>
              {busy ? 'Running…' : demo ? 'Simulate' : 'Confirm'}
            </button>
          </div>
        </Dialog>
      )}
      {modal && typeof modal === 'object' && 'entry' in modal && (
        <Dialog title={modal.entry.label} close={close}>
          <p className={modal.entry.failed ? 'error' : 'accent'}>
            {modal.entry.failed ? 'Failed' : demo ? 'Simulated' : 'Completed'} ·{' '}
            {devices.find((d) => d.id === modal.entry.id)?.name}
          </p>
          <pre>{modal.entry.output}</pre>
        </Dialog>
      )}
    </div>
  )
}

function App() {
  const [token, setToken] = useState(sessionStorage.getItem('token') || '')
  return (
    <Dashboard
      key={token}
      token={token}
      onConnect={(value) => {
        if (value) sessionStorage.setItem('token', value)
        else sessionStorage.removeItem('token')
        setToken(value)
      }}
    />
  )
}

createRoot(document.getElementById('root')!).render(<App />)
