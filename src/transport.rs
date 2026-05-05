use anyhow::{anyhow, Result};
use prost::Message;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use crate::protocol::PROTOCOL_VERSION;

pub async fn write_message<M: Message>(stream: &mut TcpStream, msg_type: u8, msg: &M) -> Result<()> {
    let payload = msg.encode_to_vec();
    if payload.len() > u32::MAX as usize {
        return Err(anyhow!("payload too large"));
    }

    stream.write_u8(PROTOCOL_VERSION).await?;
    stream.write_u8(msg_type).await?;
    stream.write_u32(payload.len() as u32).await?;
    stream.write_all(&payload).await?;
    Ok(())
}

pub async fn read_frame(stream: &mut TcpStream) -> Result<(u8, Vec<u8>)> {
    let version = stream.read_u8().await?;
    if version != PROTOCOL_VERSION {
        return Err(anyhow!("unsupported protocol version {version}"));
    }
    let msg_type = stream.read_u8().await?;
    let payload_len = stream.read_u32().await? as usize;
    let mut payload = vec![0; payload_len];
    stream.read_exact(&mut payload).await?;
    Ok((msg_type, payload))
}
