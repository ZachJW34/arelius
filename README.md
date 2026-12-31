# Arelius

A Windows and Linux device controller with a Rust agent, CLI, and skinnable web interface. Run it on one computer or use an always-on machine to monitor several agents and send Wake-on-LAN packets from your LAN.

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

### From a phone

Keep the loopback bind. For example, with Tailscale on both machines, run `tailscale serve --https=7810 http://127.0.0.1:7810` on the agent and open the private HTTPS URL it prints on the phone. Press Ctrl+C to stop sharing. Restrict access using your tailnet policy. Use the same approach on peers.

**Treat a token like access to the computer.** Every holder can use all enabled capabilities, including the controller's peers. This MVP has one operator role. The agent serves plain HTTP; use loopback or an authenticated, encrypted tunnel. Keep tokens out of Git, URLs, logs and public services. To rotate a token, replace it with a fresh random secret, update any controllers and restart the affected agents. Run as an unprivileged user.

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

**Windows:** Uncomment `input = "sendinput"` in `arelius.toml` and restart Arelius in a normal terminal on the logged-in desktop. Win32 `SendInput` provides relative mouse movement, both clicks, vertical scrolling, named keys, media controls and Unicode text. Windows pointer speed and acceleration affect movement. Elevated apps, UAC prompts and locked desktops can block input. Games and apps using raw input may ignore synthetic events. Run as a standard user in the interactive session; a Windows service runs in a separate session.

**Linux (Wayland or X11):** Set `input = "uinput"` if your desktop user can read and write `/dev/uinput`. Restart the agent to create a virtual mouse and keyboard for the lifetime of the server. No helper daemon is needed. These devices can also send input at the lock screen. Typing uses printable ASCII and US keyboard positions; the active layout, Caps Lock and held modifiers affect the result.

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

### Peers and Wake-on-LAN

Run `init` and `serve` on the other machine. Append this to the controller's config using the other machine's token, private HTTPS origin and optional LAN addresses. **Add device** in the UI helps generate the block.

```toml
[[devices]]
id = "legion"
name = "Legion Pro 7i"
kind = "laptop"
urls = ["https://legion.example.ts.net"]
token = "REPLACE_WITH_THE_OTHER_MACHINE_TOKEN"
mac = "AA:BB:CC:DD:EE:FF"
broadcast = "192.168.1.255"
```

Use a different token for each physical device. For multiple installations on a single computer, share that device's token across its installations and list their origins in `urls`. The controller checks them concurrently and uses the first responding agent. Configure each installation's own `environment`, actions and supported capabilities. Only one installation should be running at a time. The browser never receives peer tokens. Update older Linux controllers before adding a Windows peer with `sendinput` enabled so they recognize its backend.

Wake sends a UDP magic packet to port 9 from the controller. The target needs firmware and NIC support, and the controller must be able to broadcast on its LAN. Without a `broadcast` field the default is `255.255.255.255`. Wake and selecting a boot entry are separate operations.

## CLI

The CLI contacts the running controller using its config. `local` names the controller machine. `status` lists peer IDs, current metrics, boot targets and actions.

```sh
cargo run -- status
cargo run -- run local uptime
cargo run -- wake legion
cargo run -- power legion suspend --yes
cargo run -- boot legion "Windows 11" --yes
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

The shared agent handles authorization of configured operations and input validation. [Platform modules](src/platform) supply local input devices, config defaults, disk selection and power commands. Only the target OS's implementation and dependencies are compiled. Both builds understand all backend names in peer responses. Tests exercise generated input events without sending them to the desktop.

The web controller polls authenticated Axum endpoints. `GET /api/devices` returns the fleet; `POST /api/devices/{id}` dispatches a typed request. `GET` and `POST /api/agent` operate only on the receiving machine, so peer requests never recurse. See [the request types](src/agent.rs) for the payloads.

## License

You may use Arelius under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your option.
