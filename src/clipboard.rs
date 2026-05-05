use std::borrow::Cow;

use anyhow::{anyhow, Result};
use arboard::{Clipboard, ImageData};

#[derive(Debug, Clone)]
pub enum ClipboardContent {
    Text(String),
    Image(ClipboardImage),
}

#[derive(Debug, Clone)]
pub struct ClipboardImage {
    pub width: usize,
    pub height: usize,
    pub bytes: Vec<u8>,
}

pub fn read() -> Result<Option<ClipboardContent>> {
    let mut clipboard = Clipboard::new().map_err(|e| anyhow!("clipboard init failed: {e}"))?;

    if let Ok(text) = clipboard.get_text() {
        return Ok(Some(ClipboardContent::Text(text)));
    }

    if let Ok(image) = clipboard.get_image() {
        return Ok(Some(ClipboardContent::Image(ClipboardImage {
            width: image.width,
            height: image.height,
            bytes: image.bytes.into_owned(),
        })));
    }

    Ok(None)
}

pub fn write(content: &ClipboardContent) -> Result<()> {
    let mut clipboard = Clipboard::new().map_err(|e| anyhow!("clipboard init failed: {e}"))?;
    match content {
        ClipboardContent::Text(text) => clipboard
            .set_text(text.to_string())
            .map_err(|e| anyhow!("clipboard write failed: {e}")),
        ClipboardContent::Image(image) => clipboard
            .set_image(ImageData {
                width: image.width,
                height: image.height,
                bytes: Cow::Owned(image.bytes.clone()),
            })
            .map_err(|e| anyhow!("clipboard image write failed: {e}")),
    }
}
