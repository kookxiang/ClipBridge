use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use prost::Message;
use tokio::net::TcpStream;

use crate::config::AppConfig;
use crate::discovery::discover_once;
use crate::protocol::{
    ConnectPeerRequest, ConnectPeerResponse, ListPeersRequest, ListPeersResponse, MSG_CONNECT_PEER,
    MSG_CONNECT_PEER_RESPONSE, MSG_LIST_PEERS, MSG_LIST_PEERS_RESPONSE,
};
use crate::service;
use crate::state::AppState;
use crate::transport;

#[derive(Parser)]
#[command(name = "clipbridge")]
#[command(about = "ClipBridge LAN clipboard sync CLI", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Run clipboard synchronization with a system tray menu.
    Tray,
    Daemon {
        #[command(subcommand)]
        command: DaemonCommands,
    },
    Discover,
    Peer {
        #[command(subcommand)]
        command: PeerCommands,
    },
    Status,
    Config {
        #[command(subcommand)]
        command: ConfigCommands,
    },
}

#[derive(Subcommand)]
pub enum DaemonCommands {
    Run,
    Install,
    Uninstall,
    Status,
}

#[derive(Subcommand)]
pub enum PeerCommands {
    List,
    Connect { target: String },
}

#[derive(Subcommand)]
pub enum ConfigCommands {
    Show,
}

pub async fn discover() -> Result<()> {
    let peers = discover_once().await?;
    if peers.is_empty() {
        println!("didn't find any peers this round");
        return Ok(());
    }

    for peer in peers {
        println!(
            "{}\t{}\t{}\t{}",
            peer.node_id, peer.device_name, peer.addr, peer.capabilities_bits
        );
    }

    Ok(())
}

pub async fn connect(target: String) -> Result<()> {
    let cfg = AppConfig::load_or_create()?;
    let mut stream = daemon_control_stream(&cfg).await?;
    transport::write_message(
        &mut stream,
        MSG_CONNECT_PEER,
        &ConnectPeerRequest {
            target: target.clone(),
        },
    )
    .await?;
    let (msg_type, payload) = transport::read_frame(&mut stream).await?;
    if msg_type != MSG_CONNECT_PEER_RESPONSE {
        return Err(anyhow!("unexpected daemon response type {}", msg_type));
    }
    let response = ConnectPeerResponse::decode(payload.as_slice())?;
    if !response.accepted {
        return Err(anyhow!("{}", response.message));
    }
    println!("{}", response.message);
    Ok(())
}

pub async fn list_peers() -> Result<()> {
    let cfg = AppConfig::load_or_create()?;
    let mut stream = daemon_control_stream(&cfg).await?;
    transport::write_message(&mut stream, MSG_LIST_PEERS, &ListPeersRequest {}).await?;
    let (msg_type, payload) = transport::read_frame(&mut stream).await?;
    if msg_type != MSG_LIST_PEERS_RESPONSE {
        return Err(anyhow!("unexpected daemon response type {}", msg_type));
    }
    let response = ListPeersResponse::decode(payload.as_slice())?;
    if response.peers.is_empty() {
        println!("daemon doesn't know any peers yet");
        return Ok(());
    }
    for peer in response.peers {
        println!(
            "{}\t{}\t{}\t{}\t{}",
            peer.node_id, peer.device_name, peer.addr, peer.capabilities_bits, peer.connected
        );
    }
    Ok(())
}

pub async fn status() -> Result<()> {
    let cfg = AppConfig::load_or_create()?;
    let state = AppState::load()?;
    println!("device_name = {}", cfg.device_name);
    println!("listen_addr = {}", cfg.listen_addr);
    println!("mdns_enabled = {}", cfg.mdns_enabled);
    println!(
        "clipboard_poll_interval_ms = {}",
        cfg.clipboard_poll_interval_ms
    );
    println!("conflict_window_ms = {}", cfg.conflict_window_ms);
    println!("suppress_window_ms = {}", cfg.suppress_window_ms);
    println!("encryption = enabled");
    println!("node_id = {}", state.identity.node_id);
    println!("trusted_peers = {}", state.trusted_peers.len());
    Ok(())
}

pub async fn show_config() -> Result<()> {
    let cfg = AppConfig::load_or_create()?;
    println!("{}", toml::to_string_pretty(&cfg)?);
    Ok(())
}

pub async fn service_install() -> Result<()> {
    service::install()?;
    Ok(())
}

pub async fn service_uninstall() -> Result<()> {
    service::uninstall()?;
    Ok(())
}

pub async fn service_status() -> Result<()> {
    service::status()?;
    Ok(())
}

async fn daemon_control_stream(cfg: &AppConfig) -> Result<TcpStream> {
    let port = cfg
        .listen_addr
        .rsplit(':')
        .next()
        .ok_or_else(|| anyhow!("invalid listen_addr {}", cfg.listen_addr))?;
    let addr = format!("127.0.0.1:{port}");
    TcpStream::connect(&addr)
        .await
        .map_err(|e| anyhow!("can't reach local daemon at {addr}: {e}"))
}
