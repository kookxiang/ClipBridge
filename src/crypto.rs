use anyhow::{anyhow, Result};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    ChaCha20Poly1305, Key, Nonce,
};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hkdf::Hkdf;
use rand::rngs::OsRng;
use sha2::Sha256;
use std::sync::atomic::{AtomicU64, Ordering};
use x25519_dalek::{EphemeralSecret, PublicKey as X25519PublicKey};

const HANDSHAKE_CONTEXT: &[u8] = b"clipbridge-handshake-v1";
pub struct EphemeralKeypair {
    secret: EphemeralSecret,
    public: X25519PublicKey,
}

impl EphemeralKeypair {
    pub fn generate() -> Self {
        let secret = EphemeralSecret::random_from_rng(OsRng);
        let public = X25519PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn public_hex(&self) -> String {
        hex::encode(self.public.as_bytes())
    }

    pub fn diffie_hellman(self, remote_public_hex: &str) -> Result<[u8; 32]> {
        let bytes = decode_fixed_hex::<32>(remote_public_hex, "ephemeral public key")?;
        let remote = X25519PublicKey::from(bytes);
        Ok(self.secret.diffie_hellman(&remote).to_bytes())
    }
}

pub fn sign_handshake(
    private_key_hex: &str,
    node_id: &str,
    public_key_hex: &str,
    ephemeral_public_key_hex: &str,
) -> Result<String> {
    let private_bytes = decode_fixed_hex::<32>(private_key_hex, "private key")?;
    let signing_key = SigningKey::from_bytes(&private_bytes);
    let payload = handshake_payload(node_id, public_key_hex, ephemeral_public_key_hex);
    Ok(hex::encode(signing_key.sign(&payload).to_bytes()))
}

pub fn verify_handshake_signature(
    public_key_hex: &str,
    node_id: &str,
    claimed_public_key_hex: &str,
    ephemeral_public_key_hex: &str,
    signature_hex: &str,
) -> Result<()> {
    let public_bytes = decode_fixed_hex::<32>(public_key_hex, "public key")?;
    let verifying_key = VerifyingKey::from_bytes(&public_bytes)?;
    let signature_bytes = decode_fixed_hex::<64>(signature_hex, "signature")?;
    let signature = Signature::from_bytes(&signature_bytes);
    let payload = handshake_payload(node_id, claimed_public_key_hex, ephemeral_public_key_hex);
    verifying_key.verify(&payload, &signature)?;
    Ok(())
}

fn handshake_payload(node_id: &str, public_key_hex: &str, ephemeral_public_key_hex: &str) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(HANDSHAKE_CONTEXT);
    payload.extend_from_slice(node_id.as_bytes());
    payload.push(0);
    payload.extend_from_slice(public_key_hex.as_bytes());
    payload.push(0);
    payload.extend_from_slice(ephemeral_public_key_hex.as_bytes());
    payload
}

pub struct SessionCrypto {
    send_cipher: ChaCha20Poly1305,
    recv_cipher: ChaCha20Poly1305,
    send_counter: AtomicU64,
    recv_counter: AtomicU64,
}

impl SessionCrypto {
    pub fn from_shared_secret(shared_secret: [u8; 32], outbound_initiator: bool) -> Result<Self> {
        let hk = Hkdf::<Sha256>::new(None, &shared_secret);
        let mut initiator_to_responder = [0u8; 32];
        let mut responder_to_initiator = [0u8; 32];
        hk.expand(b"clipbridge-session-initiator", &mut initiator_to_responder)
            .map_err(|_| anyhow!("failed to derive initiator session key"))?;
        hk.expand(b"clipbridge-session-responder", &mut responder_to_initiator)
            .map_err(|_| anyhow!("failed to derive responder session key"))?;

        let (send_key, recv_key) = if outbound_initiator {
            (initiator_to_responder, responder_to_initiator)
        } else {
            (responder_to_initiator, initiator_to_responder)
        };

        Ok(Self {
            send_cipher: ChaCha20Poly1305::new(Key::from_slice(&send_key)),
            recv_cipher: ChaCha20Poly1305::new(Key::from_slice(&recv_key)),
            send_counter: AtomicU64::new(0),
            recv_counter: AtomicU64::new(0),
        })
    }

    pub fn encrypt(&self, msg_type: u8, plaintext: &[u8]) -> Result<Vec<u8>> {
        let counter = self.send_counter.fetch_add(1, Ordering::SeqCst);
        let nonce = nonce_from_counter(counter);
        self.send_cipher
            .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: &[msg_type],
            },
        )
            .map_err(|_| anyhow!("failed to encrypt session payload"))
    }

    pub fn decrypt(&self, msg_type: u8, ciphertext: &[u8]) -> Result<Vec<u8>> {
        let counter = self.recv_counter.fetch_add(1, Ordering::SeqCst);
        let nonce = nonce_from_counter(counter);
        self.recv_cipher
            .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: ciphertext,
                aad: &[msg_type],
            },
        )
            .map_err(|_| anyhow!("failed to decrypt session payload"))
    }
}

fn nonce_from_counter(counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&counter.to_be_bytes());
    nonce
}

fn decode_fixed_hex<const N: usize>(value: &str, label: &str) -> Result<[u8; N]> {
    let bytes = hex::decode(value).map_err(|e| anyhow!("invalid {label} hex: {e}"))?;
    bytes
        .try_into()
        .map_err(|_| anyhow!("invalid {label} length"))
}
