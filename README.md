# Open5250

Open5250 is a desktop TN5250 terminal written in Rust. It implements a subset of the 5250 data stream, including block-mode input, field attributes, function keys and screen updates. The current interface is in German.

**Use TLS when connecting directly to a remote host.** Plain TCP does not protect terminal input, including credentials. Read [SECURITY.md](SECURITY.md) before connecting.

## Try it locally

Install stable Rust with Cargo and a native linker. On Linux, use a graphical desktop with X11 or Wayland. A typical Debian or Ubuntu build environment needs build-essential, pkg-config, libxkbcommon-dev, libwayland-dev, libx11-dev and libssl-dev.

```sh
git clone https://github.com/Trilogic-GmbH/Open5250.git
cd Open5250
cargo run --locked -p open5250 -- --test-pattern
```

The test pattern runs without a server. Run without arguments for the connection dialog or connect to a local service directly.

```sh
cargo build --release --locked -p open5250
./target/release/open5250 --host 127.0.0.1 --port 2323 --auto-connect
```

On Windows the executable is `target\release\open5250.exe`. The client does not include a host application. Use `--help` for all startup options.

## TLS connections

In the connection dialog choose **TLS (mit Zertifikatsprüfung)** for **Transport** and enter the server's TLS port (normally 992 on IBM i). Or run:

```sh
open5250 --host ibmi.example.com --port 992 --tls --auto-connect
```

To persist the choice in an existing configuration, set `tls = true` in the `[connection]` section and specify the TLS port. Open5250 uses the platform trust store and checks the certificate against the host you enter. For an internal CA, have your administrator install its root in the platform trust store. TLS is direct, starts before Telnet, and never falls back to plaintext on an error. Existing configurations without the setting still use their previous plain TCP behavior; use plain TCP only through a trusted local endpoint or independently protected tunnel.

## Terminal

- Choose `--terminal-type IBM-3179-2` for 80×24 or `IBM-3477-FC` for 132×27. Choose `--codepage 273` (German, default) or `37` (US).
- Use Tab and Shift+Tab between fields, Enter to submit and F1–F12 for host actions. Ctrl+C copies the selection or screen. Ctrl+V pastes into input fields.
- Input fields must fit on one row. Host-specific commands and device profiles may require additional support. Compatibility with every IBM i system has not been verified.

## Configuration

The first launch writes `open5250.toml` in `~/.config/open5250` or `%APPDATA%\Open5250`. Set `OPEN5250_CONFIG_DIR` to relocate settings and logs or use `--config PATH` for a specific settings file. The default endpoint is localhost on port 2323.

Use **Hostprofil** in the connection dialog to switch between saved hosts, or choose **Ohne Profil / Neu** and enter a name to create one. **Profil speichern** stores the form settings without connecting; when a saved profile is selected, editing and saving updates it (including its name). **Profil löschen** removes the selected profile. Profiles store endpoints and terminal settings, not credentials. The last connected endpoint remains available as before. The client distinguishes connecting, verified TLS, unencrypted, disconnected, and failed connections.

Afterglow is an optional extension for hosts that provide document previews and screen references. It is disabled by default. To enable it with a trusted host, edit the existing section and reconnect.

```toml
[afterglow]
enabled = true
```

Use Alt+P for the panel. When negotiated, F2 can request a document using the reference or field under the cursor. PDF, PNG, JPEG and WebP previews are rendered locally.

## Development and licenses

The workspace contains the [desktop client](crates/client), [TN5250 protocol helpers](crates/proto5250) and [Afterglow](crates/afterglow). See [CONTRIBUTING.md](CONTRIBUTING.md) for tests and packaging.

Open5250 and proto5250 use the [MIT license](LICENSE). Afterglow is available under MIT or [Apache-2.0](crates/afterglow/LICENSE-APACHE). The bundled IBM Plex Mono fonts use the [SIL Open Font License 1.1](crates/client/assets/fonts/OFL-IBM-Plex.txt). Open5250 is an independent project with no IBM endorsement.
