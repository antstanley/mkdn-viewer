//! Each document owns its image requests. A new load never reuses stale path keys.
use gpui::{
    App, AppContext, Entity, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource,
    Window,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};

type Loaded = Option<Result<Arc<RenderImage>, ImageCacheError>>;

/// An image GPUI loads itself, or one macOS ImageIO decodes (HEIC, AVIF, RAW, …).
enum Item {
    Gpui(ImageCacheItem),
    Native(Rc<RefCell<Loaded>>),
}

impl Item {
    fn new(key: &Resource, window: &Window, cx: &mut App) -> Self {
        let Resource::Path(path) = key else {
            return Self::Gpui(ImageCacheItem::new(key, cx));
        };
        if !crate::native_image::needs_native_decoder(path) {
            return Self::Gpui(ImageCacheItem::new(key, cx));
        }
        let slot = Rc::new(RefCell::new(None));
        let path = path.clone();
        let decode = cx.background_spawn(async move {
            let bytes = std::fs::read(&*path).map_err(|e| ImageCacheError::Io(Arc::new(e)))?;
            crate::native_image::decode(&bytes)
                .map_err(|e| ImageCacheError::Other(Arc::new(e)))
        });
        let view = window.current_view();
        let done = slot.clone();
        cx.spawn(async move |cx| {
            let result = decode.await;
            *done.borrow_mut() = Some(result);
            cx.update(|cx| cx.notify(view));
        })
        .detach();
        Self::Native(slot)
    }

    fn get(&self) -> Loaded {
        match self {
            Self::Gpui(item) => item.get(),
            Self::Native(slot) => slot.borrow().clone(),
        }
    }

    fn use_image(&self, window: &Window) -> Loaded {
        match self {
            Self::Gpui(item) => item.use_image(window),
            Self::Native(slot) => slot.borrow().clone(),
        }
    }
}

struct Entry {
    key: Resource,
    item: Item,
    frame: u64,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Images {
    entries: VecDeque<Entry>,
    bytes: usize,
    frame: u64,
}

impl Images {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let images = cx.new(|_| Self::default());
        cx.observe_release(&images, |cache, cx| {
            for entry in cache.entries.drain(..) {
                if let Some(Ok(image)) = entry.item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        images
    }

    pub fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }
}

impl ImageCache for Images {
    fn load(
        &mut self,
        key: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let mut entry = self
            .entries
            .iter()
            .position(|e| &e.key == key)
            .and_then(|i| self.entries.remove(i))
            .unwrap_or_else(|| Entry {
                key: key.clone(),
                item: Item::new(key, window, cx),
                frame: self.frame,
                bytes: 0,
            });
        entry.frame = self.frame;
        let result = entry.item.use_image(window);
        if entry.bytes == 0
            && let Some(Ok(image)) = &result
        {
            entry.bytes = (0..image.frame_count())
                .filter_map(|i| image.as_bytes(i))
                .map(<[u8]>::len)
                .sum();
            self.bytes += entry.bytes;
        }
        self.entries.push_back(entry);
        // Keep the current visible set even when a single image exceeds the budget.
        while (self.bytes > 96 * 1024 * 1024 || self.entries.len() > 64)
            && self.entries.front().is_some_and(|e| e.frame != self.frame)
        {
            let stale = self.entries.pop_front().unwrap();
            self.bytes -= stale.bytes;
            if let Some(Ok(image)) = stale.item.get() {
                cx.drop_image(image, Some(window));
            }
        }
        result
    }
}
