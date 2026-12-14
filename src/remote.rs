use anyhow::{Result, anyhow};
use gpui::http_client::{
    AsyncBody, HttpClient, Request, RequestTimeout, Response, StatusCode, Url, http::HeaderValue,
};
use objc2::rc::Retained;
use objc2::{AnyThread, DefinedClass, define_class, msg_send, runtime::ProtocolObject};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSObject, NSObjectProtocol, NSString,
    NSURL, NSURLResponse, NSURLSession, NSURLSessionConfiguration, NSURLSessionDataDelegate,
    NSURLSessionDataTask, NSURLSessionDelegate, NSURLSessionTask, NSURLSessionTaskDelegate,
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
        let delegate = DownloadDelegate::alloc().set_ivars(DownloadState {
            slot: slot.clone(),
            url: uri_str,
            body: Mutex::new(Some(Vec::new())),
        });
        // SAFETY: NSObject init, with Foundation's default serial delegate queue.
        let delegate: Retained<DownloadDelegate> = unsafe { msg_send![super(delegate), init] };
        let session = unsafe {
            NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                &NSURLSessionConfiguration::ephemeralSessionConfiguration(),
                Some(ProtocolObject::from_ref(&*delegate)),
                None,
            )
        };
        let task = session.dataTaskWithRequest(&ns_req);
        task.resume();
        session.finishTasksAndInvalidate();

        Box::pin(NsUrlTaskFuture {
            slot,
            task: Some(task),
        })
    }
}

struct DownloadState {
    slot: Arc<Mutex<CompletionSlot>>,
    url: String,
    body: Mutex<Option<Vec<u8>>>,
}

fn accepts_chunk(received: usize, incoming: usize) -> bool {
    incoming <= MAX_REMOTE_ASSET_BYTES.saturating_sub(received)
}

define_class!(
    // SAFETY: NSObject has no extra subclassing requirements. All shared state
    // is immutable or synchronized, and Foundation owns the delegate until invalidation.
    #[unsafe(super(NSObject))]
    #[ivars = DownloadState]
    struct DownloadDelegate;

    unsafe impl NSObjectProtocol for DownloadDelegate {}
    unsafe impl NSURLSessionDelegate for DownloadDelegate {}
    unsafe impl NSURLSessionDataDelegate for DownloadDelegate {
        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn receive(&self, _: &NSURLSession, task: &NSURLSessionDataTask, data: &NSData) {
            let mut guard = self.ivars().body.lock().unwrap();
            if let Some(bytes) = guard.as_mut() {
                if accepts_chunk(bytes.len(), data.len()) {
                    bytes.extend(data.to_vec());
                } else {
                    *guard = None;
                    drop(guard);
                    task.cancel();
                }
            }
        }
    }
    unsafe impl NSURLSessionTaskDelegate for DownloadDelegate {
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn complete(&self, _: &NSURLSession, task: &NSURLSessionTask, error: Option<&NSError>) {
            let state = self.ivars();
            let url = &state.url;
            let result = match state.body.lock().unwrap().take() {
                None => Err(anyhow!("remote asset {url} exceeds 25 MiB limit")),
                Some(_) if error.is_some() => Err(anyhow!(
                    "failed to fetch {url}: {}",
                    error.unwrap().localizedDescription()
                )),
                Some(bytes) => build_response(bytes, task.response().as_deref(), url),
            };
            let mut guard = state.slot.lock().unwrap();
            guard.result = Some(result);
            let waker = guard.waker.take();
            drop(guard);
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
);

fn build_response(
    bytes: Vec<u8>,
    resp: Option<&NSURLResponse>,
    url: &str,
) -> Result<Response<AsyncBody>> {
    let mut status = StatusCode::OK;
    let mut content_type: Option<String> = None;
    let mut content_length: Option<String> = None;

    if let Some(ns_resp) = resp {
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
    fn download_budget_checks_each_chunk() {
        assert!(accepts_chunk(MAX_REMOTE_ASSET_BYTES - 1, 1));
        assert!(!accepts_chunk(MAX_REMOTE_ASSET_BYTES - 1, 2));
        assert!(!accepts_chunk(0, usize::MAX));
    }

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
        assert!(
            text.contains("<svg"),
            "expected SVG markup from GitHub raw URL"
        );
    }
}
