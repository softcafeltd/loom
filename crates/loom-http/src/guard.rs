//! Holds every connection reqwest opens to the policy of the computer: the
//! address of a request, redirects, and what scripts and captured programs
//! ask for.

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use loom_core::policy::Policy;
use tower::{BoxError, Layer, Service};

#[derive(Debug, Clone)]
pub(crate) struct PolicyGuard(pub(crate) Arc<Policy>);

impl<S> Layer<S> for PolicyGuard {
    type Service = GuardedConnect<S>;

    fn layer(&self, inner: S) -> Self::Service {
        GuardedConnect {
            inner,
            policy: self.0.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GuardedConnect<S> {
    inner: S,
    policy: Arc<Policy>,
}

impl<S, Target> Service<Target> for GuardedConnect<S>
where
    S: Service<Target>,
    S::Future: Send + 'static,
    S::Response: 'static,
    S::Error: Into<BoxError> + 'static,
    Target: Debug,
{
    type Response = S::Response;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, BoxError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, target: Target) -> Self::Future {
        let shown = format!("{target:?}");
        if let Err(refused) = self.policy.check_address(address_in(&shown)) {
            return Box::pin(async move { Err(refused.into()) });
        }
        let connecting = self.inner.call(target);
        Box::pin(async move { connecting.await.map_err(Into::into) })
    }
}

/// The address in the only thing reqwest tells of a target, `Name(address)`.
/// Anything else has no host that a policy could allow.
fn address_in(shown: &str) -> &str {
    shown
        .split_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .filter(|address| address.contains("://"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_all_that_is_taken_from_a_target() {
        assert_eq!(
            address_in("Unnameable(https://a.test:81/)"),
            "https://a.test:81/"
        );
        for unknown in ["", "Unnameable", "Unnameable(a.test)", "https://a.test"] {
            assert_eq!(address_in(unknown), "");
        }
    }
}
