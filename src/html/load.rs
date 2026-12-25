//! Fetches the stylesheets, images and fonts an HTML page refers to.
//!
//! Local files and `data:` URLs are read directly. Remote URLs go through the app's
//! `HttpClient`, like remote images in Markdown.
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use futures::AsyncReadExt;
use gpui::BackgroundExecutor;
use gpui::http_client::{AsyncBody, HttpClient};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Larger local files are not loaded.
const MAX_LOCAL_BYTES: u64 = 64 * 1024 * 1024;
/// Small local files load inline, so stylesheets apply before the first paint.
const INLINE_BYTES: u64 = 256 * 1024;

#[derive(Clone)]
pub struct Loader {
    remote: Option<(Arc<dyn HttpClient>, BackgroundExecutor)>,
    /// Shared by all pages of a window: some page has new resources to lay out.
    any_arrived: Arc<AtomicBool>,
}

impl Loader {
    pub fn new(
        http: Arc<dyn HttpClient>,
        executor: BackgroundExecutor,
        any_arrived: Arc<AtomicBool>,
    ) -> Self {
        Self {
            remote: Some((http, executor)),
            any_arrived,
        }
    }

    /// Reads local files synchronously and never touches the network.
    pub fn offline() -> Self {
        Self {
            remote: None,
            any_arrived: Default::default(),
        }
    }

    pub(super) fn for_page(&self) -> PageLoader {
        PageLoader {
            loader: self.clone(),
            arrived: Default::default(),
        }
    }
}

pub(super) struct PageLoader {
    loader: Loader,
    pub arrived: Arc<AtomicBool>,
}

struct Delivery {
    handler: Box<dyn NetHandler>,
    url: String,
    arrived: Arc<AtomicBool>,
    any_arrived: Arc<AtomicBool>,
}

impl Delivery {
    fn finish(self, result: Result<Vec<u8>, String>) {
        // Decoding happens in the handler, and a malformed image or font must not take
        // the app down.
        let _ = super::guard(|| match result {
            Ok(bytes) => self.handler.bytes(self.url, Bytes::from(bytes)),
            Err(err) => self.handler.error(self.url, err),
        });
        self.arrived.store(true, Ordering::Release);
        self.any_arrived.store(true, Ordering::Release);
    }
}

impl NetProvider for PageLoader {
    fn fetch(&self, _: usize, request: Request, handler: Box<dyn NetHandler>) {
        let delivery = Delivery {
            handler,
            url: request.url.to_string(),
            arrived: self.arrived.clone(),
            any_arrived: self.loader.any_arrived.clone(),
        };
        match request.url.scheme() {
            "data" => {
                let result = data_url::DataUrl::process(request.url.as_str())
                    .map_err(|e| format!("{e:?}"))
                    .and_then(|url| url.decode_to_vec().map_err(|e| format!("{e:?}")))
                    .map(|(bytes, _)| bytes);
                delivery.finish(result);
            }
            "file" => {
                let Ok(path) = request.url.to_file_path() else {
                    return delivery.finish(Err("invalid file URL".into()));
                };
                let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= INLINE_BYTES)
                    && !crate::native_image::needs_native_decoder(&path);
                match &self.loader.remote {
                    Some((_, executor)) if !small => executor
                        .spawn(async move { delivery.finish(read_local(&path)) })
                        .detach(),
                    _ => delivery.finish(read_local(&path)),
                }
            }
            "http" | "https" => match &self.loader.remote {
                Some((http, executor)) => {
                    let http = http.clone();
                    executor
                        .spawn(async move {
                            let result = read_remote(&*http, &delivery.url).await;
                            delivery.finish(result.map_err(|e| format!("{e:#}")));
                        })
                        .detach();
                }
                None => delivery.finish(Err("offline".into())),
            },
            scheme => {
                let err = format!("unsupported scheme {scheme}");
                delivery.finish(Err(err));
            }
        }
    }
}

fn read_local(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    // Reading a device or a pipe could block forever.
    if !meta.is_file() || meta.len() > MAX_LOCAL_BYTES {
        return Err("not a regular file, or too large".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if crate::native_image::needs_native_decoder(path) {
        return native_to_png(&bytes).ok_or_else(|| "macOS could not decode this image".into());
    }
    Ok(bytes)
}

/// Converts an image only macOS can decode (HEIC, AVIF, …) to PNG.
fn native_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = crate::native_image::decode(bytes).ok()?;
    let size = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let rgba = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
    let mut out = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

async fn read_remote(http: &dyn HttpClient, url: &str) -> anyhow::Result<Vec<u8>> {
    let mut response = http.get(url, AsyncBody::empty(), true).await?;
    anyhow::ensure!(response.status().is_success(), "HTTP {}", response.status());
    let mut body = Vec::new();
    response.body_mut().read_to_end(&mut body).await?;
    Ok(body)
}
