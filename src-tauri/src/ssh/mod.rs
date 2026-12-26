use anyhow::{anyhow, Result};
use async_trait::async_trait;
use russh::client;
use russh::keys::key::PrivateKeyWithHashAlg;
use russh::{Channel, ChannelMsg};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub mod known_hosts;

const START_MARKER: &str = "<<<CMD_START_7x9k>>>";
const END_MARKER: &str = "<<<CMD_END_7x9k>>>";

fn strip_ansi_codes(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&next) = chars.peek() {
                    chars.next();
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c == '\r' {
            // skip
        } else {
            result.push(c);
        }
    }

    result
}

fn extract_between_markers(output: &str) -> String {
    if let Some(start_idx) = output.find(START_MARKER) {
        let after_start = &output[start_idx + START_MARKER.len()..];
        if let Some(end_idx) = after_start.find(END_MARKER) {
            return after_start[..end_idx].trim().to_string();
        }
    }
    strip_ansi_codes(output).trim().to_string()
}

struct SshHandler {
    host: String,
    port: u16,
}

#[async_trait]
impl client::Handler for SshHandler {
    // anyhow, so a refused host key reaches the screen with its explanation.
    type Error = anyhow::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &ssh_key::PublicKey,
    ) -> std::result::Result<bool, Self::Error> {
        known_hosts::check(&self.host, self.port, server_public_key).map_err(|e| anyhow!(e))?;
        Ok(true)
    }
}

pub struct PtySession {
    channel: Channel<client::Msg>,
}

impl PtySession {
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.channel.data(data).await?;
        Ok(())
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let msg = tokio::time::timeout(
            Duration::from_millis(10),
            self.channel.wait(),
        )
        .await;

        match msg {
            Ok(Some(ChannelMsg::Data { ref data })) => {
                let len = data.len().min(buf.len());
                buf[..len].copy_from_slice(&data[..len]);
                Ok(len)
            }
            Ok(Some(_)) => Ok(0),
            Ok(None) => Err(anyhow!("Channel closed")),
            Err(_) => Ok(0),
        }
    }

    pub async fn resize(&mut self, cols: u32, rows: u32) -> Result<()> {
        self.channel
            .window_change(cols, rows, 0, 0)
            .await?;
        Ok(())
    }
}

pub struct CommandOutput {
    pub status: u32,
    pub stdout: String,
    pub stderr: String,
}

pub struct SshSession {
    handle: client::Handle<SshHandler>,
    shell_channel: Option<Channel<client::Msg>>,
    /// The jump server's connection lives as long as the one that goes through it.
    _via: Option<Box<SshSession>>,
}

#[derive(Clone, Copy)]
pub enum Login<'a> {
    /// A private key without a passphrase, as PEM text.
    Key(&'a str),
    Password(&'a str),
}

pub struct Target<'a> {
    pub host: &'a str,
    pub port: u16,
    pub username: &'a str,
    /// The name its host key is remembered under.
    pub known_as: &'a str,
}

fn client_config(long_lived: bool) -> client::Config {
    if long_lived {
        // A tunnel or a terminal can sit idle for hours: keepalives hold it open and detect a dead server.
        client::Config {
            inactivity_timeout: None,
            keepalive_interval: Some(Duration::from_secs(20)),
            keepalive_max: 3,
            ..<_>::default()
        }
    } else {
        client::Config {
            inactivity_timeout: Some(Duration::from_secs(300)),
            ..<_>::default()
        }
    }
}

impl SshSession {
    /// `via` is a signed-in jump server the connection goes through. This server's own sign-in
    /// and encryption run inside it, so the jump server cannot read what passes.
    pub async fn connect(target: Target<'_>, login: Login<'_>, long_lived: bool, via: Option<SshSession>) -> Result<Self> {
        // Before anything is sent: a broken key is no reason to connect.
        let key = match login {
            Login::Key(pem) => {
                let key = Arc::new(russh_keys::decode_secret_key(pem, None)?);
                Some(PrivateKeyWithHashAlg::new(key, None).map_err(|e| anyhow!("{}", e))?)
            }
            Login::Password(_) => None,
        };
        let config = Arc::new(client_config(long_lived));
        let handler = SshHandler {
            host: target.known_as.to_string(),
            port: target.port,
        };
        let mut handle = match &via {
            None => client::connect(config, (target.host, target.port), handler).await?,
            Some(jump) => {
                let stream = jump.open_direct_tcpip(target.host, target.port).await?;
                client::connect_stream(config, stream, handler).await?
            }
        };
        let accepted = match (key, login) {
            (Some(key), _) => handle.authenticate_publickey(target.username, key).await?,
            (None, Login::Password(password)) => handle.authenticate_password(target.username, password).await?,
            (None, Login::Key(_)) => false,
        };
        if !accepted {
            return Err(anyhow!("Authentication failed"));
        }
        Ok(Self {
            handle,
            shell_channel: None,
            _via: via.map(Box::new),
        })
    }

    pub async fn start_shell(&mut self) -> Result<()> {
        let mut channel = self.handle.channel_open_session().await?;

        channel
            .request_pty(false, "dumb", 0, 0, 0, 0, &[])
            .await?;
        channel.request_shell(false).await?;

        // Initialize shell for clean output
        let init_cmd = "stty -echo; export PS1=''; export TERM=dumb\n";
        channel.data(init_cmd.as_bytes()).await?;

        // Wait for init to complete and drain output
        tokio::time::sleep(Duration::from_millis(300)).await;
        loop {
            match tokio::time::timeout(Duration::from_millis(100), channel.wait()).await {
                Ok(Some(ChannelMsg::Data { .. })) => continue,
                _ => break,
            }
        }

        self.shell_channel = Some(channel);
        Ok(())
    }

    pub async fn execute(&self, command: &str) -> Result<String> {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;

        let mut output = Vec::new();

        loop {
            let Some(msg) = channel.wait().await else {
                break;
            };
            match msg {
                ChannelMsg::Data { ref data } => {
                    output.extend_from_slice(data);
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    if exit_status != 0 {
                        let output_str = String::from_utf8_lossy(&output);
                        if !output_str.is_empty() {
                            return Err(anyhow!("{}", output_str.trim()));
                        }
                        return Err(anyhow!("Command exited with status {}", exit_status));
                    }
                }
                _ => {}
            }
        }

        Ok(strip_ansi_codes(&String::from_utf8_lossy(&output)))
    }

    pub async fn execute_streaming<F>(&self, command: &str, mut on_chunk: F) -> Result<()>
    where
        F: FnMut(String) + Send,
    {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;

        let mut exit_status: Option<u32> = None;

        loop {
            let Some(msg) = channel.wait().await else {
                break;
            };
            match msg {
                ChannelMsg::Data { ref data } => {
                    on_chunk(strip_ansi_codes(&String::from_utf8_lossy(data)));
                }
                ChannelMsg::ExtendedData { ref data, .. } => {
                    on_chunk(strip_ansi_codes(&String::from_utf8_lossy(data)));
                }
                ChannelMsg::ExitStatus { exit_status: s } => {
                    exit_status = Some(s);
                }
                _ => {}
            }
        }

        if exit_status.unwrap_or(0) != 0 {
            return Err(anyhow!(
                "Command exited with status {}",
                exit_status.unwrap()
            ));
        }

        Ok(())
    }

    pub async fn send_command(&mut self, command: &str) -> Result<String> {
        let channel = self
            .shell_channel
            .as_mut()
            .ok_or_else(|| anyhow!("No shell session"))?;

        let wrapped_cmd = format!(
            "echo '{}'; {}; echo '{}'\n",
            START_MARKER, command, END_MARKER
        );

        channel.data(wrapped_cmd.as_bytes()).await?;

        let mut output = Vec::new();
        let timeout = Duration::from_secs(30);
        let start = tokio::time::Instant::now();

        loop {
            if start.elapsed() > timeout {
                return Err(anyhow!("Command timed out"));
            }

            match tokio::time::timeout(Duration::from_millis(50), channel.wait()).await {
                Ok(Some(ChannelMsg::Data { ref data })) => {
                    output.extend_from_slice(data);
                    let output_str = String::from_utf8_lossy(&output);
                    if output_str.contains(END_MARKER) {
                        break;
                    }
                }
                Ok(Some(_)) => continue,
                Ok(None) => break,
                Err(_) => {
                    let output_str = String::from_utf8_lossy(&output);
                    if output_str.contains(END_MARKER) {
                        break;
                    }
                }
            }
        }

        let output_str = String::from_utf8_lossy(&output);
        let clean_output = extract_between_markers(&output_str);

        Ok(clean_output)
    }

    pub async fn test_connection(&self) -> Result<String> {
        self.execute("echo 'Connection successful' && uname -a")
            .await
    }

    pub async fn start_pty_shell(&self, cols: u32, rows: u32) -> Result<PtySession> {
        let channel = self.handle.channel_open_session().await?;
        channel
            .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
            .await?;
        channel.request_shell(false).await?;
        Ok(PtySession { channel })
    }

    /// A terminal that runs one command instead of the login shell (`docker exec -it …`).
    pub async fn start_pty_command(&self, cols: u32, rows: u32, command: &str) -> Result<PtySession> {
        let channel = self.handle.channel_open_session().await?;
        channel
            .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
            .await?;
        channel.exec(false, command).await?;
        Ok(PtySession { channel })
    }

    /// One forwarded TCP connection: bytes written here leave the server towards `host:port`.
    pub async fn open_direct_tcpip(
        &self,
        host: &str,
        port: u16,
    ) -> Result<russh::ChannelStream<client::Msg>> {
        let channel = self
            .handle
            .channel_open_direct_tcpip(host, port as u32, "127.0.0.1", 0)
            .await?;
        Ok(channel.into_stream())
    }

    pub async fn open_sftp(&self) -> Result<russh_sftp::client::SftpSession> {
        let channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        Ok(russh_sftp::client::SftpSession::new(channel.into_stream()).await?)
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Runs a command and returns its exit status with stdout and stderr kept apart.
    pub async fn execute_full(&self, command: &str) -> Result<CommandOutput> {
        self.execute_with_input(command, &[]).await
    }

    /// Like `execute_full`, with `input` as the command's standard input.
    pub async fn execute_with_input(&self, command: &str, input: &[u8]) -> Result<CommandOutput> {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;
        if !input.is_empty() {
            channel.data(input).await?;
            channel.eof().await?;
        }

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut status = 0;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { ref data } => stdout.extend_from_slice(data),
                ChannelMsg::ExtendedData { ref data, .. } => stderr.extend_from_slice(data),
                ChannelMsg::ExitStatus { exit_status } => status = exit_status,
                _ => {}
            }
        }
        Ok(CommandOutput {
            status,
            stdout: String::from_utf8_lossy(&stdout).to_string(),
            stderr: String::from_utf8_lossy(&stderr).to_string(),
        })
    }

    /// Writes what a command prints to `output` as it arrives, so its size does not matter.
    pub async fn execute_to<W>(&self, command: &str, output: &mut W) -> Result<()>
    where
        W: tokio::io::AsyncWrite + Unpin,
    {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;
        let mut stderr = Vec::new();
        let mut status = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { ref data } => output.write_all(data).await?,
                ChannelMsg::ExtendedData { ref data, .. } => stderr.extend_from_slice(data),
                ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                _ => {}
            }
        }
        output.flush().await?;
        finished(status, &stderr)
    }

    /// Gives a command `input` as its standard input while it is read.
    pub async fn execute_from<R>(&self, command: &str, input: &mut R) -> Result<()>
    where
        R: tokio::io::AsyncRead + Unpin,
    {
        let mut channel = self.handle.channel_open_session().await?;
        channel.exec(true, command).await?;
        let mut writer = channel.make_writer();
        let send = async move {
            tokio::io::copy(input, &mut writer).await?;
            writer.shutdown().await
        };
        tokio::pin!(send);
        let mut sent = false;
        let mut not_sent = None;
        let mut stderr = Vec::new();
        let mut status = None;
        loop {
            // Both at once: a command that ends early (a full disk) stops taking input, and
            // sending would wait for it for ever.
            tokio::select! {
                result = &mut send, if !sent => {
                    sent = true;
                    if let Err(e) = result {
                        // The command still says why, if it was the one that stopped.
                        not_sent = Some(e);
                        let _ = channel.eof().await;
                    }
                }
                msg = channel.wait() => match msg {
                    Some(ChannelMsg::ExtendedData { ref data, .. }) => stderr.extend_from_slice(data),
                    Some(ChannelMsg::ExitStatus { exit_status }) => status = Some(exit_status),
                    Some(_) => {}
                    None => break,
                },
            }
        }
        finished(status, &stderr)?;
        not_sent.map_or(Ok(()), |e| Err(e.into()))
    }

    /// Like `execute_streaming`, for commands that never end by themselves (`docker logs -f`).
    /// The command runs in a terminal so the server stops it when the channel closes.
    /// Returns its exit status when it ended by itself.
    pub async fn execute_streaming_until<F>(
        &self,
        command: &str,
        mut on_chunk: F,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<Option<u32>>
    where
        F: FnMut(String) + Send,
    {
        let mut channel = self.handle.channel_open_session().await?;
        channel
            .request_pty(false, "dumb", 200, 50, 0, 0, &[])
            .await?;
        channel.exec(true, command).await?;

        let mut status = None;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = channel.close().await;
                    break;
                }
                msg = channel.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { ref data }) => {
                            on_chunk(strip_ansi_codes(&String::from_utf8_lossy(data)));
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => status = Some(exit_status),
                        Some(_) => {}
                        None => break,
                    }
                }
            }
        }
        Ok(status)
    }

}

/// No exit status means that the connection ended first.
fn finished(status: Option<u32>, stderr: &[u8]) -> Result<()> {
    let error = String::from_utf8_lossy(stderr);
    match status {
        Some(0) => Ok(()),
        None => Err(anyhow!("The connection ended before the command did")),
        Some(status) if error.trim().is_empty() => Err(anyhow!("Command exited with status {status}")),
        Some(_) => Err(anyhow!("{}", error.trim())),
    }
}

pub struct SshConnection {
    session: SshSession,
}

impl From<SshSession> for SshConnection {
    fn from(session: SshSession) -> Self {
        Self { session }
    }
}

impl SshConnection {
    pub async fn test_connection(&self) -> Result<String> {
        self.session.test_connection().await
    }

    pub async fn execute(&self, command: &str) -> Result<String> {
        self.session.execute(command).await
    }

    pub async fn execute_streaming<F>(&self, command: &str, on_chunk: F) -> Result<()>
    where
        F: FnMut(String) + Send,
    {
        self.session.execute_streaming(command, on_chunk).await
    }

    pub async fn execute_full(&self, command: &str) -> Result<CommandOutput> {
        self.session.execute_full(command).await
    }

    pub async fn execute_with_input(&self, command: &str, input: &[u8]) -> Result<CommandOutput> {
        self.session.execute_with_input(command, input).await
    }

    pub async fn execute_streaming_until<F>(
        &self,
        command: &str,
        on_chunk: F,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<Option<u32>>
    where
        F: FnMut(String) + Send,
    {
        self.session
            .execute_streaming_until(command, on_chunk, cancel)
            .await
    }
}

/// Quotes a value for a POSIX shell command line.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
