use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use loom_core::leaks::HostRefused;
use loom_core::policy::PolicyError;

use crate::client::ClientError;

/// Why a request couldn't be sent or its response read. The messages are
/// what the user sees, so they never echo the (possibly secret-bearing) URL.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("Invalid header: {0}")]
    HeaderName(String),
    /// Holds the header's name: the value is often a credential.
    #[error("Invalid value for header {0}")]
    HeaderValue(String),
    #[error("Invalid API key header name: {0}")]
    ApiKeyHeader(String),
    #[error("{0}")]
    GraphQl(String),
    #[error("AWS Signature needs an access key, a secret key, a region and a service")]
    SigV4Incomplete,
    #[error(
        "AWS Signature can sign a file upload only for s3; send the body as text to sign it for {0}"
    )]
    SigV4Streaming(String),
    #[error("File field '{0}' has no data — pick a file first")]
    MissingFile(String),
    #[error("Base64 decode: {0}")]
    FileData(#[from] base64::DecodeError),
    #[error("{0}")]
    Mime(reqwest::Error),
    #[error("{}: {}", category(.0), root_cause(.0))]
    Transport(reqwest::Error),
    #[error("Request timed out: operation timed out")]
    TimedOut,
    #[error("Read body: {0}")]
    ReadBody(reqwest::Error),
    #[error("Read body: error decoding response body: {0}")]
    Decode(std::io::Error),
    #[error("Can't save the response to {}: {reason}", .path.display())]
    SaveBody {
        path: PathBuf,
        reason: std::io::Error,
    },
    #[error("Too many redirects (more than {})", crate::redirect::MAX_REDIRECTS)]
    TooManyRedirects,
    #[error(
        "Refused a redirect from HTTPS to plain HTTP, which would expose the request's headers, auth or body"
    )]
    InsecureRedirect,
    #[error(transparent)]
    HostRefused(#[from] HostRefused),
    #[error(transparent)]
    Grpc(#[from] GrpcError),
    #[error("Connection failed: {0}")]
    GrpcConnection(String),
}

/// Why no connection to a server could be opened, for the protocols reqwest
/// doesn't speak.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("Invalid address {address}: {reason}")]
    InvalidAddress { address: String, reason: String },
    #[error("{protocol} can't use {scheme}:// addresses. Use {plain}:// or {encrypted}://.")]
    UnknownScheme {
        protocol: &'static str,
        scheme: String,
        plain: &'static str,
        encrypted: &'static str,
    },
    #[error("Can't reach {address}: {reason}")]
    Unreachable {
        address: String,
        reason: std::io::Error,
    },
    #[error("Can't reach {address}: no connection after {} seconds", .after.as_secs())]
    TimedOut { address: String, after: Duration },
    #[error("Loom can't reach this server through a {0} proxy, only through an HTTP one")]
    ProxyKind(String),
    #[error("The proxy {0} asks for a login. Put user:password@ into its address in Settings.")]
    ProxyLogin(String),
    #[error("The proxy {proxy} refused to connect to {address} (status {status})")]
    ProxyRefused {
        proxy: String,
        address: String,
        status: u16,
    },
    #[error("The proxy {proxy} gave no answer: {reason}")]
    NoProxyAnswer {
        proxy: String,
        reason: std::io::Error,
    },
    #[error("Invalid host {host}: {reason}")]
    InvalidHost { host: String, reason: String },
    #[error("TLS with {host} failed: {reason}")]
    Handshake {
        host: String,
        reason: std::io::Error,
    },
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error(transparent)]
    Policy(#[from] PolicyError),
}

/// Why a gRPC call couldn't be prepared or its messages understood.
#[derive(Debug, thiserror::Error)]
pub enum GrpcError {
    #[error("This build has no gRPC support.")]
    Unsupported,
    #[error("gRPC can't be used here.")]
    Unavailable,
    #[error("This isn't a gRPC request.")]
    NotGrpc,
    #[error(transparent)]
    Address(#[from] ConnectError),
    #[error("{0} can't be used with gRPC.")]
    UnusableAuth(&'static str),
    #[error("Choose the method to call.")]
    NoMethod,
    #[error("{0} isn't a method the service description knows.")]
    UnknownMethod(String),
    #[error("Add the .proto file that describes the service.")]
    NoProtoFile,
    #[error("Can't read {file}: {reason}")]
    ProtoFile { file: String, reason: String },
    #[error("{file} is written in {syntax}. Only proto2 and proto3 are supported.")]
    UnsupportedSyntax { file: String, syntax: String },
    #[error("The server has no reflection. Use its .proto files instead.")]
    NoReflection,
    #[error("The server's description is invalid: {0}")]
    InvalidDescription(String),
    #[error("The server didn't describe its services: {0}")]
    DescriptionRefused(String),
    #[error("The server didn't list its services: {0}")]
    ListRefused(String),
    #[error("The server's description has more than {0} files.")]
    LongDescription(usize),
    #[error("The server doesn't describe {0}, which its services need.")]
    MissingFile(String),
    #[error("The server described nothing.")]
    NothingDescribed,
    #[error("The server stopped describing its services.")]
    DescriptionEnded,
    #[error("The server's reflection answer is unreadable.")]
    UnreadableAnswer,
    #[error("The server sent an unreadable file: {0}")]
    UnreadableFile(String),
    #[error("The message isn't a valid {name}: {reason}")]
    InvalidMessage { name: String, reason: String },
    #[error("The reply isn't a valid {name}: {reason}")]
    InvalidReply { name: String, reason: String },
    #[error("The server hasn't read the earlier messages yet.")]
    Unread,
    #[error("The call has ended.")]
    Ended,
    #[error("{0}")]
    Internal(String),
}

impl SendError {
    /// The connection failed or dropped, as opposed to the request being
    /// one that can never be sent.
    pub(crate) fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Transport(_) | Self::TimedOut | Self::ReadBody(_) | Self::GrpcConnection(_)
        )
    }
}

fn category(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() && e.is_connect() {
        "Connection timed out"
    } else if e.is_timeout() {
        "Request timed out"
    } else if e.is_connect() {
        "Connection failed"
    } else if e.is_redirect() {
        "Too many redirects"
    } else if e.is_body() || e.is_decode() {
        "Failed to read response"
    } else {
        "Request failed"
    }
}

/// The innermost message of `err`'s source chain. reqwest's own message stops
/// at "error sending request for url (…)", which hides the actual cause (TLS
/// trust, DNS, refused connection) and repeats the URL.
fn root_cause(err: &dyn Error) -> String {
    let mut cur = err;
    while let Some(source) = cur.source() {
        cur = source;
    }
    cur.to_string()
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use super::root_cause;

    #[derive(Debug)]
    struct Chain(&'static str, Option<Box<Chain>>);

    impl fmt::Display for Chain {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.0)
        }
    }

    impl std::error::Error for Chain {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.1.as_deref().map(|e| e as &dyn std::error::Error)
        }
    }

    #[test]
    fn walks_to_leaf_cause() {
        let chain = Chain(
            "error sending request",
            Some(Box::new(Chain(
                "client error (Connect)",
                Some(Box::new(Chain(
                    "invalid peer certificate: UnknownIssuer",
                    None,
                ))),
            ))),
        );
        assert_eq!(
            root_cause(&chain),
            "invalid peer certificate: UnknownIssuer"
        );
    }

    #[test]
    fn single_error_returns_itself() {
        assert_eq!(root_cause(&Chain("boom", None)), "boom");
    }
}
