//! Images attached to a message (docs/adr/0014-images-in-chats.md): picked, dropped or
//! pasted, prepared off the UI thread, and shown as thumbnails.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{
    AnyElement, Context, ExternalPaths, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    PathPromptOptions, SharedString, StatefulInteractiveElement, Styled, StyledImage, div, img,
    prelude::FluentBuilder, px,
};
use store::{ImageError, ImageFile, MAX_IMAGES};

use crate::icons::icon;
use crate::shell::Shell;
use crate::text::{count, tr};
use crate::widgets::{icon_button, tooltip};

const STRIP_SIDE: f32 = 64.;
const MESSAGE_SIDE: f32 = 160.;

/// The images waiting in the message box.
#[derive(Debug, Default)]
pub(crate) struct Attached {
    pub(crate) images: Vec<ImageFile>,
    /// Images still being prepared.
    preparing: usize,
    problem: Option<SharedString>,
    /// Bumped when the box is emptied, so an image prepared for it afterwards is dropped.
    generation: u64,
}

impl Attached {
    pub(crate) fn busy(&self) -> bool {
        self.preparing > 0
    }

    /// Takes the images to send and empties the box.
    pub(crate) fn take(&mut self) -> Vec<ImageFile> {
        self.generation += 1;
        self.preparing = 0;
        self.problem = None;
        std::mem::take(&mut self.images)
    }

    /// Puts a sent message's images back, to edit it.
    pub(crate) fn replace(&mut self, images: Vec<ImageFile>) {
        self.take();
        self.images = images;
    }

    fn files(&self) -> HashSet<String> {
        self.images.iter().map(|i| i.file.clone()).collect()
    }
}

impl Shell {
    /// Whether the chat's model reads images: it has a projector next to it.
    pub(crate) fn chat_reads_images(&self) -> bool {
        self.chat_model()
            .is_some_and(|m| self.projector(m.id).is_some())
    }

    pub(crate) fn pick_images(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr("Attach").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.attach_files(paths, cx));
            }
        })
        .detach();
    }

    /// Files dropped on the chat.
    pub(crate) fn drop_images(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if !self.chat_reads_images() {
            self.attached.problem = Some(self.no_images_reason());
            cx.notify();
            return;
        }
        self.attach_files(paths.paths().to_vec(), cx);
    }

    /// An image pasted into the message box.
    pub(crate) fn paste_image(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if !self.chat_reads_images() {
            self.attached.problem = Some(self.no_images_reason());
            cx.notify();
            return;
        }
        self.prepare(vec![Source::Bytes(bytes)], cx);
    }

    fn attach_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.prepare(paths.into_iter().map(Source::File).collect(), cx);
    }

    /// Prepares `sources` one after another, so that they keep their order and a few large
    /// photos are not decoded at once.
    fn prepare(&mut self, mut sources: Vec<Source>, cx: &mut Context<Self>) {
        let attached = &mut self.attached;
        let room = MAX_IMAGES.saturating_sub(attached.images.len() + attached.preparing);
        attached.problem = (sources.len() > room).then(|| {
            count!(
                MAX_IMAGES,
                "A message can carry 1 image.",
                "A message can carry {n} images."
            )
            .into()
        });
        sources.truncate(room);
        if sources.is_empty() {
            cx.notify();
            return;
        }
        let count = sources.len();
        attached.preparing += count;
        let generation = attached.generation;
        let dir = self.folder.images_dir();
        let prepared = cx.background_executor().spawn(async move {
            sources
                .into_iter()
                .map(|source| {
                    let name = source.name();
                    let bytes = match source {
                        Source::File(path) => store::read_image_file(&path),
                        Source::Bytes(bytes) => Ok(bytes),
                    };
                    (
                        name,
                        bytes.and_then(|bytes| store::prepare_image(&dir, &bytes)),
                    )
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let results = prepared.await;
            let _ = this.update(cx, |this, cx| {
                let attached = &mut this.attached;
                if attached.generation != generation {
                    return;
                }
                attached.preparing = attached.preparing.saturating_sub(count);
                for (name, result) in results {
                    match result {
                        Ok(image) => attached.images.push(image),
                        Err(error) => attached.problem = Some(image_problem(&name, &error)),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn no_images_reason(&self) -> SharedString {
        if self.chat_remote().is_some() {
            return tr(
                "Remote models are sent text only. Remove the images, or choose a model in My \
                 models marked Reads images.",
            )
            .into();
        }
        match self.chat_model() {
            Some(m) => tr!(
                "{name} does not read images. Choose a model marked Reads images in My models.",
                name = m.display_name()
            )
            .into(),
            None => tr("Choose a model for this chat first.").into(),
        }
    }

    fn remove_attached(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.attached.images.len() {
            self.attached.images.remove(ix);
            self.attached.problem = None;
            cx.notify();
        }
    }

    /// The button in the message box that attaches images.
    pub(crate) fn attach_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        if self.chat_reads_images() {
            icon_button(
                "attach",
                "image-plus",
                tr("Attach images"),
                &t,
                cx.listener(|this, _, _, cx| this.pick_images(cx)),
            )
            .into_any_element()
        } else {
            div()
                .id("attach-off")
                .size(px(28.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .opacity(0.45)
                .tooltip(tooltip(
                    tr(
                        "This model does not read images. Models that do are marked Reads images \
                         in My models.",
                    ),
                    t,
                ))
                .child(icon("image-plus", 16., t.text_muted))
                .into_any_element()
        }
    }

    /// The images waiting to be sent, and what went wrong with the last one.
    pub(crate) fn attached_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let attached = &self.attached;
        if attached.images.is_empty() && attached.preparing == 0 && attached.problem.is_none() {
            return None;
        }
        let dir = self.folder.images_dir();
        let hover = t.hover;
        let thumbs = attached.images.iter().enumerate().map(|(ix, image)| {
            let path = store::thumbnail_path(&dir, &image.file);
            div()
                .relative()
                .size(px(STRIP_SIDE))
                .flex_none()
                .rounded(px(6.))
                .overflow_hidden()
                .border_1()
                .border_color(t.divider)
                .bg(t.panel)
                .when_some(path, |d, path| {
                    d.child(
                        img(path)
                            .image_cache(&self.chats.pictures)
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .child(
                    div()
                        .id(("unattach", ix))
                        .absolute()
                        .top(px(3.))
                        .right(px(3.))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(t.bg)
                        .border_1()
                        .border_color(t.divider)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .tooltip(tooltip(tr("Remove image"), t))
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_attached(ix, cx)))
                        .child(icon("x", 12., t.text)),
                )
        });
        let preparing = (attached.preparing > 0).then(|| {
            div()
                .size(px(STRIP_SIDE))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .border_1()
                .border_color(t.divider)
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(tr("Reading"))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .children(thumbs)
                        .children(preparing),
                )
                .when_some(attached.problem.clone(), |d, problem| {
                    d.child(div().text_size(px(12.)).text_color(t.error).child(problem))
                })
                .into_any_element(),
        )
    }

    /// A sent message's images. Clicking one opens it in the system's viewer.
    pub(crate) fn message_images(
        &self,
        message_id: i64,
        images: &[ImageFile],
    ) -> Option<AnyElement> {
        if images.is_empty() {
            return None;
        }
        let t = self.theme;
        let dir = self.folder.images_dir();
        let thumbs = images.iter().enumerate().map(|(ix, image)| {
            let (w, h) = fit(image.width, image.height, MESSAGE_SIDE);
            let full = store::image_path(&dir, &image.file);
            let thumb = store::thumbnail_path(&dir, &image.file);
            div()
                .id(("image", (message_id as u64) << 4 | ix as u64))
                .w(px(w))
                .h(px(h))
                .flex_none()
                .rounded(px(8.))
                .overflow_hidden()
                .border_1()
                .border_color(t.divider)
                .bg(t.panel)
                .cursor_pointer()
                .tooltip(tooltip(
                    tr!(
                        "{width} \u{00d7} {height} px. Click to open.",
                        width = image.width,
                        height = image.height
                    ),
                    t,
                ))
                .when_some(thumb, |d, thumb| {
                    d.child(
                        img(thumb)
                            .image_cache(&self.chats.pictures)
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .when_some(full, |d, full| {
                    d.on_click(move |_, _, cx| cx.open_with_system(&full))
                })
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.))
                .children(thumbs)
                .into_any_element(),
        )
    }

    /// Deletes image files no message refers to, keeping those in the message box. At
    /// start, also what an interrupted write left.
    pub(crate) fn sweep_images(&self, at_start: bool, cx: &mut Context<Self>) {
        let files = self.db.image_files();
        let keep = self.attached.files();
        let dir = self.folder.images_dir();
        let background = cx.background_executor().clone();
        cx.spawn(async move |_, _| {
            // Without the list nothing is known to be unused, so nothing is deleted.
            let Ok(referenced) = files.await else {
                return;
            };
            let _ = background
                .spawn(async move { store::sweep_images(&dir, &referenced, &keep, at_start) })
                .await;
        })
        .detach();
    }
}

enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}

impl Source {
    /// What the user calls it, for a message.
    fn name(&self) -> String {
        match self {
            Source::File(path) => path.file_name().map_or_else(
                || tr("The file").to_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
            Source::Bytes(_) => tr("The pasted image").to_owned(),
        }
    }
}

fn image_problem(name: &str, error: &ImageError) -> SharedString {
    tr!("{name} was not attached: {error}.", name, error).into()
}

/// `width` by `height` scaled to fit a square of `side`, never larger than it is.
fn fit(width: u32, height: u32, side: f32) -> (f32, f32) {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let scale = (side / w.max(h)).min(1.0);
    ((w * scale).round().max(24.), (h * scale).round().max(24.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_keep_their_shape_inside_the_square() {
        assert_eq!(fit(1536, 768, 160.), (160., 80.));
        assert_eq!(fit(300, 600, 160.), (80., 160.));
        assert_eq!(fit(40, 30, 160.), (40., 30.));
        // A sliver stays big enough to click.
        assert_eq!(fit(1536, 4, 160.), (160., 24.));
    }
}
