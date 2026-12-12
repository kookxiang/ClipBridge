use std::{
    collections::{HashMap, HashSet},
    fs,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
};

use anyhow::{anyhow, Context, Result};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot, Mutex};

use crate::state::TrustedPeerEntry;

#[derive(Debug)]
#[cfg_attr(not(feature = "tray"), allow(dead_code))]
pub struct TrustRequest {
    pub node_id: String,
    pub device_name: String,
    pub ip: IpAddr,
    pub fingerprint: String,
    pub previous_fingerprint: Option<String>,
    pub response: oneshot::Sender<bool>,
}

#[derive(Debug)]
#[cfg_attr(not(feature = "tray"), allow(dead_code))]
pub enum TrustEvent {
    Request(TrustRequest),
    Error(String),
}

struct Decisions {
    trusted: HashMap<String, TrustedPeerEntry>,
    rejected_ips: HashSet<IpAddr>,
}

pub struct TrustManager {
    decisions: Mutex<Decisions>,
    // Serialize prompts and their persistence. A waiting duplicate rechecks the decision.
    approval: Mutex<()>,
    path: PathBuf,
    events: Option<mpsc::Sender<TrustEvent>>,
}

impl TrustManager {
    pub fn new(
        trusted: HashMap<String, TrustedPeerEntry>,
        path: PathBuf,
        events: Option<mpsc::Sender<TrustEvent>>,
    ) -> Self {
        Self {
            decisions: Mutex::new(Decisions {
                trusted,
                rejected_ips: HashSet::new(),
            }),
            approval: Mutex::new(()),
            path,
            events,
        }
    }

    fn decision(
        decisions: &Decisions,
        ip: IpAddr,
        node_id: &str,
        public_key: &str,
    ) -> Option<bool> {
        if decisions
            .trusted
            .get(node_id)
            .is_some_and(|entry| entry.public_key.eq_ignore_ascii_case(public_key))
        {
            Some(true)
        } else if decisions.rejected_ips.contains(&ip) {
            Some(false)
        } else {
            None
        }
    }

    /// Call only after verifying the remote handshake signature. No clipboard frames
    /// may be exchanged until this returns true.
    pub async fn authorize(
        &self,
        remote: SocketAddr,
        node_id: &str,
        device_name: &str,
        public_key: &str,
    ) -> Result<bool> {
        let public_bytes = hex::decode(public_key).context("invalid identity public key")?;
        anyhow::ensure!(
            public_bytes.len() == 32,
            "invalid identity public key length"
        );
        let public_key = hex::encode(&public_bytes);
        let ip = remote.ip().to_canonical();
        {
            let decisions = self.decisions.lock().await;
            if let Some(allowed) = Self::decision(&decisions, ip, node_id, &public_key) {
                return Ok(allowed);
            }
        }
        let _approval = self.approval.lock().await;
        let previous_fingerprint = {
            let decisions = self.decisions.lock().await;
            if let Some(allowed) = Self::decision(&decisions, ip, node_id, &public_key) {
                return Ok(allowed);
            }
            decisions
                .trusted
                .get(node_id)
                .and_then(|entry| hex::decode(&entry.public_key).ok())
                .map(|bytes| hex::encode(Sha256::digest(bytes)))
        };
        let events = self.events.as_ref().ok_or_else(|| {
            anyhow!("unknown peer {node_id} ({ip}); approve it using the tray interface first")
        })?;
        let (response, answer) = oneshot::channel();
        events
            .send(TrustEvent::Request(TrustRequest {
                node_id: node_id.to_string(),
                device_name: device_name.to_string(),
                ip,
                fingerprint: hex::encode(Sha256::digest(&public_bytes)),
                previous_fingerprint,
                response,
            }))
            .await
            .map_err(|_| anyhow!("trust dialog is unavailable"))?;
        let allowed = answer
            .await
            .map_err(|_| anyhow!("trust dialog was interrupted"))?;
        let mut decisions = self.decisions.lock().await;
        if !allowed {
            decisions.rejected_ips.insert(ip);
            tracing::info!(peer = node_id, peer_ip = %ip, "user rejected peer for this process");
            return Ok(false);
        }

        let mut trusted = decisions.trusted.clone();
        trusted.insert(
            node_id.to_string(),
            TrustedPeerEntry {
                node_id: node_id.to_string(),
                public_key,
            },
        );
        // Publish the in-memory trust only after the file was successfully replaced.
        if let Err(err) = self.save(&trusted) {
            let message = format!("无法保存设备信任，连接未获允许：{err:#}");
            let _ = events.try_send(TrustEvent::Error(message));
            return Err(err);
        }
        decisions.trusted = trusted;
        tracing::info!(peer = node_id, peer_ip = %ip, "user approved and saved trusted peer");
        Ok(true)
    }

    fn save(&self, trusted: &HashMap<String, TrustedPeerEntry>) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = self
            .path
            .with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
        fs::write(&temporary, serde_json::to_vec_pretty(trusted)?)?;
        fs::rename(temporary, &self.path).context("failed to replace trusted peers file")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::{
        task::JoinHandle,
        time::{timeout, Duration},
    };

    // Public identity fixtures only. These tests never load or create a local identity.
    const PUBLIC_A: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const PUBLIC_B: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";

    fn attempt(
        manager: &Arc<TrustManager>,
        remote: &str,
        id: &str,
        public_key: &str,
    ) -> JoinHandle<Result<bool>> {
        let manager = manager.clone();
        let remote = remote.parse().unwrap();
        let id = id.to_string();
        let public_key = public_key.to_string();
        tokio::spawn(async move {
            manager
                .authorize(remote, &id, "测试设备", &public_key)
                .await
        })
    }

    async fn request(events: &mut mpsc::Receiver<TrustEvent>) -> TrustRequest {
        match timeout(Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap()
        {
            TrustEvent::Request(request) => request,
            TrustEvent::Error(error) => panic!("unexpected error: {error}"),
        }
    }

    async fn result(task: JoinHandle<Result<bool>>) -> Result<bool> {
        timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
    }

    fn saved(path: &std::path::Path) -> HashMap<String, TrustedPeerEntry> {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn approval_is_required_then_persisted_and_reused_after_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("trusted_peers.json");
        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(
            HashMap::new(),
            path.clone(),
            Some(events),
        ));
        let task = attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_A);
        let prompt = request(&mut receiver).await;
        assert_eq!(prompt.ip.to_string(), "192.0.2.1");
        assert_eq!(prompt.node_id, "peer-a");
        assert_eq!(prompt.device_name, "测试设备");
        assert_eq!(
            prompt.fingerprint,
            hex::encode(Sha256::digest(hex::decode(PUBLIC_A).unwrap()))
        );
        assert!(!task.is_finished());
        assert!(!path.exists());
        prompt.response.send(true).unwrap();
        assert!(result(task).await.unwrap());
        assert_eq!(saved(&path)["peer-a"].public_key, PUBLIC_A);
        assert!(
            result(attempt(&manager, "192.0.2.1:2000", "peer-a", PUBLIC_A))
                .await
                .unwrap()
        );
        assert!(receiver.try_recv().is_err());
        let other = attempt(&manager, "192.0.2.2:2000", "peer-b", PUBLIC_B);
        request(&mut receiver).await.response.send(true).unwrap();
        assert!(result(other).await.unwrap());
        assert_eq!(saved(&path).len(), 2);
        assert_eq!(saved(&path)["peer-a"].public_key, PUBLIC_A);
        let restarted = Arc::new(TrustManager::new(saved(&path), path, None));
        assert!(
            result(attempt(&restarted, "192.0.2.9:3000", "peer-a", PUBLIC_A))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn concurrent_approvals_for_the_same_identity_show_one_prompt() {
        let directory = tempfile::tempdir().unwrap();
        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(
            HashMap::new(),
            directory.path().join("trusted.json"),
            Some(events),
        ));
        let first = attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_A);
        let second = attempt(&manager, "192.0.2.1:2000", "peer-a", PUBLIC_A);
        request(&mut receiver).await.response.send(true).unwrap();
        assert!(result(first).await.unwrap());
        assert!(result(second).await.unwrap());
        assert!(receiver.try_recv().is_err());
    }

    #[tokio::test]
    async fn rejection_suppresses_concurrent_and_later_unknown_identities_from_same_ip_only() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("trusted.json");
        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(
            HashMap::new(),
            path.clone(),
            Some(events),
        ));
        let first = attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_A);
        let concurrent = attempt(&manager, "192.0.2.1:2000", "peer-b", PUBLIC_B);
        request(&mut receiver).await.response.send(false).unwrap();
        assert!(!result(first).await.unwrap());
        assert!(!result(concurrent).await.unwrap());
        assert!(!result(attempt(
            &manager,
            "[::ffff:192.0.2.1]:3000",
            "peer-c",
            PUBLIC_A
        ))
        .await
        .unwrap());
        assert!(receiver.try_recv().is_err());
        assert!(!path.exists());

        let other_ip = attempt(&manager, "192.0.2.2:1000", "peer-b", PUBLIC_B);
        request(&mut receiver).await.response.send(true).unwrap();
        assert!(result(other_ip).await.unwrap());
        assert_eq!(saved(&path).len(), 1);
        assert!(!saved(&path).contains_key("peer-a"));

        // A new process receives only persisted trust, never the previous IP refusals.
        let (events, mut receiver) = mpsc::channel(16);
        let restarted = Arc::new(TrustManager::new(saved(&path), path, Some(events)));
        let task = attempt(&restarted, "192.0.2.1:1000", "peer-a", PUBLIC_A);
        request(&mut receiver).await.response.send(true).unwrap();
        assert!(result(task).await.unwrap());
    }

    #[tokio::test]
    async fn changed_public_key_requires_confirmation_and_rejection_preserves_existing_trust() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("trusted.json");
        let trusted = HashMap::from([(
            "peer-a".into(),
            TrustedPeerEntry {
                node_id: "peer-a".into(),
                public_key: PUBLIC_A.into(),
            },
        )]);
        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(
            trusted.clone(),
            path.clone(),
            Some(events),
        ));
        let task = attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_B);
        let prompt = request(&mut receiver).await;
        assert!(prompt.previous_fingerprint.is_some());
        prompt.response.send(false).unwrap();
        assert!(!result(task).await.unwrap());
        assert!(
            result(attempt(&manager, "192.0.2.1:2000", "peer-a", PUBLIC_A))
                .await
                .unwrap()
        );
        assert!(!path.exists());

        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(trusted, path.clone(), Some(events)));
        let task = attempt(&manager, "192.0.2.1:3000", "peer-a", PUBLIC_B);
        request(&mut receiver).await.response.send(true).unwrap();
        assert!(result(task).await.unwrap());
        assert_eq!(saved(&path)["peer-a"].public_key, PUBLIC_B);
    }

    #[tokio::test]
    async fn persistence_failure_does_not_grant_in_memory_trust() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cannot-replace-directory");
        fs::create_dir(&path).unwrap();
        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(HashMap::new(), path, Some(events)));
        let task = attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_A);
        request(&mut receiver).await.response.send(true).unwrap();
        assert!(result(task).await.is_err());
        assert!(matches!(receiver.recv().await, Some(TrustEvent::Error(_))));
        let task = attempt(&manager, "192.0.2.1:2000", "peer-a", PUBLIC_A);
        request(&mut receiver).await.response.send(false).unwrap();
        assert!(!result(task).await.unwrap());
    }

    #[tokio::test]
    async fn headless_and_interrupted_dialogs_never_enroll_unknown_devices() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("trusted.json");
        let manager = Arc::new(TrustManager::new(HashMap::new(), path.clone(), None));
        assert!(
            result(attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_A))
                .await
                .is_err()
        );
        let (events, mut receiver) = mpsc::channel(16);
        let manager = Arc::new(TrustManager::new(
            HashMap::new(),
            path.clone(),
            Some(events),
        ));
        let task = attempt(&manager, "192.0.2.1:1000", "peer-a", PUBLIC_A);
        drop(request(&mut receiver).await);
        assert!(result(task).await.is_err());
        assert!(!path.exists());
    }
}
