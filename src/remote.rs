use anyhow::{Result, anyhow};
use block2::RcBlock;
use gpui::http_client::{
    AsyncBody, HttpClient, Request, RequestTimeout, Response, StatusCode, Url, http::HeaderValue,
};
use objc2::rc::Retained;
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLResponse,
    NSURLSession, NSURLSessionDataTask,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

const DEFAULT_TIMEOUT_SECS: f64 = 20.0;
const MAX_REMOTE_ASSET_BYTES: usize = 25 * 1024 * 1024;
const USER_AGENT_STR: &str = "mkdn-viewer/0.1 (macOS; Apple Silicon)";

/// Native macOS `NSURLSession`-backed implementation of GPUI's `HttpClient`.
///
/// Uses Apple's system networking stack (Keychain TLS trust store, HTTP/2 & HTTP/3,
/// redirect handling, and macOS system proxies) with zero extra TLS or HTTP crate bloat.
pub struct NsUrlSessionHttpClient {
    user_agent: HeaderValue,
}

impl NsUrlSessionHttpClient {
    pub fn new() -> Self {
        Self {
            user_agent: HeaderValue::from_static(USER_AGENT_STR),
        }
    }
}

struct CompletionSlot {
    result: Option<Result<Response<AsyncBody>>>,
    waker: Option<Waker>,
}

struct NsUrlTaskFuture {
    slot: Arc<Mutex<CompletionSlot>>,
    task: Option<Retained<NSURLSessionDataTask>>,
}

// SAFETY: `NSURLSessionDataTask` is thread-safe in Foundation (`cancel()` may be called from any thread).
unsafe impl Send for NsUrlTaskFuture {}

impl Future for NsUrlTaskFuture {
    type Output = Result<Response<AsyncBody>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self.slot.lock().expect("http completion slot lock");
        if let Some(res) = guard.result.take() {
            drop(guard);
            self.task = None;
            return Poll::Ready(res);
        }
        guard.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl Drop for NsUrlTaskFuture {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.cancel();
        }
    }
}

/// Returns true for `https://` or `http://` URLs.
pub fn is_remote_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

impl HttpClient for NsUrlSessionHttpClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        req: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send + 'static>> {
        let uri_str = req.uri().to_string();
        if !is_remote_url(&uri_str) {
            return Box::pin(async move {
                Err(anyhow!(
                    "unsupported remote asset scheme (only http/https permitted): {uri_str}"
                ))
            });
        }

        let ns_url_str = NSString::from_str(&uri_str);
        let Some(ns_url) = NSURL::URLWithString(&ns_url_str) else {
            return Box::pin(async move { Err(anyhow!("invalid remote URL: {uri_str}")) });
        };

        let ns_req = NSMutableURLRequest::requestWithURL(&ns_url);
        ns_req.setHTTPMethod(&NSString::from_str(req.method().as_str()));

        let timeout_secs = req
            .extensions()
            .get::<RequestTimeout>()
            .map(|t| t.0)
            .unwrap_or(Duration::from_secs_f64(DEFAULT_TIMEOUT_SECS))
            .as_secs_f64()
            .clamp(2.0, 60.0);
        ns_req.setTimeoutInterval(timeout_secs);

        // Apply caller headers, ensuring a sensible User-Agent and Accept header for images/SVGs
        let mut has_ua = false;
        let mut has_accept = false;
        for (name, value) in req.headers() {
            if let Ok(val_str) = value.to_str() {
                if name.as_str().eq_ignore_ascii_case("user-agent") {
                    has_ua = true;
                }
                if name.as_str().eq_ignore_ascii_case("accept") {
                    has_accept = true;
                }
                ns_req.setValue_forHTTPHeaderField(
                    Some(&NSString::from_str(val_str)),
                    &NSString::from_str(name.as_str()),
                );
            }
        }
        if !has_ua {
            ns_req.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(USER_AGENT_STR)),
                &NSString::from_str("User-Agent"),
            );
        }
        if !has_accept {
            ns_req.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(
                    "image/webp,image/png,image/jpeg,image/gif,image/svg+xml,image/*,*/*;q=0.8",
                )),
                &NSString::from_str("Accept"),
            );
        }

        let slot = Arc::new(Mutex::new(CompletionSlot {
            result: None,
            waker: None,
        }));
        let slot_cb = slot.clone();
        let url_for_err = uri_str.clone();

        let block = RcBlock::new(
            move |data: *mut NSData, resp: *mut NSURLResponse, err: *mut NSError| {
                let outcome = parse_nsurl_completion(data, resp, err, &url_for_err);
                if let Ok(mut guard) = slot_cb.lock() {
                    guard.result = Some(outcome);
                    if let Some(waker) = guard.waker.take() {
                        waker.wake();
                    }
                }
            },
        );

        let session = NSURLSession::sharedSession();
        let task = unsafe { session.dataTaskWithRequest_completionHandler(&ns_req, &block) };
        task.resume();

        Box::pin(NsUrlTaskFuture {
            slot,
            task: Some(task),
        })
    }
}

fn parse_nsurl_completion(
    data: *mut NSData,
    resp: *mut NSURLResponse,
    err: *mut NSError,
    url: &str,
) -> Result<Response<AsyncBody>> {
    if !err.is_null() {
        let ns_err = unsafe { &*err };
        let desc = ns_err.localizedDescription().to_string();
        return Err(anyhow!("failed to fetch {url}: {desc}"));
    }

    let mut status = StatusCode::OK;
    let mut content_type: Option<String> = None;
    let mut content_length: Option<String> = None;

    if !resp.is_null() {
        let ns_resp = unsafe { &*resp };
        if let Some(http_resp) = ns_resp.downcast_ref::<NSHTTPURLResponse>() {
            let code = http_resp.statusCode();
            if let Ok(u16_code) = u16::try_from(code) {
                if let Ok(sc) = StatusCode::from_u16(u16_code) {
                    status = sc;
                }
            }
            content_type = http_resp
                .valueForHTTPHeaderField(&NSString::from_str("Content-Type"))
                .map(|s| s.to_string());
            content_length = http_resp
                .valueForHTTPHeaderField(&NSString::from_str("Content-Length"))
                .map(|s| s.to_string());
        }
    }

    let bytes = if !data.is_null() {
        let ns_data = unsafe { &*data };
        if ns_data.len() > MAX_REMOTE_ASSET_BYTES {
            return Err(anyhow!(
                "remote asset {url} exceeds {} MiB limit",
                MAX_REMOTE_ASSET_BYTES / (1024 * 1024)
            ));
        }
        ns_data.to_vec()
    } else {
        Vec::new()
    };

    let mut builder = Response::builder().status(status);
    if let Some(ct) = content_type {
        builder = builder.header("content-type", ct);
    }
    if let Some(cl) = content_length {
        builder = builder.header("content-length", cl);
    }

    builder
        .body(AsyncBody::from(bytes))
        .map_err(|e| anyhow!("failed to build HTTP response for {url}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_remote_http_and_https_schemes() {
        assert!(is_remote_url("https://example.com/photo.png"));
        assert!(is_remote_url("http://example.com/diagram.svg"));
        assert!(!is_remote_url("file:///etc/passwd"));
        assert!(!is_remote_url("images/local.png"));
        assert!(!is_remote_url("javascript:alert(1)"));
    }

    #[test]
    fn nsurl_client_rejects_non_http_and_fetches_live_https_when_enabled() {
        fn block_on<F: Future>(fut: F) -> F::Output {
            let mut fut = std::pin::pin!(fut);
            let waker = Waker::noop();
            let mut cx = Context::from_waker(waker);
            loop {
                match fut.as_mut().poll(&mut cx) {
                    Poll::Ready(out) => return out,
                    Poll::Pending => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        }

        let client = NsUrlSessionHttpClient::new();
        let bad_req = Request::get("ftp://example.com/file.png")
            .body(AsyncBody::default())
            .unwrap();
        assert!(block_on(client.send(bad_req)).is_err());

        if std::env::var_os("MKDN_TEST_HTTPS").is_none() {
            return;
        }

        let req = Request::get(
            "https://raw.githubusercontent.com/antstanley/mkdn-viewer/main/assets/icon/icon.svg",
        )
        .body(AsyncBody::default())
        .unwrap();
        let resp = block_on(client.send(req)).expect("live HTTPS fetch via NSURLSession");
        assert_eq!(resp.status(), StatusCode::OK);
        let body_bytes = match resp.into_body().0 {
            gpui::http_client::Inner::Bytes(cursor) => cursor.into_inner(),
            _ => panic!("expected buffered bytes body"),
        };
        let text = std::str::from_utf8(&body_bytes).expect("valid utf8 svg");
        assert!(text.contains("<svg"), "expected SVG markup from GitHub raw URL");
    }
}
