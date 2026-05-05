use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::{
    clipboard::{ClipboardContent, ClipboardImage},
    protocol::{ClipboardData, ClipboardFetch, ClipboardOffer, ClipboardSummary},
};

pub const CONTENT_TYPE_TEXT: &str = "text/plain";
pub const CONTENT_TYPE_IMAGE_RGBA: &str = "image/raw-rgba";

#[derive(Debug, Clone)]
pub struct ClipboardSnapshot {
    pub content: ClipboardContent,
    pub hash: String,
    pub size: usize,
    pub updated_at: Instant,
}

impl ClipboardSnapshot {
    pub fn summary(&self) -> ClipboardSummary {
        ClipboardSummary {
            content_hash: self.hash.clone(),
            content_size: self.size as u64,
            content_type: self.content_type().to_string(),
            age_ms: self.updated_at.elapsed().as_millis() as u64,
            image_width: self.image_width() as u32,
            image_height: self.image_height() as u32,
        }
    }

    pub fn offer(&self) -> ClipboardOffer {
        ClipboardOffer {
            content_hash: self.hash.clone(),
            content_size: self.size as u64,
            content_type: self.content_type().to_string(),
            age_ms: self.updated_at.elapsed().as_millis() as u64,
            image_width: self.image_width() as u32,
            image_height: self.image_height() as u32,
        }
    }

    pub fn data(&self) -> ClipboardData {
        ClipboardData {
            content_hash: self.hash.clone(),
            content_size: self.size as u64,
            content_type: self.content_type().to_string(),
            age_ms: self.updated_at.elapsed().as_millis() as u64,
            image_width: self.image_width() as u32,
            image_height: self.image_height() as u32,
            content: self.content_bytes(),
        }
    }

    pub fn content_type(&self) -> &'static str {
        match self.content {
            ClipboardContent::Text(_) => CONTENT_TYPE_TEXT,
            ClipboardContent::Image(_) => CONTENT_TYPE_IMAGE_RGBA,
        }
    }

    pub fn image_width(&self) -> usize {
        match &self.content {
            ClipboardContent::Image(image) => image.width,
            ClipboardContent::Text(_) => 0,
        }
    }

    pub fn image_height(&self) -> usize {
        match &self.content {
            ClipboardContent::Image(image) => image.height,
            ClipboardContent::Text(_) => 0,
        }
    }

    pub fn content_bytes(&self) -> Vec<u8> {
        match &self.content {
            ClipboardContent::Text(text) => text.as_bytes().to_vec(),
            ClipboardContent::Image(image) => image.bytes.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SuppressState {
    pub hash: String,
    pub until: Instant,
}

pub fn snapshot_from_content(content: ClipboardContent) -> ClipboardSnapshot {
    let hash = hash_content(&content);
    let size = content_size(&content);
    ClipboardSnapshot {
        content,
        hash,
        size,
        updated_at: Instant::now(),
    }
}

pub fn hash_content(content: &ClipboardContent) -> String {
    let mut hasher = Sha256::new();
    match content {
        ClipboardContent::Text(text) => {
            hasher.update(CONTENT_TYPE_TEXT.as_bytes());
            hasher.update(text.as_bytes());
        }
        ClipboardContent::Image(image) => {
            hasher.update(CONTENT_TYPE_IMAGE_RGBA.as_bytes());
            hasher.update((image.width as u64).to_le_bytes());
            hasher.update((image.height as u64).to_le_bytes());
            hasher.update(&image.bytes);
        }
    }
    format!("{:x}", hasher.finalize())
}

pub fn content_size(content: &ClipboardContent) -> usize {
    match content {
        ClipboardContent::Text(text) => text.len(),
        ClipboardContent::Image(image) => image.bytes.len(),
    }
}

pub fn should_accept_remote(
    local: Option<&ClipboardSnapshot>,
    remote_hash: &str,
    remote_size: u64,
    remote_age_ms: u64,
    conflict_window_ms: u64,
) -> bool {
    match local {
        None => remote_size > 0,
        Some(local) => {
            if local.hash == remote_hash {
                return false;
            }
            remote_age_ms.saturating_add(conflict_window_ms)
                < local.updated_at.elapsed().as_millis() as u64
        }
    }
}

pub fn suppress_matches(suppress: Option<&SuppressState>, hash: &str) -> bool {
    match suppress {
        Some(s) if s.until > Instant::now() && s.hash == hash => true,
        _ => false,
    }
}

pub fn make_suppress(hash: String, duration_ms: u64) -> SuppressState {
    SuppressState {
        hash,
        until: Instant::now() + Duration::from_millis(duration_ms),
    }
}

pub fn make_fetch(hash: &str) -> ClipboardFetch {
    ClipboardFetch {
        content_hash: hash.to_string(),
    }
}

pub fn content_from_wire(
    content_type: &str,
    image_width: u32,
    image_height: u32,
    bytes: Vec<u8>,
) -> Option<ClipboardContent> {
    match content_type {
        CONTENT_TYPE_TEXT => String::from_utf8(bytes).ok().map(ClipboardContent::Text),
        CONTENT_TYPE_IMAGE_RGBA => Some(ClipboardContent::Image(ClipboardImage {
            width: image_width as usize,
            height: image_height as usize,
            bytes,
        })),
        _ => None,
    }
}
