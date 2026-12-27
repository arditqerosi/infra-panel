//! A terminal on a server.

use anyhow::{anyhow, Result};
use russh::client;
use russh::{Channel, ChannelMsg};
use std::time::Duration;

pub struct PtySession {
    pub(super) channel: Channel<client::Msg>,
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
