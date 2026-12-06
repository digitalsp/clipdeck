use crate::{InternalEvent, UiCommand, app::Internal};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::mpsc::{self, SyncSender},
};
use tiny_skia::{IntSize, Pixmap};
use winit::event_loop::EventLoopProxy;

type Entry = (PathBuf, Option<Pixmap>);
#[derive(Default)]
pub struct ThumbnailCache {
    entries: VecDeque<Entry>,
    pending: HashSet<PathBuf>,
    worker: Option<SyncSender<PathBuf>>,
}
impl ThumbnailCache {
    pub fn new(proxy: EventLoopProxy<UiCommand>) -> Self {
        let (tx, rx) = mpsc::sync_channel::<PathBuf>(32);
        std::thread::spawn(move || {
            for path in rx {
                let decoded = decode(&path);
                if proxy
                    .send_event(UiCommand::Internal(InternalEvent(Internal::Thumbnail(
                        path, decoded,
                    ))))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            worker: Some(tx),
            ..Default::default()
        }
    }
    pub fn complete(&mut self, path: PathBuf, image: Option<Pixmap>) {
        self.pending.remove(&path);
        if self.entries.len() == 32 {
            self.entries.pop_front();
        }
        self.entries.push_back((path, image));
    }
    pub fn get(&mut self, path: &Path) -> Option<&Pixmap> {
        if let Some(i) = self.entries.iter().position(|e| e.0 == path) {
            let e = self.entries.remove(i)?;
            self.entries.push_back(e);
            return self.entries.back()?.1.as_ref();
        }
        if !self.pending.contains(path)
            && self
                .worker
                .as_ref()
                .is_some_and(|w| w.try_send(path.to_owned()).is_ok())
        {
            self.pending.insert(path.to_owned());
        }
        None
    }
}
fn decode(path: &Path) -> Option<Pixmap> {
    let mut reader = image::ImageReader::open(path).ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(4 * 1024 * 1024);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    let size = IntSize::from_wh(rgba.width(), rgba.height())?;
    let mut data = rgba.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = u16::from(px[3]);
        for ch in &mut px[..3] {
            *ch = ((u16::from(*ch) * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recently_displayed_thumbnails_survive_eviction() {
        let mut cache = ThumbnailCache::default();
        for i in 0..32 {
            cache.complete(PathBuf::from(i.to_string()), Pixmap::new(2, 2));
        }
        assert!(cache.get(Path::new("0")).is_some());
        cache.complete(PathBuf::from("32"), Pixmap::new(2, 2));
        assert_eq!(cache.entries.len(), 32);
        assert!(cache.get(Path::new("1")).is_none());
        assert!(cache.get(Path::new("0")).is_some());
    }
}
