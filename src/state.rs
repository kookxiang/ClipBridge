use std::{collections::HashMap, fs};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use ed25519_dalek::SigningKey;
use rand::rngs::OsRng;
use sha2::{Sha256, Digest};

use crate::config::{identity_path, peers_path, trusted_peers_path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Identity {
    pub node_id: Uuid,
    pub created_at_unix_ms: u64,
    /// Public key in hex format for Ed25519
    pub public_key: String,
    /// Private key in hex format for Ed25519
    pub private_key: String,
    /// SHA256 fingerprint of public key in hex format
    pub fingerprint: String,
    /// Key algorithm identifier
    pub key_algorithm: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeerCacheEntry {
    pub node_id: String,
    pub device_name: String,
    pub last_seen_at_unix_ms: u64,
    pub last_known_ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedPeerEntry {
    pub node_id: String,
    /// Public key in hex format (from remote peer's Identity)
    pub public_key: String,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub identity: Identity,
    pub peers: HashMap<String, PeerCacheEntry>,
    pub trusted_peers: HashMap<String, TrustedPeerEntry>,
}

impl AppState {
    pub fn load() -> Result<Self> {
        Ok(Self {
            identity: load_or_create_identity()?,
            peers: load_peers()?,
            trusted_peers: load_trusted_peers()?,
        })
    }

    pub fn save_peers(&self) -> Result<()> {
        let path = peers_path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_vec_pretty(&self.peers)?)?;
        Ok(())
    }

    pub fn save_trusted_peers(&self) -> Result<()> {
        let path = trusted_peers_path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_vec_pretty(&self.trusted_peers)?)?;
        Ok(())
    }

    pub fn trust_peer(&mut self, node_id: &str, public_key: &str) -> Result<bool> {
        let is_new = !self.trusted_peers.contains_key(node_id);
        self.trusted_peers.insert(
            node_id.to_string(),
            TrustedPeerEntry {
                node_id: node_id.to_string(),
                public_key: public_key.to_string(),
            },
        );
        self.save_trusted_peers()?;
        Ok(is_new)
    }

    #[allow(dead_code)]
    pub fn is_trusted(&self, node_id: &str) -> bool {
        self.trusted_peers.contains_key(node_id)
    }

    pub fn verify_peer(&self, node_id: &str, public_key: &str) -> bool {
        if let Some(entry) = self.trusted_peers.get(node_id) {
            entry.public_key == public_key
        } else {
            false
        }
    }
}

fn load_or_create_identity() -> Result<Identity> {
    let path = identity_path()?;
    if path.exists() {
        return Ok(serde_json::from_slice(&fs::read(path)?)?);
    }

    // Generate Ed25519 keypair
    // SigningKey requires 32 random bytes as seed
    let mut seed = [0u8; 32];
    use rand::RngCore;
    OsRng.fill_bytes(&mut seed);
    let signing_key = SigningKey::from_bytes(&seed);
    let verifying_key = signing_key.verifying_key();

    // Encode keys to hex
    let private_key_hex = hex::encode(signing_key.to_bytes());
    let public_key_hex = hex::encode(verifying_key.to_bytes());

    // Generate fingerprint from public key
    let mut hasher = Sha256::new();
    hasher.update(verifying_key.to_bytes());
    let fingerprint = hex::encode(hasher.finalize());

    let identity = Identity {
        node_id: Uuid::new_v4(),
        created_at_unix_ms: unix_ms(),
        public_key: public_key_hex,
        private_key: private_key_hex,
        fingerprint,
        key_algorithm: "Ed25519".to_string(),
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_vec_pretty(&identity)?)?;
    Ok(identity)
}

fn load_peers() -> Result<HashMap<String, PeerCacheEntry>> {
    let path = peers_path()?;
    if !path.exists() {
        return Ok(HashMap::new());
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn load_trusted_peers() -> Result<HashMap<String, TrustedPeerEntry>> {
    let path = trusted_peers_path()?;
    if !path.exists() {
        return Ok(HashMap::new());
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
