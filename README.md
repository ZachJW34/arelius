# Arelius

A Windows and Linux device controller with a Rust agent, CLI, and skinnable web interface. Each installation can operate independently, manage other agents and optionally relay Wake-on-LAN packets. Every node has its own SQLite registry. If one controller goes offline, you can still open another node's dashboard directly and use its registered connections.

![Basic skin with simulated devices](docs/basic.png)

## Run locally

Use a current stable Rust toolchain, Node.js 22.12+ and pnpm. On Windows, use the MSVC Rust toolchain with the Visual Studio C++ build tools and Windows SDK. Run these commands from the project root as your desktop user:

```sh
pnpm install --frozen-lockfile
pnpm build
cargo run -- init    # once per machine; refuses to overwrite an existing config
cargo run -- serve
```

Open [127.0.0.1:7810](http://127.0.0.1:7810). Try the **Demo mode** controls with simulated devices, or click **Connect agent** and paste the `token` value from `arelius.toml` without quotes. The browser keeps it in session storage. Disconnect to remove it. The server reads the configuration at startup; restart it after making changes.

`init` generates a config with two read-only actions and a random token. Linux uses mode `0600`. On Windows the file inherits its folder's permissions, so use a private folder under your user profile. Remote input, power operations and boot targets start disabled. `--config PATH` or `ARELIUS_CONFIG` selects another config. `serve --web PATH` selects a built UI directory (default `dist`). An agent without a UI directory still serves its API.

### Upgrading to v0.4

Rebuild the binary and web assets together, restart the agent and refresh the browser. v0.4 keeps API version 2, the v0.2/v0.3 configuration and the existing registry. Upgrade the controller for device actions, installation replacement and detailed probe results. Upgrade each peer to see its process start time and whether it's running as a service.

### Upgrading to v0.3

Rebuild the binary and web assets. v0.3 keeps API version 2, the v0.2 configuration and the existing registry. `serve` still works in the foreground. Startup registration is optional. Upgrade the controller too if you want the dashboard to explain when a peer's desktop is unavailable.

### Upgrading from before v0.2

Upgrade every agent and rebuild the web assets. Version 0.2 uses API version 2. Existing local settings still work. If you used `[[devices]]`, privately back up the file, remove those tables, then register each agent through **Add device**. There is no automatic TOML import. Give each OS installation a separate token. Refresh any open browser tabs.

On first `serve`, the binary creates `arelius.sqlite3` and `arelius.sqlite3.key` alongside `arelius.toml` (or the corresponding basename for a custom path). SQLite is bundled. The database holds the installation UUID, registered devices, environment addresses, encrypted peer tokens and last-seen timestamps. Peer tokens are encrypted with XChaCha20-Poly1305. The key is a separate random file, so anyone able to read **both files** can recover those tokens. Keep the directory private. On Linux the database and key must be owner-only.

Stop the agent before backing up or restoring all three files together. Keep them outside the web assets directory. Use a fresh registry for every installation: copying a database copies the installation's identity. Registry changes take effect immediately and are local to that controller. There is no synchronization or automatic failover.

### From a phone

Keep the loopback bind. For example, with Tailscale on both machines, run `tailscale serve --https=7810 http://127.0.0.1:7810` on the agent and open the private HTTPS URL it prints on the phone. Press Ctrl+C to stop sharing. Restrict access using your tailnet policy. Use the same approach on peers.

**Treat a token like access to the computer.** Every holder can use all enabled capabilities, manage registrations, and control registered peers through the controller. The agent serves plain HTTP; use loopback or an authenticated, encrypted tunnel. Keep tokens out of Git, URLs, logs and public services. To rotate a token, replace it with a fresh random secret, restart that agent, and use **Edit connection** on its controllers. Run as an unprivileged user.

## Start at boot

`arelius install` registers the current executable, config and UI by absolute path. Build with `cargo build --release --locked` and `pnpm build` first. Put the files in their permanent locations, stop any previous instance and disable any old logon task for `serve`. One installation per machine is supported. `uninstall` removes startup registrations and keeps the config, database, key, executable and web files.

The **service** starts before login. It owns the API, credentials, registry, metrics, configured actions and wake packets. Actions run as the service account, so check file permissions and use commands that can run without a GUI. The **desktop** process starts at graphical login. It only handles input, reads no configuration and opens no network port. Both use the same binary. The OS restarts failed processes and the helper reconnects after agent restarts.

### Windows

1. Put `arelius.exe` and `dist` together under `C:\Program Files\Arelius` with the default read/execute permissions. Keep writable data separate.
2. Use a private folder such as `$env:LOCALAPPDATA\Arelius` for **only** `arelius.toml`, `arelius.sqlite3` and `arelius.sqlite3.key`. For an existing installation, back up and transfer all three together while stopped, inheriting the private folder's permissions. For a new one, create the folder and run `arelius.exe --config PATH init` once. Enable `input = "sendinput"` at the top level if wanted.
3. Open PowerShell **as administrator under the same account that uses the desktop**. The installer selects this account's SID. Elevating with another person's credentials selects their desktop.

```powershell
Set-Location "$env:ProgramFiles\Arelius"
$config = "$env:LOCALAPPDATA\Arelius\arelius.toml"
.\arelius.exe --config $config install --web .\dist
.\arelius.exe service-status
.\arelius.exe --config $config status
```

`Arelius` runs as the virtual account `NT SERVICE\Arelius` in Session 0. Installation grants that account Modify access to the dedicated data directory and its inheriting files. The **Arelius Desktop** logon task runs with limited privileges. It checks the named pipe server's PID against the Service Control Manager; the local-only pipe permits the selected user. The agent and helper check the active physical console session dynamically. RDP, other users, locked desktops and secure desktops are excluded. Windows may still block input into elevated applications.

After changing the TOML, use `Restart-Service Arelius`. If input stays unavailable, check `service-status` for a running service in Session 0 and a second process in the session of `explorer.exe`. Sign in locally, unlock, or run `Start-ScheduledTask -TaskName 'Arelius Desktop'`. Check service startup failures in Event Viewer → Windows Logs → System, available port, file permissions and config. To remove, run `.\arelius.exe uninstall` as administrator. This also revokes the service account's directory grant.

### Linux with systemd

From your graphical account, use `sudo` only for registration and removal. These paths must be available before login:

```sh
sudo ./target/release/arelius --config "$PWD/arelius.toml" install --web "$PWD/dist"
./target/release/arelius service-status
./target/release/arelius status
```

`arelius.service` runs as the invoking user's numeric UID. `arelius-desktop.service` is a systemd user unit restricted to that UID and tied to `graphical-session.target`. The socket lives under `/run/arelius` (0700); both sides check peer credentials. The helper checks logind for an active, unlocked local Wayland or X11 session on `seat0`. A desktop that doesn't activate the target or report lock state correctly can affect availability. **Linux lock detection is advisory**: `uinput` itself can reach the lock screen. Use a trusted single-user machine. Service sessions can have different polkit permissions from a terminal.

Use `sudo systemctl restart arelius` after config edits. Check `journalctl -u arelius` and `journalctl --user -u arelius-desktop`. To remove, run `sudo ./target/release/arelius uninstall`.

### Verify without sending input

With input configured, open the dashboard from another device. Lock the machine and wait for a health refresh. **Remote input** should become unavailable while the agent stays online. Unlock and check it becomes available again. `status` exposes the configured backend in `capabilities.input` and adds `input_unavailable` when the helper is disconnected, locked or cannot open the backend. An omitted input setting disables the feature entirely.

## Configure a device

Put top-level fields **before** the first `[[actions]]` table, replacing existing values where applicable. For example, on Windows:

```toml
name = "Desktop"
kind = "desktop"
environment = "Windows 11"
power = []
input = "sendinput"             # omit to disable
```

On Linux:

```toml
name = "Legion Pro 7i"
kind = "laptop"                  # laptop, desktop or server
environment = "CachyOS"
power = ["suspend", "restart"]   # add "shutdown" if wanted
input = "uinput"                 # omit to disable
```

- **Metrics:** `sysinfo` samples CPU, RAM, system drive or root filesystem usage, uptime and available CPU temperature sensors every two seconds. NVML adds utilization, temperature and VRAM for the first supported NVIDIA GPU. The cards show storage in place of GPU metrics on machines without NVML. Graph history covers up to five minutes in the browser. Activity records this tab's commands in memory, up to 100 entries.
- **Power and boot switching:** Only Linux agents support these operations. `systemctl` must already permit the selected operation for the agent user. Arelius does not run `sudo` or install polkit rules. Boot entries independently authorize a reboot into a specific target. Windows agents reject nonempty `power` or `boots` settings. Either OS can control a Linux peer.

### Remote input

**Anyone with the token can send input to the active desktop.** Use this only on a trusted, single-user machine. Omit `input` and restart to disable it.

**Windows:** Uncomment `input = "sendinput"` in `arelius.toml` and restart the [installed service](#windows) or run `serve` in a normal terminal on the logged-in desktop. Win32 `SendInput` provides relative mouse movement, both clicks, vertical scrolling, named keys, media controls and Unicode text. Windows pointer speed and acceleration affect movement. Games and apps using raw input may ignore synthetic events. The Session 0 service delegates input to the interactive helper.

**Linux (Wayland or X11):** Set `input = "uinput"` if your desktop user can read and write `/dev/uinput`. Restart the agent. In service mode the desktop helper creates the virtual devices. Foreground `serve` creates them directly and can send input at the lock screen. Typing uses printable ASCII and US keyboard positions; the active layout, Caps Lock and held modifiers affect the result.

To test, focus a blank document in a text editor on the target. Open **Remote input** from a second device. Drag to move, tap to click and drag along the right edge to scroll. Send `Hello!` and try the arrow keys and Backspace. On Windows, try `café 🐈` as well. Text goes to the focused application.

Other Linux backends:

- `input = "xdotool"`: install `/usr/bin/xdotool` and run the agent in the X11 graphical session.
- `input = "ydotool"`: use a recent `/usr/bin/ydotool` with wheel support and a running `ydotoold`. Keep its socket private and set `YDOTOOL_SOCKET` in the agent environment if needed.

### Actions

Append a table for each command. The controller only sends the action ID. The agent launches the configured executable directly with fixed arguments. The Windows examples generated by `init` explicitly invoke Windows PowerShell with `-NoProfile -NonInteractive`. For Windows paths, TOML literal strings such as `'C:\Windows\System32\whoami.exe'` preserve backslashes.

```toml
[[actions]]
id = "jellyfin-status"
name = "Check Jellyfin"
program = "/usr/bin/systemctl"
args = ["is-active", "jellyfin"]
```

Use an absolute executable path. Commands have a 30-second timeout and return up to 16 KiB per output stream on completion. On timeout Linux terminates the process group; on Windows child processes spawned by the command may continue. For long jobs, configure an action to start a user service. Review the command and its output for sensitive data before enabling it.

### Boot environments

On Linux systems with compatible boot loaders, inspect `bootctl list` and append a target with its exact entry ID. For example, if Windows Boot Manager appears as `auto-windows`:

```toml
[[boots]]
environment = "Windows 11"
entry = "auto-windows"
```

Selecting it requests a one-time `systemctl --boot-loader-entry=auto-windows reboot`. Save your work first. A successful request doesn't verify the next boot. The device appears offline until an agent starts in the new environment.

### Register devices and boot environments

1. Run `init` and `serve` on the other machine. Set up its private HTTPS address, for example with Tailscale Serve.
2. Connect to the dashboard of the node that will manage it. Select **Add device**, enter the other machine's HTTPS origin (for example `https://legion.example.ts.net:7810`) and its token, then **Test connection**. Verify the reported identity and capabilities before registering. Only enter credentials for a trusted address.
3. Choose a name and type, then **Register device**. This creates a physical device UUID on this controller. Each agent installation has its own stable UUID. Changing a name or endpoint preserves those IDs.
4. For dual boot, start the other installation, then choose the original device → **Device details** → **Add boot environment**. Register the second agent with its own token. Boot switching still requires an explicitly configured boot entry on the running agent.
5. Open **Devices** on a phone, then tap **⋮** beside any registered device, even while it's offline. Choose **Rename**, **Edit connection**, **Replace installation**, **Diagnostics** or **Remove device**. **Device details** also lets you change type, configure wake and manage individual boot environments. The local controller and demo devices are read-only here.

Use **Edit connection** for a new address or token. Enter the token again and verify the same installation UUID. After reinstalling with a new registry, use **Replace installation** instead. Select the environment, test the new credentials, compare the old and new UUIDs and confirm. The controller verifies the new ID again before updating that connection. The device ID, name, type, wake settings and other environments stay intact. Removing or replacing a registration only changes this controller's saved data. It does not revoke credentials on the previous agent.

Peer connections require HTTPS to a private LAN, Tailscale or loopback address. For local testing, HTTP is allowed on literal loopback IPs such as `http://127.0.0.1:7811`. Each installation has one origin. The controller declines redirects and never sends saved credentials to the browser.

### Troubleshoot a connection

Open **Diagnostics** to see each environment's last check, latency, last contact, consecutive failures and HTTP errors. Healthy installations are checked every two seconds. Failed probes back off to 30 seconds; **Check now** retries immediately. Last seen is checkpointed every 30 seconds and on connectivity changes. The controller keeps the last reported process information in memory. After restarting, it waits for live responses before enabling commands.

- **HTTP 401 or 403:** Check the agent token and proxy access rules. Use **Edit connection** for a rotated token.
- **HTTP 502 or 504:** Check the proxy's destination against `bind` in `arelius.toml`. For example, a proxy targeting `127.0.0.1:7810` cannot reach an agent listening on `7811`. Verify the listener on the target. An unauthenticated GET to `/api/agent` should return 401.
- **Connection refused:** Check the port and that the agent is running. Expand **Service checks and restart** for local commands. Compare the start time after restarting. Remote input may be unavailable even when the agent is healthy.
- **Timeout:** Check power, network access and the firewall. A timeout alone cannot distinguish sleep from a disconnected machine or blocked traffic.

| State | Meaning |
|---|---|
| Unknown | Waiting for a check |
| Online | Authenticated agent responded |
| Degraded | Slow response or first connection loss; failed probes immediately disable commands |
| Offline | Unreachable or stale |
| Unauthorized | Agent rejected the token |
| Incompatible | Invalid response or unsupported API version |
| Conflict | Unexpected agent UUID or multiple active installations on the same device |

The controller blocks commands during a conflict. Check the addresses and separate any incorrectly grouped installations. Capabilities reflect the agent's configuration and detected metrics. Every operation is still checked by the target agent.

### Wake-on-LAN

On a node on the target's LAN, enable the subnet's broadcast address in the **top-level** TOML and restart that node. For example:

```toml
wake_broadcasts = ["192.168.1.255"]
```

Register the target while online. In its **Device details**, choose the local controller or a registered online relay and broadcast address, then enter the target NIC's MAC (for example `AA:BB:CC:DD:EE:FF`). When the target is offline and the relay is available, **Wake device** requests a UDP magic packet on port 9. The relay enforces its own broadcast allowlist. Anyone holding the relay token can request a wake packet for any MAC on those broadcasts. Firmware and NIC support are required. Wake and boot switching are separate operations.

## CLI

The CLI contacts the running controller using its config. `local` names the controller machine. `status` lists device UUIDs, health, metrics and capabilities. Substitute a physical device UUID from `status` for `DEVICE_ID`.

```sh
cargo run -- status
cargo run -- run local uptime
cargo run -- check DEVICE_ID
cargo run -- wake DEVICE_ID
cargo run -- power DEVICE_ID suspend --yes
cargo run -- boot DEVICE_ID "Windows 11" --yes
```

## Skins

Use the palette menu to switch between **Basic** and **Cybermon**. Selection is stored locally. To add a skin, create `web/skins/Amber.css` and scope the styles to its filename:

```css
.app[data-skin='Amber'] {
  --accent: #ffbf60;
  --art-bg: #2a1b0e;
  --ink: #241404;
  --radius: 4px;
  font-family: var(--mono);
}
```

Rebuild with `pnpm build`. Vite discovers the CSS files automatically. See [the default variables](web/style.css) and [Cybermon](web/skins/Cybermon.css) for the full example.

![Cybermon skin with simulated devices](docs/cybermon.png)

## Development

`pnpm dev` starts Vite with an API proxy to `127.0.0.1:7810`. Keep the development server private. `cargo test`, `cargo clippy --all-targets -- -D warnings`, and `pnpm build` check the agent and UI.

### Windows interactive development

The optional [Windows development script](scripts/windows-dev.ps1) runs a separate foreground agent through an on-demand, limited `Arelius Dev` scheduled task. This lets a non-interactive shell start it in the signed-in user's desktop. The task uses `%LOCALAPPDATA%\Arelius-Rex-Dev\arelius.toml` with a unique token and `bind = "127.0.0.1:7811"`. Initialize this config separately with `--config PATH init` and edit the bind before starting. Enable `sendinput` only on a trusted desktop.

From a regular PowerShell window in the checkout, with the Rust toolchain, Node and pnpm available:

```powershell
$tools = "$env:LOCALAPPDATA\Arelius-Setup"
New-Item -ItemType Directory -Force $tools | Out-Null
Copy-Item .\scripts\windows-*.ps1 $tools
$dev = "$tools\windows-dev.ps1"
& $dev setup -Checkout $PWD.Path
& $dev build -Checkout $PWD.Path
& $dev start -Checkout $PWD.Path
```

Use the same `-Checkout` argument for `status`, `logs`, `test`, `stop`, `restart` and subsequent builds. `build` restarts a running dev agent after compilation. `update` first fast-forwards a clean checkout. The task requires an interactive login and stops at sign-out. To remove it, run `stop`, then `Unregister-ScheduledTask -TaskName 'Arelius Dev'`.

For an existing foreground installation on 7810, [windows-install.ps1](scripts/windows-install.ps1) offers a one-time migration to the [Windows service](#windows). `deploy` stages release assets under `target\release`. Review the checkout and staged build before running the installer as administrator under the desktop account, using `-Checkout` as above. `-Check` runs preflight only. The initial migration stops the matching foreground listener, copies all three data files to `%LOCALAPPDATA%\Arelius`, preserves the originals as a private backup and grants the account start/stop access to the Arelius service. Use `service-status`, `service-restart` or `helper-start` from the development script. Future binary updates require explicit local administrator approval with `windows-install.ps1 -Upgrade`. Never run the backup registry as a second live installation.

For upgrades, use the updated installer from `main`. The script in the original `v0.4.0` tag can try to replace the executable while the desktop helper is still exiting. The updated script waits for both processes, keeps the previous binary and UI under `Program Files\Arelius\previous-<id>` and attempts to restore the service if replacement fails. After verifying the upgrade, you can remove older `previous-*` directories.

### Implementation notes

The shared agent handles authorization of configured operations and input validation. [Platform modules](src/platform) supply local input devices, config defaults, disk selection and power commands. Only the target OS's implementation and dependencies are compiled. Both builds understand all backend names in peer responses. Tests exercise generated input events without sending them to the desktop.

The web controller polls authenticated Axum endpoints. `GET /api/devices` returns the fleet; `POST /api/devices/{id}` dispatches a typed request. `GET` and `POST /api/agent` operate only on the receiving machine, so peer requests never recurse. `POST /api/registry/test` checks credentials and `POST /api/registry` registers a verified installation. `PUT` and `DELETE` on `/api/registry/{id}` manage a device, and `/api/registry/{id}/environments/{agent}` manages an individual connection. `POST /api/registry/{id}/check` triggers a health check. See [the routes](src/server.rs) and [command types](src/agent.rs).

`POST /api/registry/{id}/environments/{agent}/replace` takes `{ "connection": { "url": "...", "token": "..." }, "agent_id": "..." }`. The path identifies the old installation and the body pins the new UUID returned by the connection test. The normal connection `PUT` always requires the original UUID.

## License

You may use Arelius under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your option.
