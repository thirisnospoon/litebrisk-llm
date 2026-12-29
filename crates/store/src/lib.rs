//! The data folder (docs/adr/0005-data-folder.md): where it is, the files the app keeps in
//! it, and the database (docs/adr/0006-database.md).

mod atomic;
mod chats;
mod db;
mod documents;
mod folder;
mod images;
mod lock;
mod models;
mod projector;
mod projects;
mod prompts;
mod readings;
pub mod relocate;
mod remotes;
mod settings;
mod speeds;
mod stars;
mod usage;

pub use atomic::write as write_file;
pub use chats::{
    Attachments, Chat, Fork, Found, MATCH_END, MATCH_START, MAX_FOUND, Message, MessageUpdate,
    Role, Status,
};
pub use db::{Added, Db, DbError};
pub use documents::{DocumentFile, MAX_DOCUMENTS, NewDocument};
pub use folder::{DataFolder, Environment, FolderError, Source};
pub use images::{
    ImageError, ImageFile, MAX_IMAGE_BYTES, MAX_IMAGES, image_path, is_image_file, prepare_image,
    read_image_file, sweep_images, thumbnail_path,
};
pub use lock::{FolderLock, LockError};
pub use models::{
    ImportError, MAX_LABEL, Model, NewModel, Overrides, Ownership, Thinking, inspect, model_size,
};
pub use projector::{Projector, find_projector};
pub use projects::{MAX_PROJECT_NAME, Project};
pub use prompts::{MAX_PROMPT, Prompt};
pub use readings::{
    READINGS_CAP, reading_file, reading_is_current, reading_of, readings_size, remove_readings,
    trim_readings,
};
pub use remotes::{MAX_SERVER_NAME, RemoteModel, RemoteServer};
pub use settings::{
    Appearance, DiscoverView, Effort, GlobalShortcut, Language, Loaded, RunOn, Settings,
    SettingsError, SettingsProblem, SettingsWriter, Style,
};
pub use speeds::{MAX_SPEED_RUNS, SpeedRun, SpeedTrial};
pub use stars::{MAX_STARRED, Starred, StarredReply};
pub use usage::{Usage, usage};

#[cfg(test)]
pub(crate) mod test_dir {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temp folder, removed when dropped.
    pub(crate) struct TestDir(PathBuf);

    impl TestDir {
        pub(crate) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join("litebrisk-store-tests")
                .join(format!("{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Polls a future to completion on this thread; the database thread wakes it.
    pub(crate) fn block_on<F: std::future::Future>(f: F) -> F::Output {
        use std::sync::Arc;
        use std::task::{Context, Poll, Wake, Waker};
        struct Unpark(std::thread::Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut f = std::pin::pin!(f);
        loop {
            if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
                return out;
            }
            std::thread::park();
        }
    }
}
