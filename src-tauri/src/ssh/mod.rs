use anyhow::{anyhow, Result};
use async_ssh2_tokio::client::{AuthMethod, Client, ServerCheckMethod};

pub struct SshConnection {
    client: Client,
}

impl SshConnection {
    pub async fn connect(
        host: &str,
        port: u16,
        username: &str,
        private_key_pem: &str,
    ) -> Result<Self> {
        let auth_method = AuthMethod::with_key(private_key_pem, None);

        let client = Client::connect(
            (host, port),
            username,
            auth_method,
            ServerCheckMethod::NoCheck, // TODO: Implement proper host key verification
        )
        .await?;

        Ok(Self { client })
    }

    pub async fn test_connection(&self) -> Result<String> {
        self.execute("echo 'Connection successful' && uname -a")
            .await
    }

    pub async fn execute(&self, command: &str) -> Result<String> {
        let result = self.client.execute(command).await?;

        if result.exit_status != 0 {
            return Err(anyhow!(
                "Command failed with exit code {}: {}",
                result.exit_status,
                result.stderr
            ));
        }

        Ok(result.stdout)
    }
}
