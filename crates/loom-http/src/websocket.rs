//! WebSocket connections: frames in as [`WsEvent`]s, text out via [`WsHandle`].

use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::error::UrlError;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::{Error as WsError, Message as WsMessage};

use crate::client::ClientOptions;
use crate::connect::{self, Address};
use crate::error::ConnectError;
use crate::proxy::EnvProxies;

const EVENT_BUFFER: usize = 256;
const OUTGOING_BUFFER: usize = 64;

/// Something that happened on an open socket.
#[derive(Debug, Clone)]
pub enum WsEvent {
    Connected,
    Text(String),
    Binary(Vec<u8>),
    Disconnected,
}

/// The sending half of an open socket. Dropping it closes the socket.
pub struct WsHandle {
    sender: mpsc::Sender<String>,
}

impl WsHandle {
    /// Queues a text frame. After the socket closes this is a no-op: the
    /// close itself already arrives as [`WsEvent::Disconnected`].
    pub async fn send_text(&self, msg: String) {
        let _ = self.sender.send(msg).await;
    }
}

/// Why a socket couldn't be opened.
#[derive(Debug, thiserror::Error)]
pub enum WebSocketError {
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("{0}")]
    Protocol(Box<WsError>),
}

impl From<WsError> for WebSocketError {
    fn from(error: WsError) -> Self {
        Self::Protocol(Box::new(error))
    }
}

/// Opens a socket to `url` with the certificates, TLS versions and proxy of
/// `options`, returning its sender and its event stream.
pub async fn connect(
    url: &str,
    options: &ClientOptions,
) -> Result<(WsHandle, mpsc::Receiver<WsEvent>), WebSocketError> {
    let request = url.into_client_request()?;
    let address = address_of(request.uri())?;
    let after = options.connect_timeout();
    let opening = async {
        let stream = connect::open(&address, options, &[]).await?;
        Ok::<_, WebSocketError>(client_async(request, stream).await?.0)
    };
    let stream = timeout(after, opening).await.unwrap_or_else(|_| {
        Err(ConnectError::TimedOut {
            address: address.to_string(),
            after,
        }
        .into())
    })?;
    let (write, read) = stream.split();
    let (events, event_rx) = mpsc::channel(EVENT_BUFFER);
    let (sender, outgoing) = mpsc::channel::<String>(OUTGOING_BUFFER);

    let reader = tokio::spawn(forward_frames(read, events.clone()));
    tokio::spawn(send_frames(write, outgoing, events, reader));

    Ok((WsHandle { sender }, event_rx))
}

fn address_of(uri: &Uri) -> Result<Address, WsError> {
    let is_encrypted = match uri.scheme_str() {
        Some("ws") => false,
        Some("wss") => true,
        _ => return Err(UrlError::UnsupportedUrlScheme.into()),
    };
    let host = uri
        .host()
        .filter(|host| !host.is_empty())
        .ok_or(UrlError::NoHostName)?;
    Ok(Address {
        host: host.trim_matches(['[', ']']).to_owned(),
        port: uri
            .port_u16()
            .unwrap_or(if is_encrypted { 443 } else { 80 }),
        is_encrypted,
        env_proxies: EnvProxies::Web,
    })
}

/// Sends the queued text until the handle is dropped, then closes the
/// socket with a Close frame and stops reading it, so the connection doesn't
/// linger until the server next speaks.
async fn send_frames(
    mut write: impl Sink<WsMessage, Error = WsError> + Unpin,
    mut outgoing: mpsc::Receiver<String>,
    events: mpsc::Sender<WsEvent>,
    reader: JoinHandle<()>,
) {
    while let Some(text) = outgoing.recv().await {
        if write.send(WsMessage::Text(text.into())).await.is_err() {
            report_closed(&events).await;
            reader.abort();
            return;
        }
    }
    // A socket the server already dropped has nothing left to close.
    let _ = write.close().await;
    reader.abort();
}

/// Turns incoming frames into events until the socket closes or the
/// listener goes away.
async fn forward_frames(
    mut read: impl Stream<Item = Result<WsMessage, WsError>> + Unpin,
    events: mpsc::Sender<WsEvent>,
) {
    if events.send(WsEvent::Connected).await.is_err() {
        return;
    }
    while let Some(frame) = read.next().await {
        let event = match frame {
            Ok(WsMessage::Text(text)) => WsEvent::Text(text.as_str().to_owned()),
            Ok(WsMessage::Binary(data)) => WsEvent::Binary(data.to_vec()),
            Ok(WsMessage::Close(_)) | Err(_) => break,
            Ok(_) => continue,
        };
        if events.send(event).await.is_err() {
            return;
        }
    }
    report_closed(&events).await;
}

/// A listener that already hung up has nothing left to be told.
async fn report_closed(events: &mpsc::Sender<WsEvent>) {
    let _ = events.send(WsEvent::Disconnected).await;
}
