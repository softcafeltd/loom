//! Loom's transport: [`ReqwestTransport`] sends resolved requests over
//! HTTP, decoding bodies itself so the wire headers and sizes survive, and
//! [`websocket`] drives WebSocket connections.

mod auth;
mod capture;
mod client;
mod connect;
mod cookies;
mod digest;
mod download;
mod error;
mod events;
mod fetch;
pub mod grpc;
mod guard;
pub mod mqtt;
mod proxy;
mod redirect;
mod request;
mod response;
mod sigv4;
pub mod socketio;
mod timing;
mod tls;
mod transport;
pub mod websocket;

pub use capture::{captured_response, decoded_capture};
pub use client::{
    ClientCert, ClientError, ClientOptions, ProxyOptions, TlsOptions, TlsPin, try_build_client,
    try_build_client_with, try_build_forwarding_client,
};
pub use connect::dial;
pub use cookies::{CookieError, CookieJar, StoredCookie};
pub use download::{BodyFile, Progress};
pub use error::{ConnectError, GrpcError, SendError};
pub use events::{EventSink, MAX_EVENTS, ReceivedEvent, StreamUpdate};
pub use fetch::TransportFetch;
pub use loom_core::jwt::{make_jwt, make_jwt_at};
pub use transport::ReqwestTransport;
