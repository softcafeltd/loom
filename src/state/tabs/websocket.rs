use tokio::sync::mpsc;

#[derive(Debug, Default)]
pub(crate) struct WsState {
    pub url: String,
    pub connected: bool,
    pub connecting: bool,
    pub draft: String,
    pub messages: WsFeed,
    pub outgoing_tx: Option<mpsc::Sender<String>>,
}

/// Messages a WebSocket feed keeps, the oldest dropped first. Each keeps at
/// most [`PREVIEW_BYTES`] of its text, so a busy socket stays under a few
/// megabytes.
pub(crate) const FEED_MESSAGES: usize = 1_000;

/// Text a feed message keeps; past it the message is cut with "…".
const PREVIEW_BYTES: usize = 4 * 1024;

/// Leading bytes of a binary frame shown in hex.
const HEX_PREVIEW_BYTES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsFrame {
    Sent,
    Received,
    Binary,
}

#[derive(Debug, Clone)]
pub(crate) struct WsMessage {
    pub text: String,
    pub frame: WsFrame,
}

impl WsMessage {
    /// A text frame, cut to the preview length.
    pub(crate) fn text(text: &str, frame: WsFrame) -> Self {
        let head = loom_core::text::head_capped(text, PREVIEW_BYTES);
        let text = if head.len() < text.len() {
            format!("{head}…")
        } else {
            head.to_owned()
        };
        WsMessage { text, frame }
    }

    /// A binary frame: its size and its first bytes in hex.
    pub(crate) fn binary(data: &[u8]) -> Self {
        use std::fmt::Write as _;
        let mut text = format!("Binary, {}", loom_core::text::human_size(data.len()));
        for (i, byte) in data.iter().take(HEX_PREVIEW_BYTES).enumerate() {
            let _ = write!(text, "{}{byte:02x}", if i == 0 { ": " } else { " " });
        }
        if data.len() > HEX_PREVIEW_BYTES {
            text.push_str(" …");
        }
        WsMessage {
            text,
            frame: WsFrame::Binary,
        }
    }
}

/// A socket's messages, newest last, at most [`FEED_MESSAGES`] of them.
#[derive(Debug, Default)]
pub(crate) struct WsFeed(std::collections::VecDeque<WsMessage>);

impl WsFeed {
    pub(crate) fn push(&mut self, message: WsMessage) {
        if self.0.len() == FEED_MESSAGES {
            self.0.pop_front();
        }
        self.0.push_back(message);
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The newest `n` messages, oldest first.
    pub(crate) fn newest(&self, n: usize) -> impl Iterator<Item = &WsMessage> {
        self.0.iter().skip(self.0.len().saturating_sub(n))
    }
}
