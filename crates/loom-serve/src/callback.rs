use std::time::Duration;

use bytes::Bytes;
use http_body_util::Full;
use hyper::{Method, Request, Response, StatusCode};
use loom_core::url::parse_query;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::listener::{Listener, bind_failure};

const WAIT: Duration = Duration::from_secs(5 * 60);
const PATH: &str = "/callback";

#[derive(Debug)]
pub struct Callback {
    listener: Listener,
}

fn page(status: StatusCode, words: &'static str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(words.as_bytes())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        hyper::header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn outcome(query: &str, state: &str) -> Option<Result<String, String>> {
    let pairs = parse_query(query);
    let value = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    if value("state").as_deref() != Some(state) {
        return None;
    }
    if let Some(error) = value("error") {
        let detail = value("error_description").map_or_else(String::new, |d| format!(": {d}"));
        return Some(Err(format!("The login was refused: {error}{detail}")));
    }
    value("code").map(Ok)
}

impl Callback {
    pub async fn bind(port: u16) -> Result<Self, String> {
        Listener::bind(port)
            .await
            .map(|listener| Self { listener })
            .map_err(|error| bind_failure(port, &error))
    }

    pub fn port(&self) -> u16 {
        self.listener.port()
    }

    pub async fn code(self, state: String, cancel: CancellationToken) -> Result<String, String> {
        let (found, mut answers) = mpsc::channel(1);
        let stop = cancel.child_token();
        let handler = move |request: Request<hyper::body::Incoming>| {
            let answer = (request.method() == Method::GET && request.uri().path() == PATH)
                .then(|| outcome(request.uri().query().unwrap_or_default(), &state))
                .flatten();
            let response = match &answer {
                Some(Ok(_)) => page(StatusCode::OK, "Signed in. You can close this tab."),
                Some(Err(_)) => page(StatusCode::OK, "The login was refused. See Loom."),
                None => page(StatusCode::NOT_FOUND, "Not found"),
            };
            if let Some(answer) = answer {
                let _ = found.try_send(answer);
            }
            std::future::ready(response)
        };
        let serving = self.listener.serve(handler, stop.clone());
        let waiting = async {
            let answer = tokio::select! {
                biased;
                () = cancel.cancelled() => Err("The login was cancelled".to_owned()),
                answer = answers.recv() => {
                    answer.unwrap_or_else(|| Err("The login was cancelled".to_owned()))
                }
                () = tokio::time::sleep(WAIT) => {
                    Err("No answer from the browser within 5 minutes".to_owned())
                }
            };
            stop.cancel();
            answer
        };
        tokio::join!(serving, waiting).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn call(port: u16, target: &str) -> u16 {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://127.0.0.1:{port}{target}"))
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    #[tokio::test]
    async fn only_the_answer_with_the_right_state_is_taken() {
        let callback = Callback::bind(0).await.unwrap();
        let port = callback.port();
        let waiting = tokio::spawn(callback.code("s1".into(), CancellationToken::new()));
        assert_eq!(call(port, "/callback?state=other&code=bad").await, 404);
        assert_eq!(call(port, "/callback?state=s1&code=good").await, 200);
        assert_eq!(waiting.await.unwrap(), Ok("good".to_owned()));
    }

    #[tokio::test]
    async fn a_refusal_a_busy_port_and_cancel_are_reported() {
        let callback = Callback::bind(0).await.unwrap();
        let port = callback.port();
        assert!(
            Callback::bind(port)
                .await
                .unwrap_err()
                .contains("already in use")
        );
        let waiting = tokio::spawn(callback.code("s".into(), CancellationToken::new()));
        call(port, "/callback?state=s&error=access_denied").await;
        assert!(
            waiting
                .await
                .unwrap()
                .unwrap_err()
                .contains("access_denied")
        );

        let cancel = CancellationToken::new();
        cancel.cancel();
        let cancelled = Callback::bind(0)
            .await
            .unwrap()
            .code("s".into(), cancel)
            .await;
        assert!(cancelled.unwrap_err().contains("cancelled"));
    }
}
