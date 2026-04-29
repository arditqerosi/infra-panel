use anyhow::{anyhow, Result};
use async_ssh2_lite::{AsyncChannel, AsyncSession, TokioTcpStream};
use std::net::ToSocketAddrs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const START_MARKER: &str = "<<<CMD_START_7x9k>>>";
const END_MARKER: &str = "<<<CMD_END_7x9k>>>";

fn strip_ansi_codes(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Skip escape sequence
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
            // Skip carriage return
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
    // Fallback: return cleaned output
    strip_ansi_codes(output).trim().to_string()
}

pub struct SshSession {
    session: AsyncSession<TokioTcpStream>,
    channel: Option<AsyncChannel<TokioTcpStream>>,
}

pub struct PtySession {
    pub channel: AsyncChannel<TokioTcpStream>,
}

impl PtySession {
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.channel.write_all(data).await?;
        self.channel.flush().await?;
        Ok(())
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.channel.read(buf).await?)
    }

    pub async fn resize(&mut self, cols: u32, rows: u32) -> Result<()> {
        self.channel
            .request_pty_size(cols, rows, None, None)
            .await?;
        Ok(())
    }
}

impl SshSession {
    pub async fn connect_with_key(
        host: &str,
        port: u16,
        username: &str,
        private_key_pem: &str,
    ) -> Result<Self> {
        let addr = format!("{}:{}", host, port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| anyhow!("Could not resolve address"))?;

        let stream = TokioTcpStream::connect(addr).await?;
        let mut session = AsyncSession::new(stream, None)?;

        session.handshake().await?;
        session
            .userauth_pubkey_memory(username, None, private_key_pem, None)
            .await?;

        if !session.authenticated() {
            return Err(anyhow!("Authentication failed"));
        }

        Ok(Self {
            session,
            channel: None,
        })
    }

    pub async fn connect_with_password(
        host: &str,
        port: u16,
        username: &str,
        password: &str,
    ) -> Result<Self> {
        let addr = format!("{}:{}", host, port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| anyhow!("Could not resolve address"))?;

        let stream = TokioTcpStream::connect(addr).await?;
        let mut session = AsyncSession::new(stream, None)?;

        session.handshake().await?;
        session.userauth_password(username, password).await?;

        if !session.authenticated() {
            return Err(anyhow!("Authentication failed"));
        }

        Ok(Self {
            session,
            channel: None,
        })
    }

    pub async fn start_shell(&mut self) -> Result<()> {
        let mut channel = self.session.channel_session().await?;
        channel.request_pty("dumb", None, None).await?;
        channel.shell().await?;

        // Initialize shell for clean output
        let init_cmd = "stty -echo; export PS1=''; export TERM=dumb\n";
        channel.write_all(init_cmd.as_bytes()).await?;
        channel.flush().await?;

        // Wait for init to complete and drain output
        tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
        let mut buf = [0u8; 4096];
        loop {
            tokio::select! {
                result = channel.read(&mut buf) => {
                    match result {
                        Ok(0) => break,
                        Ok(_) => continue,
                        Err(_) => break,
                    }
                }
                _ = tokio::time::sleep(tokio::time::Duration::from_millis(100)) => {
                    break;
                }
            }
        }

        self.channel = Some(channel);
        Ok(())
    }

    pub async fn execute(&self, command: &str) -> Result<String> {
        let mut channel = self.session.channel_session().await?;
        channel.exec(command).await?;

        let mut output = Vec::new();
        let mut buf = [0u8; 4096];

        loop {
            match channel.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    output.extend_from_slice(&buf[..n]);
                }
                Err(e) => return Err(e.into()),
            }
        }

        channel.wait_close().await?;
        let exit_status = channel.exit_status()?;

        if exit_status != 0 {
            let mut stderr = Vec::new();
            let mut stderr_stream = channel.stderr();
            stderr_stream.read_to_end(&mut stderr).await?;
            if !stderr.is_empty() {
                return Err(anyhow!("{}", String::from_utf8_lossy(&stderr).trim()));
            }
            return Err(anyhow!("Command exited with status {}", exit_status));
        }

        Ok(strip_ansi_codes(&String::from_utf8_lossy(&output)))
    }

    pub async fn send_command(&mut self, command: &str) -> Result<String> {
        let channel = self.channel.as_mut().ok_or_else(|| anyhow!("No shell session"))?;

        // Wrap command with markers
        let wrapped_cmd = format!(
            "echo '{}'; {}; echo '{}'\n",
            START_MARKER, command, END_MARKER
        );

        channel.write_all(wrapped_cmd.as_bytes()).await?;
        channel.flush().await?;

        // Read output until we see end marker
        let mut output = Vec::new();
        let mut buf = [0u8; 4096];
        let timeout = tokio::time::Duration::from_secs(30);
        let start = tokio::time::Instant::now();

        loop {
            if start.elapsed() > timeout {
                return Err(anyhow!("Command timed out"));
            }

            tokio::select! {
                result = channel.read(&mut buf) => {
                    match result {
                        Ok(0) => break,
                        Ok(n) => {
                            output.extend_from_slice(&buf[..n]);
                            let output_str = String::from_utf8_lossy(&output);
                            if output_str.contains(END_MARKER) {
                                break;
                            }
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                _ = tokio::time::sleep(tokio::time::Duration::from_millis(50)) => {
                    // Check if we have the end marker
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
        self.execute("echo 'Connection successful' && uname -a").await
    }

    pub async fn start_pty_shell(&self, cols: u32, rows: u32) -> Result<PtySession> {
        let mut channel = self.session.channel_session().await?;
        channel
            .request_pty("xterm-256color", None, Some((cols, rows, 0, 0)))
            .await?;
        channel.shell().await?;
        Ok(PtySession { channel })
    }
}

// Keep old SshConnection for backwards compatibility with deploy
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
        let session = SshSession::connect_with_password(host, port, username, password).await?;
        Ok(Self { session })
    }

    pub async fn test_connection(&self) -> Result<String> {
        self.session.test_connection().await
    }

    pub async fn execute(&self, command: &str) -> Result<String> {
        self.session.execute(command).await
    }
}
