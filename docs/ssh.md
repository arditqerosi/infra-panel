# SSH Layer

SSH connections are handled via the `russh` library (async, pure Rust).

## Connection Types

### SshConnection (one-shot)

Used for single command execution. Opens a new channel per command.

```
SshConnection::connect_with_key(host, port, username, key) → SshConnection
SshConnection::connect_with_password(host, port, username, password) → SshConnection
connection.execute(command) → String
connection.test_connection() → String
```

Used by: `test_server_connection`, `discover_projects`, `trigger_deploy`, `execute_command` (fallback)

### SshSession (persistent shell)

Maintains a persistent shell channel for interactive command execution. Uses marker-based output extraction.

```
SshSession::connect_with_key(...) → SshSession
SshSession::connect_with_password(...) → SshSession
session.start_shell() → ()           # Opens PTY with "dumb" terminal
session.send_command(cmd) → String    # Wraps with markers, extracts output
session.execute(cmd) → String         # One-shot channel (same as SshConnection)
```

Used by: `connect_server`, `execute_command` (when session exists)

### PtySession (interactive terminal)

Full PTY terminal with xterm-256color. Raw byte I/O for interactive use.

```
session.start_pty_shell(cols, rows) → PtySession
pty.write(data) → ()      # Send keystrokes
pty.read(buf) → usize     # Read output (10ms timeout)
pty.resize(cols, rows)     # Window resize
```

Used by: `start_pty`, `write_pty`, `resize_pty`, `close_pty`

## Session Management

Two session managers stored as Tauri managed state:

- **SessionManager** — `Arc<Mutex<HashMap<String, SshSession>>>` — Persistent shell sessions keyed by server ID
- **PtySessionManager** — `Arc<Mutex<HashMap<String, PtySession>>>` — Interactive terminal sessions keyed by server ID

## Key Format Support

Supported private key formats (via `russh-keys`):
- OpenSSH format (including ed25519)
- PEM format (RSA, DSA, ECDSA)
- PKCS8 format
- Passphrase-protected keys (any format)

## Output Processing

- **ANSI stripping** — Removes escape codes and carriage returns from output
- **Marker extraction** — `send_command` wraps commands with `<<<CMD_START_7x9k>>>` and `<<<CMD_END_7x9k>>>` markers to extract clean output from shell sessions
- **Error handling** — `execute` checks exit status; non-zero returns error with output

## Server Key Verification

Currently accepts all server host keys (`check_server_key` returns `true`). No known_hosts verification.
