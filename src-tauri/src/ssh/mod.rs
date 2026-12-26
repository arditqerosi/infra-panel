use anyhow::{anyhow, Result};
use async_trait::async_trait;
use russh::client;
use russh::keys::key::PrivateKeyWithHashAlg;
use russh::{Channel, ChannelMsg};
use std::sync::Arc;
use std::time::Duration;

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
}

async fn connect_handle(
    host: &str,
    port: u16,
    long_lived: bool,
) -> Result<client::Handle<SshHandler>> {
    let config = if long_lived {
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
    };

    let config = Arc::new(config);
    let handler = SshHandler {
        host: host.to_string(),
        port,
    };

    let session = client::connect(config, (host, port), handler).await?;
    Ok(session)
}

impl SshSession {
    pub async fn connect_with_key(
        host: &str,
        port: u16,
        username: &str,
        private_key_pem: &str,
    ) -> Result<Self> {
        Self::connect_key(host, port, username, private_key_pem, false).await
    }

    pub async fn connect_long_lived_with_key(
        host: &str,
        port: u16,
        username: &str,
        private_key_pem: &str,
    ) -> Result<Self> {
        Self::connect_key(host, port, username, private_key_pem, true).await
    }

    async fn connect_key(
        host: &str,
        port: u16,
        username: &str,
        private_key_pem: &str,
        long_lived: bool,
    ) -> Result<Self> {
        let key_pair = russh_keys::decode_secret_key(private_key_pem, None)?;

        let mut handle = connect_handle(host, port, long_lived).await?;

        let auth_res = handle
            .authenticate_publickey(
                username,
                PrivateKeyWithHashAlg::new(Arc::new(key_pair), None)
                    .map_err(|e| anyhow!("{}", e))?,
            )
            .await?;

        if !auth_res {
            return Err(anyhow!("Authentication failed"));
        }

        Ok(Self {
            handle,
            shell_channel: None,
        })
    }

    pub async fn connect_with_password(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self> {
        Self::connect_password(host, port, username, password, false).await
    }

    pub async fn connect_long_lived_with_password(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self> {
        Self::connect_password(host, port, username, password, true).await
    }

    async fn connect_password(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
        long_lived: bool,
    ) -> Result<Self> {
        let mut handle = connect_handle(host, port, long_lived).await?;

        let auth_res = handle.authenticate_password(username, password).await?;

        if !auth_res {
            return Err(anyhow!("Authentication failed"));
        }

        Ok(Self {
            handle,
            shell_channel: None,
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

pub struct SshConnection {
    session: SshSession,
}

impl SshConnection {
    pub async fn connect_with_key(
        host: &str,
        port: u16,
        username: &str,
        private_key_pem: &str,
    ) -> Result<Self> {
        let session = SshSession::connect_with_key(host, port, username, private_key_pem).await?;
        Ok(Self { session })
    }

    pub async fn connect_with_password(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self> {
        let session =
            SshSession::connect_with_password(host, port, username, password).await?;
        Ok(Self { session })
    }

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
