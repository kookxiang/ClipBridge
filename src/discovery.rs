use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

use anyhow::{anyhow, Result};
use if_addrs::get_if_addrs;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::task;

use crate::{
    config::{local_capabilities_bits, AppConfig},
    state::{AppState, PeerCacheEntry},
};

pub const SERVICE_TYPE: &str = "_clipbridge._tcp.local.";
pub const SERVICE_INSTANCE_PREFIX: &str = "clipbridge";

#[derive(Debug, Clone)]
pub struct DiscoveredPeer {
    pub node_id: String,
    pub device_name: String,
    pub addr: SocketAddr,
    pub capabilities_bits: u8,
}

pub fn register(service: &ServiceDaemon, cfg: &AppConfig, state: &AppState) -> Result<()> {
    let addr: SocketAddr = cfg.listen_addr.parse()?;
    let host_name = format!("{}.local.", cfg.device_name.replace(' ', "-"));
    let instance_name = format!("{SERVICE_INSTANCE_PREFIX}-{}", state.identity.node_id);
    let properties = HashMap::from([
        ("node_id".to_string(), state.identity.node_id.to_string()),
        ("device_name".to_string(), cfg.device_name.clone()),
        ("protocol_version".to_string(), "1".to_string()),
        (
            "capabilities_bits".to_string(),
            local_capabilities_bits().to_string(),
        ),
    ]);
    let ips = advertised_ipv4s(addr.ip())?;
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        &instance_name,
        &host_name,
        ips.as_slice(),
        addr.port(),
        Some(properties),
    )?;
    service.register(info)?;
    Ok(())
}

pub async fn discover_once() -> Result<Vec<DiscoveredPeer>> {
    let mdns = ServiceDaemon::new()?;
    let receiver = mdns.browse(SERVICE_TYPE)?;
    let peers = task::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut out = Vec::new();
        while Instant::now() < deadline {
            if let Ok(event) = receiver.recv_timeout(Duration::from_millis(200)) {
                if let Some(peer) = event_to_peer(event) {
                    out.push(peer);
                }
            }
        }
        let _ = mdns.shutdown();
        out
    })
    .await?;
    Ok(peers)
}

pub fn spawn_browser(
    service: ServiceDaemon,
    peer_tx: tokio::sync::mpsc::Sender<DiscoveredPeer>,
) -> Result<()> {
    let receiver = service.browse(SERVICE_TYPE)?;
    task::spawn_blocking(move || loop {
        match receiver.recv() {
            Ok(event) => {
                if let Some(peer) = event_to_peer(event) {
                    let _ = peer_tx.blocking_send(peer);
                }
            }
            Err(_) => break,
        }
    });
    Ok(())
}

fn event_to_peer(event: ServiceEvent) -> Option<DiscoveredPeer> {
    let info = match event {
        ServiceEvent::ServiceResolved(info) => info,
        _ => return None,
    };
    let node_id = info.get_property_val_str("node_id")?.to_string();
    let device_name = info.get_property_val_str("device_name")?.to_string();
    let capabilities_bits = info
        .get_property_val_str("capabilities_bits")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let ip = info.get_addresses().iter().next().copied()?;
    Some(DiscoveredPeer {
        node_id,
        device_name,
        addr: SocketAddr::new(ip, info.get_port()),
        capabilities_bits,
    })
}

pub fn update_peer_cache(state: &mut AppState, peer: &DiscoveredPeer) -> Result<()> {
    state.peers.insert(
        peer.node_id.clone(),
        PeerCacheEntry {
            node_id: peer.node_id.clone(),
            device_name: peer.device_name.clone(),
            last_seen_at_unix_ms: now_ms(),
            last_known_ip: peer.addr.ip().to_string(),
        },
    );
    state.save_peers()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn advertised_ipv4s(bind_ip: IpAddr) -> Result<Vec<IpAddr>> {
    match bind_ip {
        IpAddr::V4(ip) if !ip.is_unspecified() => return Ok(vec![IpAddr::V4(ip)]),
        IpAddr::V6(_) => return Err(anyhow!("IPv6 listen addr not yet supported for mDNS")),
        _ => {}
    }

    let mut ips = Vec::new();
    for iface in get_if_addrs()? {
        let ip = match iface.ip() {
            IpAddr::V4(ip) if is_advertisable_ipv4(ip) => IpAddr::V4(ip),
            _ => continue,
        };
        ips.push(ip);
    }

    ips.sort();
    ips.dedup();
    if ips.is_empty() {
        return Err(anyhow!("no advertisable IPv4 addresses found"));
    }
    Ok(ips)
}

fn is_advertisable_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified()
}
