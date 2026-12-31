import { useState } from 'react'
import {
  ArrowLeft,
  Check,
  CircleCheck,
  ClipboardList,
  Cpu,
  Fingerprint,
  Plus,
  Radio,
  RefreshCw,
  Trash2,
} from 'lucide-react'
import { registry, type Device, type Environment, type Health, type Host, type Kind } from './model'

type Props = {
  devices: Device[]
  token: string
  changed: (select?: string) => Promise<void>
  close: () => void
}
type Sample = { host: Host; latency_ms: number }

export function statusLabel(status: Health['status']) {
  return status[0].toUpperCase() + status.slice(1)
}
export function lastSeen(time?: number | null) {
  if (!time) return 'Never seen'
  const secs = Math.max(0, Math.round(Date.now() / 1000) - time)
  return (
    'Last seen ' +
    (secs < 60
      ? 'just now'
      : secs < 3600
        ? `${Math.floor(secs / 60)} min ago`
        : secs < 86400
          ? `${Math.floor(secs / 3600)} hr ago`
          : new Date(time * 1000).toLocaleDateString())
  )
}
function Capabilities({ host }: { host: Host }) {
  const c = host.capabilities
  const labels = [
    c.metrics && 'Metrics',
    c.gpu && 'GPU',
    c.input && `Input · ${c.input}${c.input_unavailable ? ' · unavailable' : ''}`,
    c.actions.length > 0 && `${c.actions.length} actions`,
    ...c.power.map((p) => `Power · ${p}`),
    ...c.boots.map((b) => `Boot ${b}`),
    ...c.wake_broadcasts.map((ip) => `WoL · ${ip}`),
  ]
  return (
    <div className="capabilities">
      <div className="row">
        <Cpu size={15} />
        {host.environment} · {host.platform} · v{host.version}
      </div>
      <div className="chips">{labels.map((name, i) => name && <span key={i}>{name}</span>)}</div>
      <small>
        <Fingerprint size={14} />
        {host.agent_id}
      </small>
    </div>
  )
}
function Identity({
  name,
  kind,
  setName,
  setKind,
}: {
  name: string
  kind: Kind
  setName: (n: string) => void
  setKind: (k: Kind) => void
}) {
  return (
    <div className="fields">
      <label>
        Device name
        <input required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <label>
        Type
        <select value={kind} onChange={(e) => setKind(e.target.value as Kind)}>
          <option value="desktop">Desktop</option>
          <option value="laptop">Laptop</option>
          <option value="server">Server</option>
        </select>
      </label>
    </div>
  )
}

export function Registration({
  token,
  devices,
  changed,
  close,
  attach,
  replace,
  back,
}: Props & { attach?: Device; replace?: Environment; back?: () => void }) {
  const [url, setUrl] = useState(replace?.url ?? '')
  const [secret, setSecret] = useState('')
  const [sample, setSample] = useState<Sample>()
  const [name, setName] = useState('')
  const [kind, setKind] = useState<Kind>('desktop')
  const [target, setTarget] = useState(attach?.id ?? '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  async function submit() {
    setBusy(true)
    setError('')
    const connection = { url: url.trim(), token: secret.trim() }
    try {
      if (!sample) {
        const result = await registry<Sample>(token, '/test', 'POST', connection)
        if (replace && result.host.agent_id !== replace.agent_id)
          throw Error('This is a different installation. Add it as a new environment instead.')
        if (!replace && devices.some((d) => d.environments?.some((e) => e.agent_id === result.host.agent_id)))
          throw Error('This installation is already registered.')
        setSample(result)
        setName(result.host.name)
        setKind(result.host.kind)
      } else {
        const result = replace
          ? await registry<Device>(token, `/${target}/environments/${replace.agent_id}`, 'PUT', connection)
          : await registry<Device>(token, '', 'POST', {
              connection,
              agent_id: sample.host.agent_id,
              name: name.trim(),
              kind,
              device_id: target || null,
            })
        setSecret('')
        await changed(result.id)
        close()
      }
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <form
      className="management"
      onSubmit={(e) => {
        e.preventDefault()
        void submit()
      }}
    >
      {back && (
        <button type="button" className="link" onClick={back}>
          <ArrowLeft size={15} />
          Back to device
        </button>
      )}
      {!sample ? (
        <>
          <p>
            {replace
              ? 'Update the connection for ' + replace.environment + '.'
              : attach
                ? `Add another OS installation to ${attach.name}.`
                : 'Start Arelius on the other computer, then enter its private HTTPS address.'}
          </p>
          <label>
            Agent address
            <input
              type="url"
              inputMode="url"
              autoComplete="off"
              placeholder="https://legion.example.ts.net:7810"
              required
              disabled={busy}
              value={url}
              onChange={(e) => setUrl(e.target.value)}
            />
          </label>
          <label>
            Agent token
            <input
              type="password"
              autoComplete="new-password"
              placeholder="From the other agent’s arelius.toml"
              required
              disabled={busy}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
            />
          </label>
          <small>Use a unique token for each installation. Only enter it for a trusted agent address.</small>
        </>
      ) : (
        <>
          <div className="connected-box">
            <div className="row">
              <CircleCheck size={16} className="accent" />
              <b>{sample.host.name}</b>
              <small className="end">{sample.latency_ms} ms</small>
            </div>
            <small>{url}</small>
            <Capabilities host={sample.host} />
          </div>
          {!attach && devices.length > 1 && (
            <label>
              Register as
              <select value={target} onChange={(e) => setTarget(e.target.value)}>
                <option value="">New physical device</option>
                {devices
                  .filter((d) => d.id !== 'local')
                  .map((d) => (
                    <option key={d.id} value={d.id}>
                      Another OS on {d.name}
                    </option>
                  ))}
              </select>
            </label>
          )}
          {!target && <Identity {...{ name, kind, setKind, setName }} />}
          {target && !replace && (
            <small>
              Only group installations that boot on the same machine. Simultaneous connections will block
              commands.
            </small>
          )}
        </>
      )}
      {error && (
        <p role="alert" className="error">
          {error}
        </p>
      )}
      <div className="row">
        {sample && (
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              setSample(undefined)
              setError('')
            }}
          >
            Back
          </button>
        )}
        <button className="primary end" disabled={busy}>
          {sample ? <Check size={16} /> : <Radio size={16} />}
          {busy
            ? 'Connecting…'
            : !sample
              ? 'Test connection'
              : replace
                ? 'Update connection'
                : target
                  ? 'Add environment'
                  : 'Register device'}
        </button>
      </div>
    </form>
  )
}

export function Details(props: Props & { device: Device }) {
  const { device, devices, token, changed, close } = props
  const [name, setName] = useState(device.name)
  const [kind, setKind] = useState(device.kind)
  const [replace, setReplace] = useState<Environment | 'add'>()
  const [removing, setRemoving] = useState<Environment | 'device'>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [message, setMessage] = useState('')
  const [mac, setMac] = useState(device.wake?.mac || '')
  const [route, setRoute] = useState(device.wake ? `${device.wake.relay}/${device.wake.broadcast}` : '')
  const path = `/${device.id}`
  const readOnly = !token || device.id === 'local'
  const relays = devices
    .filter((d) => d.id !== device.id)
    .flatMap(
      (d) =>
        d.host?.capabilities.wake_broadcasts.map((ip) => ({
          value: `${d.id}/${ip}`,
          title: `${d.name} · ${ip}`,
        })) ?? [],
    )
  if (replace)
    return (
      <Registration
        {...props}
        attach={device}
        replace={replace === 'add' ? undefined : replace}
        back={() => setReplace(undefined)}
      />
    )
  async function act(action: 'save' | 'remove' | 'check') {
    setBusy(true)
    setError('')
    setMessage('')
    try {
      if (action === 'save') {
        const [relay, broadcast] = route.split('/')
        await registry(token, path, 'PUT', {
          name: name.trim(),
          kind,
          wake: route ? { relay, broadcast, mac: mac.trim() } : null,
        })
      } else if (action === 'check') {
        const next = await registry<Device & Health>(token, `${path}/check`)
        setMessage(`Checked just now · ${statusLabel(next.status)}`)
      } else {
        await registry(
          token,
          removing === 'device' ? path : `${path}/environments/${removing?.agent_id}`,
          'DELETE',
        )
      }
      await changed(action === 'remove' && removing === 'device' ? 'local' : undefined)
      if (action !== 'check') close()
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(false)
    }
  }
  const alert = error && (
    <p role="alert" className="error">
      {error}
    </p>
  )
  if (removing)
    return (
      <div className="management">
        <p>
          Remove <b>{removing === 'device' ? device.name : removing.environment}</b> and its saved credentials
          from this controller? The remote agent will keep running.
        </p>
        {alert}
        <div className="row">
          <button className="end" onClick={() => setRemoving(undefined)}>
            Cancel
          </button>
          <button className="danger" disabled={busy} onClick={() => act('remove')}>
            Confirm removal
          </button>
        </div>
      </div>
    )
  return (
    <div className="management">
      {device.host && <Capabilities host={device.host} />}
      {readOnly ? (
        <p>
          {token
            ? 'This is the local agent. Configure permissions and wake broadcasts in arelius.toml.'
            : 'Simulated device. Connect to an agent to manage real devices.'}
        </p>
      ) : (
        <>
          <small>Device ID · {device.id}</small>
          <div className="row">
            <b>Boot environments</b>
            <button className="link end" disabled={busy} onClick={() => act('check')}>
              <RefreshCw size={14} />
              Check now
            </button>
          </div>
          {message && <small role="status">{message}</small>}
          {device.environments?.map((e) => (
            <div key={e.agent_id} className="environment">
              <div className="row">
                <b>{e.environment}</b>
                <small className={`end ${e.status === 'online' ? 'accent' : 'amber'}`}>
                  {statusLabel(e.status)}
                </small>
              </div>
              <small>{e.url}</small>
              <small>
                <Fingerprint size={14} />
                {e.agent_id}
              </small>
              <small title={e.last_seen ? new Date(e.last_seen * 1000).toLocaleString() : undefined}>
                {lastSeen(e.last_seen)} {e.latency_ms !== null ? `· ${e.latency_ms} ms` : ''}
              </small>
              {e.detail && <small className="amber">{e.detail}</small>}
              <div className="row">
                <button className="link" onClick={() => setReplace(e)}>
                  Edit connection
                </button>
                {(device.environments?.length || 0) > 1 && (
                  <button className="link end" onClick={() => setRemoving(e)}>
                    Remove
                  </button>
                )}
              </div>
            </div>
          ))}
          <button onClick={() => setReplace('add')}>
            <Plus size={15} />
            Add boot environment
          </button>
          <Identity {...{ name, kind, setKind, setName }} />
          <label>
            Wake-on-LAN relay
            <select value={route} onChange={(e) => setRoute(e.target.value)}>
              <option value="">Disabled</option>
              {route && !relays.some((r) => r.value === route) && (
                <option value={route}>Saved relay unavailable · {route.split('/')[1]}</option>
              )}
              {relays.map((r) => (
                <option key={r.value} value={r.value}>
                  {r.title}
                </option>
              ))}
            </select>
          </label>
          {route ? (
            <label>
              Target MAC address
              <input placeholder="AA:BB:CC:DD:EE:FF" value={mac} onChange={(e) => setMac(e.target.value)} />
            </label>
          ) : (
            !relays.length && (
              <small>Set wake_broadcasts in the TOML of a node on the target LAN to enable a relay.</small>
            )
          )}
          {alert}
          <div className="row">
            <button className="link" onClick={() => setRemoving('device')}>
              <Trash2 size={15} />
              Remove device
            </button>
            <button
              className="primary end"
              disabled={busy || !name.trim() || (!!route && !mac.trim())}
              onClick={() => act('save')}
            >
              <ClipboardList size={15} />
              Save changes
            </button>
          </div>
        </>
      )}
    </div>
  )
}
