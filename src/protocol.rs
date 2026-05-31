use prost::Message;

pub const PROTOCOL_VERSION: u8 = 1;
pub const MSG_INITIATE: u8 = 1;
pub const MSG_INITIATE_ACK: u8 = 2;
pub const MSG_CLIPBOARD_OFFER: u8 = 3;
pub const MSG_CLIPBOARD_FETCH: u8 = 4;
pub const MSG_CLIPBOARD_DATA: u8 = 5;
pub const MSG_LIST_PEERS: u8 = 6;
pub const MSG_LIST_PEERS_RESPONSE: u8 = 7;
pub const MSG_CONNECT_PEER: u8 = 8;
pub const MSG_CONNECT_PEER_RESPONSE: u8 = 9;
pub const MSG_KEEP_ALIVE: u8 = 10;
pub const MSG_ERROR: u8 = 255;

#[derive(Clone, PartialEq, Message)]
pub struct Initiate {
    #[prost(string, tag = "1")]
    pub node_id: String,
    #[prost(string, tag = "2")]
    pub device_name: String,
    #[prost(uint32, tag = "3")]
    pub protocol_version: u32,
    #[prost(uint32, tag = "4")]
    pub capabilities_bits: u32,
    #[prost(message, optional, tag = "5")]
    pub clipboard: Option<ClipboardSummary>,
    /// Public key in hex format for identity verification (Ed25519)
    #[prost(string, tag = "6")]
    pub public_key: String,
    /// Ephemeral session key exchange public key in hex format (X25519)
    #[prost(string, tag = "7")]
    pub ephemeral_public_key: String,
    /// Signature over handshake identity material in hex format (Ed25519)
    #[prost(string, tag = "8")]
    pub handshake_signature: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct InitiateAck {
    #[prost(bool, tag = "1")]
    pub accepted: bool,
    #[prost(string, tag = "2")]
    pub reason: String,
    #[prost(uint32, tag = "3")]
    pub selected_protocol_version: u32,
    #[prost(uint32, tag = "4")]
    pub capabilities_bits: u32,
    #[prost(message, optional, tag = "5")]
    pub clipboard: Option<ClipboardSummary>,
    #[prost(string, tag = "6")]
    pub node_id: String,
    #[prost(string, tag = "7")]
    pub device_name: String,
    /// Public key in hex format for identity verification (Ed25519)
    #[prost(string, tag = "8")]
    pub public_key: String,
    /// Ephemeral session key exchange public key in hex format (X25519)
    #[prost(string, tag = "9")]
    pub ephemeral_public_key: String,
    /// Signature over handshake identity material in hex format (Ed25519)
    #[prost(string, tag = "10")]
    pub handshake_signature: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ClipboardSummary {
    #[prost(string, tag = "1")]
    pub content_hash: String,
    #[prost(uint64, tag = "2")]
    pub content_size: u64,
    #[prost(string, tag = "3")]
    pub content_type: String,
    #[prost(uint64, tag = "4")]
    pub age_ms: u64,
    #[prost(uint32, tag = "5")]
    pub image_width: u32,
    #[prost(uint32, tag = "6")]
    pub image_height: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct ClipboardOffer {
    #[prost(string, tag = "1")]
    pub content_hash: String,
    #[prost(uint64, tag = "2")]
    pub content_size: u64,
    #[prost(string, tag = "3")]
    pub content_type: String,
    #[prost(uint64, tag = "4")]
    pub age_ms: u64,
    #[prost(uint32, tag = "5")]
    pub image_width: u32,
    #[prost(uint32, tag = "6")]
    pub image_height: u32,
}

#[derive(Clone, PartialEq, Message)]
pub struct ClipboardFetch {
    #[prost(string, tag = "1")]
    pub content_hash: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ClipboardData {
    #[prost(string, tag = "1")]
    pub content_hash: String,
    #[prost(uint64, tag = "2")]
    pub content_size: u64,
    #[prost(string, tag = "3")]
    pub content_type: String,
    #[prost(uint64, tag = "4")]
    pub age_ms: u64,
    #[prost(uint32, tag = "5")]
    pub image_width: u32,
    #[prost(uint32, tag = "6")]
    pub image_height: u32,
    #[prost(bytes = "vec", tag = "7")]
    pub content: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ListPeersRequest {}

#[derive(Clone, PartialEq, Message)]
pub struct ListPeersResponse {
    #[prost(message, repeated, tag = "1")]
    pub peers: Vec<PeerInfo>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PeerInfo {
    #[prost(string, tag = "1")]
    pub node_id: String,
    #[prost(string, tag = "2")]
    pub device_name: String,
    #[prost(string, tag = "3")]
    pub addr: String,
    #[prost(uint32, tag = "4")]
    pub capabilities_bits: u32,
    #[prost(bool, tag = "5")]
    pub connected: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct ConnectPeerRequest {
    #[prost(string, tag = "1")]
    pub target: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ConnectPeerResponse {
    #[prost(bool, tag = "1")]
    pub accepted: bool,
    #[prost(string, tag = "2")]
    pub message: String,
    #[prost(string, tag = "3")]
    pub addr: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ErrorMessage {
    #[prost(string, tag = "1")]
    pub code: String,
    #[prost(string, tag = "2")]
    pub message: String,
}
