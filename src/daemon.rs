use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use anyhow::{anyhow, Result};
use prost::Message;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{tcp::OwnedWriteHalf, TcpListener, TcpStream},
    sync::{mpsc, oneshot, watch, Mutex},
    task::JoinSet,
    time,
};
use tracing::{debug, info, warn};

use crate::{
    clipboard::{self, ClipboardContent},
    config::{local_capabilities_bits, AppConfig, EncryptionMode, DEFAULT_MAX_CLIPBOARD_BYTES},
    crypto::{self, EphemeralKeypair, SessionCrypto},
    discovery::{self, DiscoveredPeer},
    protocol::{
        ClipboardData, ClipboardFetch, ClipboardOffer, ClipboardSummary, ConnectPeerRequest,
        ConnectPeerResponse, ErrorMessage, Initiate, InitiateAck, ListPeersResponse, PeerInfo,
        MSG_CLIPBOARD_DATA, MSG_CLIPBOARD_FETCH, MSG_CLIPBOARD_OFFER, MSG_CONNECT_PEER,
        MSG_CONNECT_PEER_RESPONSE, MSG_ERROR, MSG_INITIATE, MSG_INITIATE_ACK, MSG_KEEP_ALIVE,
        MSG_LIST_PEERS, MSG_LIST_PEERS_RESPONSE, PROTOCOL_VERSION,
    },
    state::AppState,
    sync::{self, ClipboardSnapshot, SuppressState, CONTENT_TYPE_IMAGE_RGBA},
    transport,
};

const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5 * 60);
const KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const DISCOVERY_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub struct RescanReport {
    pub discovered: usize,
    pub connecting: usize,
    pub failures: Vec<String>,
}

pub type RescanRequest = oneshot::Sender<Result<RescanReport>>;

struct DiscoveryGuard(Option<mdns_sd::ServiceDaemon>);

impl Drop for DiscoveryGuard {
    fn drop(&mut self) {
        if let Some(service) = &self.0 {
            let _ = service.shutdown();
        }
    }
}

/// Serializes pause changes with clipboard writes and outbound frames.
#[derive(Clone, Default)]
pub struct SyncControl {
    paused: Arc<Mutex<bool>>,
    resumed: Arc<AtomicBool>,
    pause_requested: Arc<AtomicBool>,
    interactive: bool,
}

impl SyncControl {
    #[cfg(any(feature = "tray", test))]
    pub fn for_tray() -> Self {
        Self {
            interactive: true,
            ..Self::default()
        }
    }

    #[cfg(any(feature = "tray", test))]
    pub async fn set_paused(&self, paused: bool) {
        if paused {
            self.pause_requested.store(true, Ordering::SeqCst);
        }
        let mut current = self.paused.lock().await;
        if *current && !paused {
            self.resumed.store(true, Ordering::SeqCst);
        }
        *current = paused;
        self.pause_requested.store(paused, Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct Shared {
    control: SyncControl,
    config: AppConfig,
    setup_mode: bool,
    state: Arc<Mutex<AppState>>,
    snapshot: Arc<Mutex<Option<ClipboardSnapshot>>>,
    suppress: Arc<Mutex<Option<SuppressState>>>,
    pending_peers: Arc<Mutex<HashSet<String>>>,
    peers: Arc<Mutex<HashMap<String, PeerSession>>>,
}

#[derive(Debug, Clone)]
enum OutboundMessage {
    Offer(ClipboardOffer),
    Fetch(ClipboardFetch),
    Data(ClipboardData),
    KeepAlive,
}

#[derive(Clone)]
struct PeerSession {
    addr: String,
    sender: mpsc::Sender<OutboundMessage>,
    shutdown: watch::Sender<bool>,
}

pub async fn run() -> Result<()> {
    let config = AppConfig::load_or_create()?;
    run_with_config(config).await
}

pub async fn run_with_config(config: AppConfig) -> Result<()> {
    run_inner(config, false, SyncControl::default(), None, None).await
}

pub async fn run_setup_daemon(config: AppConfig) -> Result<()> {
    run_inner(config, true, SyncControl::default(), None, None).await
}

#[cfg(feature = "tray")]
pub async fn run_with_control(
    config: AppConfig,
    control: SyncControl,
    status: watch::Sender<Vec<String>>,
    rescans: mpsc::Receiver<RescanRequest>,
) -> Result<()> {
    run_inner(config, false, control, Some(status), Some(rescans)).await
}

async fn run_inner(
    config: AppConfig,
    setup_mode: bool,
    control: SyncControl,
    status: Option<watch::Sender<Vec<String>>>,
    mut rescans: Option<mpsc::Receiver<RescanRequest>>,
) -> Result<()> {
    let listener = TcpListener::bind(&config.listen_addr).await?;
    let state = AppState::load()?;
    let local_addr = listener.local_addr()?;
    info!("daemon is listening on {local_addr}");

    if setup_mode {
        info!("setup mode is on: new peers can be enrolled for now");
    } else if matches!(&config.encryption, EncryptionMode::Enforce) {
        info!("enforce mode is on: only trusted peers can get in");
    }

    let shared = Shared {
        control,
        config,
        setup_mode,
        state: Arc::new(Mutex::new(state)),
        snapshot: Arc::new(Mutex::new(initial_snapshot()?)),
        suppress: Arc::new(Mutex::new(None)),
        pending_peers: Arc::new(Mutex::new(HashSet::new())),
        peers: Arc::new(Mutex::new(HashMap::new())),
    };

    let mut discovery_guard = DiscoveryGuard(None);
    if shared.config.mdns_enabled {
        let service = mdns_sd::ServiceDaemon::new()?;
        discovery_guard.0 = Some(service.clone());
        {
            let state = shared.state.lock().await;
            discovery::register(&service, &shared.config, &state)?;
        }
        let (peer_tx, mut peer_rx) = mpsc::channel(128);
        discovery::spawn_browser(service, peer_tx)?;
        let shared_clone = shared.clone();
        tokio::spawn(async move {
            while let Some(peer) = peer_rx.recv().await {
                if let Err(err) = handle_discovered_peer(shared_clone.clone(), peer).await {
                    warn!("couldn't handle discovered peer: {err:#}");
                }
            }
        });
    }

    tokio::spawn(clipboard_watch_loop(shared.clone()));

    let mut status_tick = time::interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            request = async {
                match rescans.as_mut() {
                    Some(receiver) => receiver.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(response) = request {
                    let shared = shared.clone();
                    tokio::spawn(async move {
                        let _ = response.send(rescan_and_connect(shared).await);
                    });
                } else {
                    rescans = None;
                }
            }
            accepted = listener.accept() => {
                let (stream, addr) = accepted?;
                debug!("accepted incoming connection from {addr}");
                tokio::spawn(handle_incoming(shared.clone(), stream, addr));
            }
            _ = status_tick.tick(), if status.is_some() => {
                let state = shared.state.lock().await;
                let peers = shared.peers.lock().await;
                let mut labels: Vec<_> = peers.iter().map(|(id, session)| {
                    let name = state.peers.get(id)
                        .map(|peer| peer.device_name.as_str()).unwrap_or(id);
                    format!("{name} ({})", session.addr)
                }).collect();
                labels.sort();
                status.as_ref().unwrap().send_replace(labels);
            }
        }
    }
}

async fn clipboard_watch_loop(shared: Shared) {
    let interval = Duration::from_millis(shared.config.clipboard_poll_interval_ms);
    let mut ticker = time::interval(interval);
    loop {
        ticker.tick().await;
        if let Err(err) = poll_clipboard(shared.clone()).await {
            warn!("clipboard poll hit an error: {err:#}");
        }
    }
}

async fn poll_clipboard(shared: Shared) -> Result<()> {
    let paused = shared.control.paused.lock().await;
    if *paused || shared.control.pause_requested.load(Ordering::SeqCst) {
        return Ok(());
    }
    let content = match clipboard::read()? {
        Some(content) => content,
        None => return Ok(()),
    };
    let content_size = sync::content_size(&content);
    if content_size > DEFAULT_MAX_CLIPBOARD_BYTES {
        debug!("clipboard content is over limit, skipping this update");
        return Ok(());
    }
    let hash = sync::hash_content(&content);
    if sync::suppress_matches(shared.suppress.lock().await.as_ref(), &hash) {
        return Ok(());
    }

    let resumed = shared.control.resumed.swap(false, Ordering::SeqCst);
    let should_broadcast = resumed || {
        let snapshot = shared.snapshot.lock().await;
        match snapshot.as_ref() {
            Some(current) => current.hash != hash,
            None => true,
        }
    };
    if !should_broadcast {
        return Ok(());
    }

    let new_snapshot = sync::snapshot_from_content(content);
    info!(
        hash = %new_snapshot.hash,
        size = new_snapshot.size,
        content_type = new_snapshot.content_type(),
        "local clipboard changed"
    );
    let outbound = outbound_for_snapshot(&new_snapshot);
    *shared.snapshot.lock().await = Some(new_snapshot);
    drop(paused);
    broadcast(shared, outbound).await;
    Ok(())
}

async fn broadcast(shared: Shared, message: OutboundMessage) {
    let peers = shared.peers.lock().await.clone();
    for (node_id, session) in peers {
        log_outbound(&node_id, &session.addr, &message);
        if session.sender.send(message.clone()).await.is_err() {
            debug!("peer sender channel closed for {node_id}");
        }
    }
}

async fn rescan_and_connect(shared: Shared) -> Result<RescanReport> {
    anyhow::ensure!(shared.config.mdns_enabled, "mDNS 设备发现已关闭");
    let discovered = discovery::discover_once().await?;
    let node_id = shared.state.lock().await.identity.node_id.to_string();
    let peers = unique_remote_peers(discovered, &node_id);
    let mut report = RescanReport {
        discovered: peers.len(),
        ..RescanReport::default()
    };
    let mut attempts = JoinSet::new();
    for peer in peers {
        let shared = shared.clone();
        attempts.spawn(async move {
            let label = format!("{} ({})", peer.device_name, peer.addr);
            (label, handle_discovered_peer(shared, peer).await)
        });
    }
    while let Some(result) = attempts.join_next().await {
        match result {
            Ok((_, Ok(true))) => report.connecting += 1,
            Ok((_, Ok(false))) => {}
            Ok((label, Err(err))) => report.failures.push(format!("{label}：{err:#}")),
            Err(err) => report.failures.push(format!("连接任务失败：{err}")),
        }
    }
    report.failures.sort();
    info!(
        discovered = report.discovered,
        connecting = report.connecting,
        failed = report.failures.len(),
        "manual device rescan finished; handshakes continue in background"
    );
    Ok(report)
}

fn unique_remote_peers(peers: Vec<DiscoveredPeer>, local_id: &str) -> Vec<DiscoveredPeer> {
    let mut seen = HashSet::new();
    peers
        .into_iter()
        .filter(|peer| peer.node_id != local_id && seen.insert(peer.node_id.clone()))
        .collect()
}

async fn handle_discovered_peer(shared: Shared, peer: DiscoveredPeer) -> Result<bool> {
    let node_id = shared.state.lock().await.identity.node_id.to_string();
    if peer.node_id == node_id {
        return Ok(false);
    }
    {
        let mut state = shared.state.lock().await;
        discovery::update_peer_cache(&mut state, &peer)?;
    }
    if shared.peers.lock().await.contains_key(&peer.node_id) {
        return Ok(false);
    }
    if should_gate_peer_activation(&shared)
        && shared.pending_peers.lock().await.contains(&peer.node_id)
    {
        return Ok(false);
    }
    let stream = connect_discovered_peer(peer.addr).await?;
    info!(peer_addr = %peer.addr, "connected to peer over TCP");
    spawn_outgoing_session(
        shared,
        stream,
        Some(peer.node_id),
        Some(peer.device_name),
        peer.addr.to_string(),
    );
    Ok(true)
}

async fn connect_discovered_peer(addr: SocketAddr) -> Result<TcpStream> {
    time::timeout(DISCOVERY_CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| anyhow!("连接 {addr} 超时"))?
        .map_err(|err| anyhow!("无法连接 {addr}：{err}"))
}

fn spawn_outgoing_session(
    shared: Shared,
    stream: TcpStream,
    discovered_node_id: Option<String>,
    discovered_device_name: Option<String>,
    remote_addr: String,
) {
    let peer_for_log = discovered_node_id
        .clone()
        .unwrap_or_else(|| remote_addr.clone());
    let addr_for_log = remote_addr.clone();
    tokio::spawn(async move {
        if let Err(err) = handle_outgoing(
            shared,
            stream,
            discovered_node_id,
            discovered_device_name,
            remote_addr,
        )
        .await
        {
            warn!(
                peer = %peer_for_log,
                peer_addr = %addr_for_log,
                "outgoing peer session failed: {err:#}"
            );
        }
    });
}

async fn handle_outgoing(
    shared: Shared,
    mut stream: TcpStream,
    discovered_node_id: Option<String>,
    discovered_device_name: Option<String>,
    remote_addr: String,
) -> Result<()> {
    let pending_key = discovered_node_id
        .clone()
        .unwrap_or_else(|| remote_addr.clone());
    if should_gate_peer_activation(&shared) && !mark_pending_peer(&shared, &pending_key).await {
        return Ok(());
    }

    let ephemeral = EphemeralKeypair::generate();
    let shared_for_result = shared.clone();
    let pending_key_for_result = pending_key.clone();
    let result = async move {
        let init = build_initiate(&shared_for_result, &ephemeral).await?;
        transport::write_message(&mut stream, MSG_INITIATE, &init).await?;
        let (msg_type, payload) = transport::read_frame(&mut stream).await?;
        if msg_type != MSG_INITIATE_ACK {
            return Err(anyhow!("expected initiate ack"));
        }
        let ack = InitiateAck::decode(payload.as_slice())?;
        if !ack.accepted {
            return Err(anyhow!("peer rejected connection: {}", ack.reason));
        }
        verify_peer_handshake(
            &ack.node_id,
            &ack.public_key,
            &ack.ephemeral_public_key,
            &ack.handshake_signature,
        )?;
        let remote_node_id = if ack.node_id.is_empty() {
            discovered_node_id
                .clone()
                .unwrap_or_else(|| "unknown".to_string())
        } else {
            ack.node_id.clone()
        };
        let remote_device_name = if ack.device_name.is_empty() {
            discovered_device_name.unwrap_or_else(|| "unknown-device".to_string())
        } else {
            ack.device_name.clone()
        };

        match effective_encryption_mode(&shared_for_result) {
            EncryptionMode::Off => {}
            EncryptionMode::Enforce if shared_for_result.setup_mode => {
                let mut state = shared_for_result.state.lock().await;
                let is_new = state.trust_peer(&remote_node_id, &ack.public_key)?;
                if is_new {
                    info!(
                        peer = %remote_node_id,
                        device_name = %remote_device_name,
                        "trusted peer during setup mode (outbound)"
                    );
                }
            }
            EncryptionMode::Enforce => {
                let state = shared_for_result.state.lock().await;
                if !state.verify_peer(&remote_node_id, &ack.public_key) {
                    return Err(anyhow!(
                        "peer {} is not trusted in enforce mode; run encrypt setup first",
                        remote_node_id
                    ));
                }
            }
        }
        let session_crypto = Arc::new(SessionCrypto::from_shared_secret(
            ephemeral.diffie_hellman(&ack.ephemeral_public_key)?,
            true,
        )?);

        if should_gate_peer_activation(&shared_for_result) {
            activate_peer(&shared_for_result, &pending_key_for_result, &remote_node_id).await;
        }
        if should_gate_peer_activation(&shared_for_result) {
            info!(
                peer_addr = %remote_addr,
                peer_id = %remote_node_id,
                "encrypted handshake done, peer is connected"
            );
        } else {
            info!(
                peer_addr = %remote_addr,
                peer_id = %remote_node_id,
                "plain handshake done, peer is connected"
            );
        }
        run_session(
            shared_for_result,
            stream,
            Some(remote_node_id),
            Some(remote_addr),
            ack.clipboard,
            Some(session_crypto),
        )
        .await
    }
    .await;

    if should_gate_peer_activation(&shared) && result.is_err() {
        remove_pending_peer(&shared, &pending_key).await;
    }
    result
}

async fn handle_incoming(
    shared: Shared,
    mut stream: TcpStream,
    accepted_addr: SocketAddr,
) -> Result<()> {
    let remote_addr = accepted_addr.to_string();
    info!(peer_addr = %remote_addr, "peer connected over TCP");
    if should_gate_peer_activation(&shared) && !mark_pending_peer(&shared, &remote_addr).await {
        return Ok(());
    }

    let shared_for_result = shared.clone();
    let remote_addr_for_result = remote_addr.clone();
    let result = async move {
        let (msg_type, payload) = transport::read_frame(&mut stream).await?;
        match msg_type {
            MSG_LIST_PEERS => {
                if should_gate_peer_activation(&shared_for_result) {
                    remove_pending_peer(&shared_for_result, &remote_addr_for_result).await;
                }
                return handle_list_peers(shared_for_result, stream).await;
            }
            MSG_CONNECT_PEER => {
                if should_gate_peer_activation(&shared_for_result) {
                    remove_pending_peer(&shared_for_result, &remote_addr_for_result).await;
                }
                return handle_connect_peer(shared_for_result, stream, payload).await;
            }
            _ => {}
        }
        if msg_type != MSG_INITIATE {
            return Err(anyhow!("expected initiate"));
        }
        let init = Initiate::decode(payload.as_slice())?;
        verify_peer_handshake(
            &init.node_id,
            &init.public_key,
            &init.ephemeral_public_key,
            &init.handshake_signature,
        )?;
        let ephemeral = EphemeralKeypair::generate();
        let ack = build_ack(
            &shared_for_result,
            &init,
            &remote_addr_for_result,
            &ephemeral,
        )
        .await?;
        transport::write_message(&mut stream, MSG_INITIATE_ACK, &ack).await?;
        if !ack.accepted {
            return Ok(());
        }
        let session_crypto = Arc::new(SessionCrypto::from_shared_secret(
            ephemeral.diffie_hellman(&init.ephemeral_public_key)?,
            false,
        )?);
        if should_gate_peer_activation(&shared_for_result) {
            activate_peer(&shared_for_result, &remote_addr_for_result, &init.node_id).await;
        }
        if should_gate_peer_activation(&shared_for_result) {
            info!(
                peer_addr = %remote_addr_for_result,
                peer_id = %init.node_id,
                "encrypted handshake done, peer is connected"
            );
        } else {
            info!(
                peer_addr = %remote_addr_for_result,
                peer_id = %init.node_id,
                "plain handshake done, peer is connected"
            );
        }
        run_session(
            shared_for_result,
            stream,
            Some(init.node_id),
            Some(remote_addr_for_result),
            init.clipboard,
            Some(session_crypto),
        )
        .await
    }
    .await;

    if should_gate_peer_activation(&shared) && result.is_err() {
        remove_pending_peer(&shared, &remote_addr).await;
    }
    result
}

async fn handle_list_peers(shared: Shared, mut stream: TcpStream) -> Result<()> {
    let state = shared.state.lock().await;
    let active: HashSet<String> = shared.peers.lock().await.keys().cloned().collect();
    let peers = state
        .peers
        .values()
        .map(|peer| PeerInfo {
            node_id: peer.node_id.clone(),
            device_name: peer.device_name.clone(),
            addr: peer.last_known_ip.clone(),
            capabilities_bits: 0,
            connected: active.contains(&peer.node_id),
        })
        .collect();
    transport::write_message(
        &mut stream,
        MSG_LIST_PEERS_RESPONSE,
        &ListPeersResponse { peers },
    )
    .await
}

async fn handle_connect_peer(
    shared: Shared,
    mut stream: TcpStream,
    payload: Vec<u8>,
) -> Result<()> {
    let request = ConnectPeerRequest::decode(payload.as_slice())?;
    let target = resolve_connect_target(&shared.config, &request.target)?;
    let response = match TcpStream::connect(&target).await {
        Ok(peer_stream) => {
            let addr = peer_stream
                .peer_addr()
                .map(|addr| addr.to_string())
                .unwrap_or_else(|_| target.clone());
            spawn_outgoing_session(shared, peer_stream, None, None, addr.clone());
            ConnectPeerResponse {
                accepted: true,
                message: format!("connection attempt started for {target}"),
                addr,
            }
        }
        Err(err) => ConnectPeerResponse {
            accepted: false,
            message: format!("failed to connect to {target}: {err}"),
            addr: target,
        },
    };
    transport::write_message(&mut stream, MSG_CONNECT_PEER_RESPONSE, &response).await
}

async fn run_session(
    shared: Shared,
    stream: TcpStream,
    remote_node_id: Option<String>,
    remote_addr: Option<String>,
    remote_summary: Option<ClipboardSummary>,
    session_crypto: Option<Arc<SessionCrypto>>,
) -> Result<()> {
    let remote_node_id = remote_node_id.unwrap_or_else(|| "unknown".to_string());
    let remote_addr = remote_addr.unwrap_or_else(|| "unknown".to_string());
    let (tx, mut rx) = mpsc::channel::<OutboundMessage>(32);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let last_keepalive = Arc::new(Mutex::new(Instant::now()));
    let reconnect_needed = Arc::new(AtomicBool::new(false));
    if let Some(old_session) = shared.peers.lock().await.insert(
        remote_node_id.clone(),
        PeerSession {
            addr: remote_addr.clone(),
            sender: tx,
            shutdown: shutdown_tx.clone(),
        },
    ) {
        let _ = old_session.shutdown.send(true);
        info!(
            peer = %remote_node_id,
            old_peer_addr = %old_session.addr,
            new_peer_addr = %remote_addr,
            "replaced existing peer session with newer connection"
        );
    }

    if should_send_initial(&shared, remote_summary.as_ref()).await {
        if let Some(snapshot) = shared.snapshot.lock().await.clone() {
            let message = outbound_for_snapshot(&snapshot);
            if let Some(session) = shared.peers.lock().await.get(&remote_node_id).cloned() {
                log_outbound(&remote_node_id, &session.addr, &message);
                let _ = session.sender.send(message).await;
            }
        }
    }

    let (mut reader, mut writer) = stream.into_split();
    let mut write_shutdown_rx = shutdown_rx.clone();
    let write_shutdown_tx = shutdown_tx.clone();
    let writer_crypto = session_crypto.clone();
    let writer_last_keepalive = last_keepalive.clone();
    let writer_reconnect_needed = reconnect_needed.clone();
    let writer_remote_node_id = remote_node_id.clone();
    let writer_remote_addr = remote_addr.clone();
    let writer_control = shared.control.clone();
    let mut write_task = tokio::spawn(async move {
        let mut keepalive_ticker = time::interval_at(
            time::Instant::now() + KEEPALIVE_INTERVAL,
            KEEPALIVE_INTERVAL,
        );
        loop {
            tokio::select! {
                changed = write_shutdown_rx.changed() => {
                    if changed.is_ok() && *write_shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = keepalive_ticker.tick() => {
                    let elapsed = writer_last_keepalive.lock().await.elapsed();
                    if elapsed >= KEEPALIVE_TIMEOUT {
                        warn!(
                            peer = %writer_remote_node_id,
                            peer_addr = %writer_remote_addr,
                            elapsed_secs = elapsed.as_secs(),
                            "peer keepalive timed out"
                        );
                        writer_reconnect_needed.store(true, Ordering::SeqCst);
                        let _ = write_shutdown_tx.send(true);
                        break;
                    }
                    if let Err(err) = write_outbound_message(&mut writer, OutboundMessage::KeepAlive, writer_crypto.as_deref()).await {
                        warn!(
                            peer = %writer_remote_node_id,
                            peer_addr = %writer_remote_addr,
                            "failed to send keepalive to peer: {err:#}"
                        );
                        writer_reconnect_needed.store(true, Ordering::SeqCst);
                        let _ = write_shutdown_tx.send(true);
                        break;
                    }
                }
                maybe_message = rx.recv() => {
                    let Some(message) = maybe_message else {
                        break;
                    };
                    if let Err(err) = write_if_syncing(&writer_control, &mut writer, message, writer_crypto.as_deref()).await {
                        warn!(
                            peer = %writer_remote_node_id,
                            peer_addr = %writer_remote_addr,
                            "failed to send message to peer: {err:#}"
                        );
                        writer_reconnect_needed.store(true, Ordering::SeqCst);
                        let _ = write_shutdown_tx.send(true);
                        break;
                    }
                }
            }
        }
    });

    let shared_reader = shared.clone();
    let remote_for_cleanup = remote_node_id.clone();
    let remote_for_reader = remote_node_id.clone();
    let remote_addr_for_cleanup = remote_addr.clone();
    let remote_addr_for_reader = remote_addr.clone();
    let mut read_shutdown_rx = shutdown_rx.clone();
    let read_shutdown_tx = shutdown_tx.clone();
    let reader_crypto = session_crypto.clone();
    let reader_last_keepalive = last_keepalive.clone();
    let reader_reconnect_needed = reconnect_needed.clone();
    let mut read_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                changed = read_shutdown_rx.changed() => {
                    if changed.is_ok() && *read_shutdown_rx.borrow() {
                        break;
                    }
                }
                read = async {
                    let version = reader.read_u8().await?;
                    let msg_type = reader.read_u8().await?;
                    let len = reader.read_u32().await? as usize;
                    let mut payload = vec![0; len];
                    reader.read_exact(&mut payload).await?;
                    let payload = if let Some(crypto) = reader_crypto.as_deref() {
                        crypto.decrypt(msg_type, &payload)?
                    } else {
                        payload
                    };
                    Ok::<_, anyhow::Error>((version, msg_type, payload))
                } => {
                    let (version, msg_type, payload) = match read {
                        Ok(frame) => frame,
                        Err(err) => {
                            warn!(
                                peer = %remote_for_reader,
                                peer_addr = %remote_addr_for_reader,
                                "failed to read from peer: {err:#}"
                            );
                            reader_reconnect_needed.store(true, Ordering::SeqCst);
                            let _ = read_shutdown_tx.send(true);
                            return Err(err);
                        }
                    };
                    if version != PROTOCOL_VERSION {
                        return Err(anyhow!("unsupported protocol version"));
                    }
                    match msg_type {
                        MSG_KEEP_ALIVE => {
                            *reader_last_keepalive.lock().await = Instant::now();
                            debug!(peer_addr = %remote_addr_for_reader, "got peer keepalive");
                        }
                        MSG_CLIPBOARD_OFFER => {
                            let offer = ClipboardOffer::decode(payload.as_slice())?;
                            handle_clipboard_offer(shared_reader.clone(), &remote_for_reader, &remote_addr_for_reader, offer).await?;
                        }
                        MSG_CLIPBOARD_FETCH => {
                            let fetch = ClipboardFetch::decode(payload.as_slice())?;
                            handle_clipboard_fetch(shared_reader.clone(), &remote_for_reader, &remote_addr_for_reader, fetch).await?;
                        }
                        MSG_CLIPBOARD_DATA => {
                            let data = ClipboardData::decode(payload.as_slice())?;
                            handle_clipboard_data(shared_reader.clone(), &remote_addr_for_reader, data).await?;
                        }
                        MSG_ERROR => {
                            let err = ErrorMessage::decode(payload.as_slice())?;
                            warn!("peer error {}: {}", err.code, err.message);
                        }
                        _ => warn!("got unknown message type {}, skipping", msg_type),
                    }
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    });

    let write_finished = tokio::select! {
        result = &mut write_task => {
            if let Err(err) = result {
                warn!(
                    peer = %remote_for_cleanup,
                    peer_addr = %remote_addr_for_cleanup,
                    "peer session writer task failed: {err:#}"
                );
                reconnect_needed.store(true, Ordering::SeqCst);
            }
            let _ = shutdown_tx.send(true);
            true
        }
        result = &mut read_task => {
            match result {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    warn!(
                        peer = %remote_for_cleanup,
                        peer_addr = %remote_addr_for_cleanup,
                        "peer session reader stopped: {err:#}"
                    );
                    reconnect_needed.store(true, Ordering::SeqCst);
                }
                Err(err) => {
                    warn!(
                        peer = %remote_for_cleanup,
                        peer_addr = %remote_addr_for_cleanup,
                        "peer session reader task failed: {err:#}"
                    );
                    reconnect_needed.store(true, Ordering::SeqCst);
                }
            }
            let _ = shutdown_tx.send(true);
            false
        }
    };
    if write_finished {
        let _ = read_task.await;
    } else {
        let _ = write_task.await;
    }
    let mut peers = shared.peers.lock().await;
    let should_remove = peers
        .get(&remote_for_cleanup)
        .map(|session| session.addr == remote_addr_for_cleanup)
        .unwrap_or(false);
    if should_remove {
        peers.remove(&remote_for_cleanup);
    }
    drop(peers);

    if should_remove && reconnect_needed.load(Ordering::SeqCst) {
        spawn_reconnect_peer(shared, remote_for_cleanup, remote_addr_for_cleanup);
    }
    Ok(())
}

async fn handle_clipboard_offer(
    shared: Shared,
    remote_node_id: &str,
    remote_addr: &str,
    offer: ClipboardOffer,
) -> Result<()> {
    if *shared.control.paused.lock().await {
        return Ok(());
    }
    info!(peer_addr = %remote_addr, content_type = %offer.content_type, "got clipboard offer");

    if offer.content_type != CONTENT_TYPE_IMAGE_RGBA {
        return Ok(());
    }

    let local = shared.snapshot.lock().await.clone();
    if !sync::should_accept_remote(
        local.as_ref(),
        &offer.content_hash,
        offer.content_size,
        offer.age_ms,
        shared.config.conflict_window_ms,
    ) {
        info!(
            peer_addr = %remote_addr,
            "skipping clipboard offer due to local conflict rules"
        );
        return Ok(());
    }

    if let Some(session) = shared.peers.lock().await.get(remote_node_id).cloned() {
        let fetch = sync::make_fetch(&offer.content_hash);
        log_outbound(
            remote_node_id,
            &session.addr,
            &OutboundMessage::Fetch(fetch.clone()),
        );
        let _ = session.sender.send(OutboundMessage::Fetch(fetch)).await;
    }

    Ok(())
}

fn spawn_reconnect_peer(shared: Shared, remote_node_id: String, remote_addr: String) {
    info!(
        peer = %remote_node_id,
        peer_addr = %remote_addr,
        "trying to rebuild peer connection"
    );

    tokio::spawn(async move {
        match TcpStream::connect(&remote_addr).await {
            Ok(stream) => {
                let peer_addr = stream
                    .peer_addr()
                    .map(|addr| addr.to_string())
                    .unwrap_or_else(|_| remote_addr.clone());
                spawn_outgoing_session(shared, stream, Some(remote_node_id), None, peer_addr);
            }
            Err(err) => {
                warn!(
                    peer = %remote_node_id,
                    peer_addr = %remote_addr,
                    "failed to reconnect to peer: {err:#}"
                );
            }
        }
    });
}

async fn handle_clipboard_fetch(
    shared: Shared,
    remote_node_id: &str,
    remote_addr: &str,
    fetch: ClipboardFetch,
) -> Result<()> {
    if *shared.control.paused.lock().await {
        return Ok(());
    }
    info!(peer_addr = %remote_addr, "got clipboard fetch request");

    let snapshot = shared.snapshot.lock().await.clone();
    let Some(snapshot) = snapshot else {
        return Ok(());
    };
    if snapshot.hash != fetch.content_hash {
        return Ok(());
    }

    if let Some(session) = shared.peers.lock().await.get(remote_node_id).cloned() {
        let data = snapshot.data();
        log_outbound(
            remote_node_id,
            &session.addr,
            &OutboundMessage::Data(data.clone()),
        );
        let _ = session.sender.send(OutboundMessage::Data(data)).await;
    }

    Ok(())
}

async fn handle_clipboard_data(
    shared: Shared,
    remote_addr: &str,
    data: ClipboardData,
) -> Result<()> {
    let paused = shared.control.paused.lock().await;
    if *paused || shared.control.pause_requested.load(Ordering::SeqCst) {
        return Ok(());
    }
    info!(peer_addr = %remote_addr, content_type = %data.content_type, "got clipboard update");
    if data.content.len() > DEFAULT_MAX_CLIPBOARD_BYTES {
        warn!(
            size = data.content.len(),
            limit = DEFAULT_MAX_CLIPBOARD_BYTES,
            "rejecting clipboard update because it is too large"
        );
        return Ok(());
    }

    let Some(content) = sync::content_from_wire(
        &data.content_type,
        data.image_width,
        data.image_height,
        data.content,
    ) else {
        warn!(content_type = %data.content_type, "rejecting clipboard update: unsupported content type");
        return Ok(());
    };

    let calculated_hash = sync::hash_content(&content);
    if calculated_hash != data.content_hash {
        warn!(
            advertised_hash = %data.content_hash,
            calculated_hash = %calculated_hash,
            "rejecting clipboard update: hash check failed"
        );
        return Ok(());
    }

    let local = shared.snapshot.lock().await.clone();
    if !sync::should_accept_remote(
        local.as_ref(),
        &data.content_hash,
        data.content_size,
        data.age_ms,
        shared.config.conflict_window_ms,
    ) {
        info!("skipping clipboard update due to local conflict rules");
        return Ok(());
    }

    clipboard::write(&content)?;
    let snapshot = sync::snapshot_from_content(content);
    info!(
        hash = %snapshot.hash,
        size = snapshot.size,
        content_type = snapshot.content_type(),
        "applied remote clipboard update locally"
    );
    *shared.suppress.lock().await = Some(sync::make_suppress(
        snapshot.hash.clone(),
        shared.config.suppress_window_ms,
    ));
    *shared.snapshot.lock().await = Some(snapshot);
    Ok(())
}

async fn build_initiate(shared: &Shared, ephemeral: &EphemeralKeypair) -> Result<Initiate> {
    let state = shared.state.lock().await;
    Ok(Initiate {
        node_id: state.identity.node_id.to_string(),
        device_name: shared.config.device_name.clone(),
        protocol_version: 1,
        capabilities_bits: local_capabilities_bits() as u32,
        clipboard: shared.snapshot.lock().await.as_ref().map(|s| s.summary()),
        public_key: state.identity.public_key.clone(),
        ephemeral_public_key: ephemeral.public_hex(),
        handshake_signature: crypto::sign_handshake(
            &state.identity.private_key,
            &state.identity.node_id.to_string(),
            &state.identity.public_key,
            &ephemeral.public_hex(),
        )?,
    })
}

async fn build_ack(
    shared: &Shared,
    init: &Initiate,
    remote_addr: &str,
    ephemeral: &EphemeralKeypair,
) -> Result<InitiateAck> {
    let (accepted, reason) = evaluate_incoming_peer(shared, init, remote_addr).await?;
    let state = shared.state.lock().await;
    Ok(InitiateAck {
        accepted,
        reason,
        selected_protocol_version: 1,
        capabilities_bits: local_capabilities_bits() as u32,
        clipboard: shared.snapshot.lock().await.as_ref().map(|s| s.summary()),
        node_id: state.identity.node_id.to_string(),
        device_name: shared.config.device_name.clone(),
        public_key: state.identity.public_key.clone(),
        ephemeral_public_key: ephemeral.public_hex(),
        handshake_signature: crypto::sign_handshake(
            &state.identity.private_key,
            &state.identity.node_id.to_string(),
            &state.identity.public_key,
            &ephemeral.public_hex(),
        )?,
    })
}

async fn should_send_initial(shared: &Shared, remote: Option<&ClipboardSummary>) -> bool {
    let local = shared.snapshot.lock().await;
    let Some(local) = local.as_ref() else {
        return false;
    };
    let Some(remote) = remote else {
        return true;
    };
    if local.hash == remote.content_hash {
        return false;
    }
    remote.age_ms + shared.config.conflict_window_ms < local.updated_at.elapsed().as_millis() as u64
}

fn initial_snapshot() -> Result<Option<ClipboardSnapshot>> {
    let content = match clipboard::read()? {
        Some(content) => content,
        None => return Ok(None),
    };
    Ok(Some(sync::snapshot_from_content(content)))
}

fn outbound_for_snapshot(snapshot: &ClipboardSnapshot) -> OutboundMessage {
    match snapshot.content {
        ClipboardContent::Text(_) => OutboundMessage::Data(snapshot.data()),
        ClipboardContent::Image(_) => OutboundMessage::Offer(snapshot.offer()),
    }
}

async fn evaluate_incoming_peer(
    shared: &Shared,
    init: &Initiate,
    remote_addr: &str,
) -> Result<(bool, String)> {
    match effective_encryption_mode(shared) {
        EncryptionMode::Off => Ok((true, String::new())),
        EncryptionMode::Enforce if shared.setup_mode => {
            let mut state = shared.state.lock().await;
            let is_new = state.trust_peer(&init.node_id, &init.public_key)?;
            if is_new {
                info!(
                    peer = %init.node_id,
                    peer_addr = %remote_addr,
                    "trusted peer was enrolled during setup"
                );
            }
            Ok((true, String::new()))
        }
        EncryptionMode::Enforce => {
            let state = shared.state.lock().await;
            if state.verify_peer(&init.node_id, &init.public_key) {
                Ok((true, String::new()))
            } else {
                warn!(
                    peer = %init.node_id,
                    peer_addr = %remote_addr,
                    "blocked untrusted peer in enforce mode"
                );
                Ok((
                    false,
                    "peer is not trusted; run encrypt setup first".to_string(),
                ))
            }
        }
    }
}

fn effective_encryption_mode(shared: &Shared) -> EncryptionMode {
    shared.config.encryption.clone()
}

fn should_gate_peer_activation(shared: &Shared) -> bool {
    matches!(effective_encryption_mode(shared), EncryptionMode::Enforce)
}

async fn mark_pending_peer(shared: &Shared, key: &str) -> bool {
    let mut pending = shared.pending_peers.lock().await;
    pending.insert(key.to_string())
}

async fn remove_pending_peer(shared: &Shared, key: &str) {
    shared.pending_peers.lock().await.remove(key);
}

async fn activate_peer(shared: &Shared, pending_key: &str, active_key: &str) {
    let mut pending = shared.pending_peers.lock().await;
    pending.remove(pending_key);
    if pending_key != active_key {
        pending.remove(active_key);
    }
}

fn verify_peer_handshake(
    node_id: &str,
    public_key: &str,
    ephemeral_public_key: &str,
    handshake_signature: &str,
) -> Result<()> {
    crypto::verify_handshake_signature(
        public_key,
        node_id,
        public_key,
        ephemeral_public_key,
        handshake_signature,
    )
}

fn log_outbound(_peer: &str, peer_addr: &str, message: &OutboundMessage) {
    match message {
        OutboundMessage::Offer(offer) => info!(
            peer_addr = %peer_addr,
            content_type = %offer.content_type,
            "sending clipboard offer to peer"
        ),
        OutboundMessage::Fetch(_fetch) => info!(
            peer_addr = %peer_addr,
            "asking peer to send clipboard data"
        ),
        OutboundMessage::Data(data) => info!(
            peer_addr = %peer_addr,
            content_type = %data.content_type,
            "sending clipboard update to peer"
        ),
        OutboundMessage::KeepAlive => debug!(
            peer_addr = %peer_addr,
            "sending keepalive to peer"
        ),
    }
}

async fn write_outbound_message(
    writer: &mut OwnedWriteHalf,
    message: OutboundMessage,
    session_crypto: Option<&SessionCrypto>,
) -> Result<()> {
    let (msg_type, payload) = match message {
        OutboundMessage::Offer(offer) => (MSG_CLIPBOARD_OFFER, offer.encode_to_vec()),
        OutboundMessage::Fetch(fetch) => (MSG_CLIPBOARD_FETCH, fetch.encode_to_vec()),
        OutboundMessage::Data(data) => (MSG_CLIPBOARD_DATA, data.encode_to_vec()),
        OutboundMessage::KeepAlive => (MSG_KEEP_ALIVE, Vec::new()),
    };
    let payload = if let Some(crypto) = session_crypto {
        crypto.encrypt(msg_type, &payload)?
    } else {
        payload
    };
    if payload.len() > u32::MAX as usize {
        return Err(anyhow!("payload too large"));
    }
    writer.write_u8(PROTOCOL_VERSION).await?;
    writer.write_u8(msg_type).await?;
    writer.write_u32(payload.len() as u32).await?;
    writer.write_all(&payload).await?;
    Ok(())
}

async fn write_if_syncing(
    control: &SyncControl,
    writer: &mut OwnedWriteHalf,
    message: OutboundMessage,
    crypto: Option<&SessionCrypto>,
) -> Result<()> {
    if !control.interactive {
        return write_outbound_message(writer, message, crypto).await;
    }
    let paused = control.paused.lock().await;
    if (*paused || control.pause_requested.load(Ordering::SeqCst))
        && !matches!(message, OutboundMessage::KeepAlive)
    {
        return Ok(());
    }
    // Bound GUI pause confirmation without changing the headless daemon's transfer policy.
    time::timeout(
        Duration::from_secs(30),
        write_outbound_message(writer, message, crypto),
    )
    .await
    .map_err(|_| anyhow!("peer write timed out"))?
}

fn configured_port(cfg: &AppConfig) -> Result<u16> {
    cfg.listen_addr
        .rsplit(':')
        .next()
        .ok_or_else(|| anyhow!("invalid listen_addr {}", cfg.listen_addr))?
        .parse()
        .map_err(|e| anyhow!("invalid listen port: {e}"))
}

fn resolve_connect_target(cfg: &AppConfig, target: &str) -> Result<String> {
    let target = target.trim();
    if target.is_empty() {
        return Err(anyhow!("empty connect target"));
    }

    if target.starts_with('[') || target.matches(':').count() == 1 {
        return Ok(target.to_string());
    }

    let port = configured_port(cfg)?;
    Ok(format!("{target}:{port}"))
}

#[cfg(test)]
mod tray_control_tests {
    use super::*;

    #[test]
    fn rescan_excludes_self_and_duplicate_device_announcements() {
        let peer = |id: &str, port| DiscoveredPeer {
            node_id: id.into(),
            device_name: id.into(),
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            capabilities_bits: 0,
        };
        let peers = unique_remote_peers(
            vec![
                peer("local", 1),
                peer("remote-a", 2),
                peer("remote-a", 3),
                peer("remote-b", 4),
            ],
            "local",
        );
        assert_eq!(peers.len(), 2);
        assert_eq!(peers[0].node_id, "remote-a");
        assert_eq!(peers[0].addr.port(), 2);
        assert_eq!(peers[1].node_id, "remote-b");
    }

    #[tokio::test]
    async fn discovery_connect_opens_a_real_tcp_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stream = connect_discovered_peer(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (_, remote) = listener.accept().await.unwrap();
        assert_eq!(stream.local_addr().unwrap(), remote);
    }

    #[tokio::test]
    async fn discovery_connect_reports_unreachable_device() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let error = connect_discovered_peer(addr).await.unwrap_err();
        assert!(error.to_string().contains(&addr.to_string()));
    }

    #[tokio::test]
    async fn pause_blocks_clipboard_frames_but_preserves_keepalive_and_resume() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut reader = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let (_, mut writer) = stream.into_split();
        let control = SyncControl::for_tray();
        let snapshot = sync::snapshot_from_content(ClipboardContent::Text("test clipboard".into()));
        control.set_paused(true).await;
        for message in [
            OutboundMessage::Data(snapshot.data()),
            OutboundMessage::Offer(snapshot.offer()),
            OutboundMessage::Fetch(sync::make_fetch(&snapshot.hash)),
        ] {
            write_if_syncing(&control, &mut writer, message, None)
                .await
                .unwrap();
        }
        write_if_syncing(&control, &mut writer, OutboundMessage::KeepAlive, None)
            .await
            .unwrap();
        let (kind, payload) = transport::read_frame(&mut reader).await.unwrap();
        assert_eq!(kind, MSG_KEEP_ALIVE);
        assert!(payload.is_empty());
        assert!(time::timeout(Duration::from_millis(30), reader.read_u8())
            .await
            .is_err());

        control.set_paused(false).await;
        assert!(control.resumed.load(Ordering::SeqCst));
        write_if_syncing(
            &control,
            &mut writer,
            OutboundMessage::Data(snapshot.data()),
            None,
        )
        .await
        .unwrap();
        let (kind, payload) = transport::read_frame(&mut reader).await.unwrap();
        assert_eq!(kind, MSG_CLIPBOARD_DATA);
        assert_eq!(
            ClipboardData::decode(payload.as_slice()).unwrap().content,
            b"test clipboard"
        );
    }

    #[tokio::test]
    async fn pause_waits_for_an_in_progress_clipboard_operation() {
        let control = SyncControl::for_tray();
        let guard = control.paused.lock().await;
        let clone = control.clone();
        let task = tokio::spawn(async move {
            clone.set_paused(true).await;
        });
        tokio::task::yield_now().await;
        assert!(!task.is_finished());
        assert!(control.pause_requested.load(Ordering::SeqCst));
        drop(guard);
        task.await.unwrap();
        assert!(*control.paused.lock().await);
    }
}
