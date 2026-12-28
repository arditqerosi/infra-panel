# SSH Layer

SSH connections are handled via the `russh` library (async, pure Rust).

## Connection Types

### SshConnection (one-shot)

Used for single command execution. Opens a new channel per command.

```
server::service::ssh_connect(server) → SshConnection
connection.execute(command) → String
connection.test_connection() → String
```

Used by: `test_server_connection`, `discover_projects`, `trigger_deploy`, `execute_command` (when no session exists)

### SshSession (persistent shell)

Maintains a persistent shell channel for interactive command execution. Uses marker-based output extraction.

```
server::service::ssh_session(server) → SshSession
server::service::ssh_session_long_lived(server) → SshSession   # Keepalives, for tunnels and terminals
session.start_shell() → ()           # Opens PTY with "dumb" terminal
session.send_command(cmd) → String    # Wraps with markers, extracts output
session.execute(cmd) → String         # One-shot channel (same as SshConnection)
```

Used by: `connect_server`, `execute_command` (when session exists)

`execute_command` never sends a command a second time: when the session fails after sending, the command may have run.

### Jump servers

A server with a `jump_server_id` is reached through that server: `SshSession::connect` opens a forwarded connection on the jump server's session and signs in inside it. Jump servers can be chained (4 at most). A host key behind a jump server is remembered as `host@jumphost:port`, because private addresses repeat between networks.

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

Trust on first use, in `ssh/known_hosts.rs`: the app saves the fingerprint of a server's key in `known_hosts` in the app data directory when it first connects, and refuses a different key later. Removing a server from the app forgets its key. Nobody checks the key of the very first connection, so make that one from a network you trust.
