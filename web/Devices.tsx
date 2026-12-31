import { useState } from 'react'
import {
  ArrowLeft,
  Check,
  CircleCheck,
  Cable,
  ClipboardList,
  Cpu,
  Fingerprint,
  Pencil,
  Plus,
  Radio,
  RefreshCw,
  Replace,
  Settings2,
  Stethoscope,
  Trash2,
} from 'lucide-react'
import {
  registry,
  type Device,
  type Environment,
  type Health,
  type Host,
  type Kind,
  type Runtime,
} from './model'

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
  existing,
  replace = false,
  back,
}: Props & { attach?: Device; existing?: Environment; replace?: boolean; back?: () => void }) {
  const [url, setUrl] = useState(existing?.url ?? '')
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
        if (existing && !replace && result.host.agent_id !== existing.agent_id)
          throw Error('Different installation. Verify the address or choose Replace installation.')
        if (replace && result.host.agent_id === existing?.agent_id)
          throw Error('Same installation. Choose Edit connection to update its address or token.')
        if (
          (!existing || replace) &&
          devices.some((d) => d.environments?.some((e) => e.agent_id === result.host.agent_id))
        )
          throw Error('This installation is already registered.')
        setSample(result)
        setName(result.host.name)
        setKind(result.host.kind)
      } else {
        const verified = { connection, agent_id: sample.host.agent_id }
        let result: Device
        if (existing) {
          const path = `/${target}/environments/${existing.agent_id}`
          result = replace
            ? await registry<Device>(token, `${path}/replace`, 'POST', verified)
            : await registry<Device>(token, path, 'PUT', connection)
        } else {
          result = await registry<Device>(token, '', 'POST', {
            ...verified,
            name: name.trim(),
            kind,
            device_id: target || null,
          })
        }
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
  function submitLabel() {
    if (busy) return 'Connecting…'
    if (!sample) return 'Test connection'
    if (replace) return 'Confirm replacement'
    if (existing) return 'Update connection'
    return target ? 'Add environment' : 'Register device'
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
        <button type="button" className="link" disabled={busy} onClick={back}>
          <ArrowLeft size={15} />
          Back to device
        </button>
      )}
      {!sample ? (
        <>
          <p>
            {existing
              ? replace
                ? `Replace ${existing.environment} after a reinstall. The device name, type, wake settings and other environments will stay the same.`
                : 'Update the connection for ' + existing.environment + '.'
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
          {replace && existing && (
            <div className="environment">
              <b>Replace {existing.environment}?</b>
              <small>{existing.url}</small>
              <small>
                <Fingerprint size={14} />
                {existing.agent_id}
              </small>
              <p>Verify the new installation below. This controller will forget the previous credentials.</p>
            </div>
          )}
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
          {target && !existing && (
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
          {submitLabel()}
        </button>
      </div>
    </form>
  )
}

function RuntimeInfo({
  runtime,
  platform,
  live,
}: {
  runtime?: Runtime | null
  platform?: string
  live: boolean
}) {
  return (
    <>
      {runtime && (
        <small>
          {live ? 'Running' : 'Last reported'} · {runtime.service ? 'System service' : 'Foreground agent'}
          {' · Started '}
          {new Date(runtime.started_at * 1000).toLocaleString()}
        </small>
      )}
      <details>
        <summary>Service checks and restart</summary>
        {runtime?.service === false ? (
          <p>
            For a foreground agent, check its terminal for errors. Stop it there and run{' '}
            <code>arelius serve</code> again with the same config.
          </p>
        ) : (
          <>
            <p>
              Run <code>arelius service-status</code> on the target to check the service and desktop helper.
              For an installed service:
            </p>
            {platform !== 'linux' && (
              <p>
                Windows: check Event Viewer → System. In administrator PowerShell, run{' '}
                <code>Restart-Service Arelius</code>.
              </p>
            )}
            {platform !== 'windows' && (
              <p>
                Linux: check <code>journalctl -u arelius</code>, then run{' '}
                <code>sudo systemctl restart arelius</code>.
              </p>
            )}
            {!runtime && (
              <p>
                For a foreground agent, check the terminal and restart <code>arelius serve</code> with the
                same config.
              </p>
            )}
          </>
        )}
        <p>
          Check again after restarting. Verify the agent start time and confirm the proxy points to the
          configured port.
        </p>
      </details>
    </>
  )
}

type Page = 'actions' | 'details' | 'diagnostics' | 'rename' | 'edit' | 'replace'

export function Details(
  props: Props & { device: Device; initialPage: 'actions' | 'details' | 'diagnostics' },
) {
  const { device, devices, token, changed, close } = props
  const [page, setPage] = useState<Page>(props.initialPage)
  const [name, setName] = useState(device.name)
  const [kind, setKind] = useState(device.kind)
  const [connection, setConnection] = useState<{ existing?: Environment; replace?: boolean }>()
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
  const environments = device.environments ?? []
  function choose(action: 'edit' | 'replace') {
    if (environments.length === 1) setConnection({ existing: environments[0], replace: action === 'replace' })
    else setPage(action)
  }
  if (connection)
    return <Registration {...props} attach={device} {...connection} back={() => setConnection(undefined)} />
  async function act(action: 'save' | 'remove' | 'check') {
    setBusy(true)
    setError('')
    setMessage('')
    try {
      if (action === 'save') {
        const [relay, broadcast] = route.split('/')
        await registry(token, path, 'PUT', {
          name: name.trim(),
          kind: page === 'rename' ? device.kind : kind,
          wake: page === 'rename' ? device.wake : route ? { relay, broadcast, mac: mac.trim() } : null,
        })
      } else if (action === 'check') {
        await registry(token, `${path}/check`)
        setMessage(`Manual check completed at ${new Date().toLocaleTimeString()}`)
      } else {
        await registry(
          token,
          removing === 'device' ? path : `${path}/environments/${removing?.agent_id}`,
          'DELETE',
        )
      }
      await changed()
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
  const back = (
    <button
      className="link"
      disabled={busy}
      onClick={() => {
        setPage('actions')
        setError('')
        setMessage('')
      }}
    >
      <ArrowLeft size={15} /> Device actions
    </button>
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
          <button
            className="end"
            disabled={busy}
            onClick={() => {
              setRemoving(undefined)
              setError('')
            }}
          >
            Cancel
          </button>
          <button className="danger" disabled={busy} onClick={() => act('remove')}>
            Confirm removal
          </button>
        </div>
      </div>
    )
  if (page === 'actions')
    return (
      <div className="management device-actions">
        <button onClick={() => setPage('details')}>
          <Settings2 size={17} />
          Device details
        </button>
        <button onClick={() => setPage('diagnostics')}>
          <Stethoscope size={17} />
          Diagnostics
        </button>
        {!readOnly && (
          <>
            <button onClick={() => setPage('rename')}>
              <Pencil size={17} />
              Rename
            </button>
            <button onClick={() => choose('edit')}>
              <Cable size={17} />
              Edit connection
            </button>
            <button onClick={() => choose('replace')}>
              <Replace size={17} />
              Replace installation
            </button>
            <button className="danger" onClick={() => setRemoving('device')}>
              <Trash2 size={17} />
              Remove device
            </button>
          </>
        )}
      </div>
    )
  if (page === 'edit' || page === 'replace')
    return (
      <div className="management">
        {back}
        <b>{page === 'edit' ? 'Edit connection' : 'Replace installation'} · Choose an environment</b>
        {environments.map((e) => (
          <button
            className="environment"
            key={e.agent_id}
            onClick={() => setConnection({ existing: e, replace: page === 'replace' })}
          >
            <b>{e.environment}</b>
            <small>{e.url}</small>
            <small>{e.agent_id}</small>
          </button>
        ))}
      </div>
    )
  if (page === 'rename')
    return (
      <form
        className="management"
        onSubmit={(event) => {
          event.preventDefault()
          void act('save')
        }}
      >
        <label>
          Device name
          <input required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        {alert}
        <div className="row">
          <button
            type="button"
            className="end"
            disabled={busy}
            onClick={() => {
              setName(device.name)
              setError('')
              setPage('actions')
            }}
          >
            Cancel
          </button>
          <button className="primary" disabled={busy || !name.trim()}>
            Rename
          </button>
        </div>
      </form>
    )
  const diagnostics = page === 'diagnostics'
  const host = device.host
  return (
    <div className="management">
      {back}
      {diagnostics ? (
        <>
          <b>
            Diagnostics · {device.health ? statusLabel(device.health.status) : host ? 'Online' : 'Offline'}
          </b>
          {device.health?.status === 'conflict' && (
            <p className="amber">
              Commands are blocked. Verify each installation’s ID and make sure only one boot environment is
              online.
            </p>
          )}
          {host && (
            <div className="environment">
              <b>
                {host.environment} · Arelius v{host.version}
              </b>
              <small>
                Remote input ·{' '}
                {host.capabilities.input ? (host.capabilities.input_unavailable ?? 'Available') : 'Disabled'}
              </small>
              {device.id === 'local' && <RuntimeInfo runtime={host.runtime} platform={host.platform} live />}
            </div>
          )}
        </>
      ) : (
        host && <Capabilities host={host} />
      )}
      {readOnly ? (
        <p>
          {token
            ? 'This is the local agent. Configure permissions and wake broadcasts in arelius.toml.'
            : 'Simulated device. Connect to an agent to manage real devices.'}
        </p>
      ) : (
        <>
          {!diagnostics && <small>Device ID · {device.id}</small>}
          <div className="row">
            <b>Boot environments</b>
            <button className="link end" disabled={busy} onClick={() => act('check')}>
              <RefreshCw size={14} />
              Check now
            </button>
          </div>
          {message && <small role="status">{message}</small>}
          {diagnostics && alert}
          {environments.map((e) => (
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
              {diagnostics && e.checked_at && (
                <small>
                  Checked {new Date(e.checked_at * 1000).toLocaleTimeString()}{' '}
                  {e.failures ? `· ${e.failures} consecutive failure${e.failures === 1 ? '' : 's'}` : ''}
                </small>
              )}
              {e.detail && (
                <small className="amber">
                  {e.http_status && `HTTP ${e.http_status} · `}
                  {e.detail}
                </small>
              )}
              {diagnostics && (
                <RuntimeInfo
                  runtime={e.last_runtime}
                  platform={e.platform ?? undefined}
                  live={e.latency_ms != null}
                />
              )}
              <div className="row">
                <button className="link" disabled={busy} onClick={() => setConnection({ existing: e })}>
                  Edit connection
                </button>
                {diagnostics ? (
                  <button
                    className="link end"
                    disabled={busy}
                    onClick={() => setConnection({ existing: e, replace: true })}
                  >
                    Replace installation
                  </button>
                ) : (
                  environments.length > 1 && (
                    <button className="link end" disabled={busy} onClick={() => setRemoving(e)}>
                      Remove
                    </button>
                  )
                )}
              </div>
            </div>
          ))}
          {!diagnostics && (
            <>
              <button disabled={busy} onClick={() => setConnection({})}>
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
                  <input
                    placeholder="AA:BB:CC:DD:EE:FF"
                    value={mac}
                    onChange={(e) => setMac(e.target.value)}
                  />
                </label>
              ) : (
                !relays.length && (
                  <small>
                    Set wake_broadcasts in the TOML of a node on the target LAN to enable a relay.
                  </small>
                )
              )}
              {alert}
              <div className="row">
                <button className="link" disabled={busy} onClick={() => setRemoving('device')}>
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
        </>
      )}
    </div>
  )
}
