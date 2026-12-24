//! What is attached to a message: images (docs/adr/0014-images-in-chats.md) and documents
//! (docs/adr/0024-documents-in-chats.md), picked, dropped or pasted, and prepared off the UI
//! thread.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use documents::{MAX_FILE, MAX_TEXT, READ_TIMEOUT, ReadError, Refusal};
use gpui::{
    AnyElement, Context, Div, ExternalPaths, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, PathPromptOptions, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, div, img, prelude::FluentBuilder, px,
};
use net::Cancel;
use store::{
    Attachments, DocumentFile, ImageError, ImageFile, MAX_DOCUMENTS, MAX_IMAGES, NewDocument,
};

use crate::format;
use crate::icons::icon;
use crate::shell::Shell;
use crate::text::{count, tr};
use crate::theme::Theme;
use crate::widgets::{icon_button, tooltip};

const STRIP_SIDE: f32 = 64.;
const MESSAGE_SIDE: f32 = 160.;
const DOCUMENT_WIDTH: f32 = 240.;

/// A document waiting in the message box.
#[derive(Debug, Clone)]
struct Waiting {
    name: String,
    pages: Option<u32>,
    size: u64,
    document: NewDocument,
}

/// The files waiting in the message box.
#[derive(Debug, Default)]
pub(crate) struct Attached {
    images: Vec<ImageFile>,
    documents: Vec<Waiting>,
    /// Files still being prepared.
    preparing: usize,
    /// Stops the preparing.
    cancel: Cancel,
    problem: Option<SharedString>,
    /// What to know about a document that was attached.
    note: Option<SharedString>,
    /// Bumped when the box is emptied, so a file prepared for it afterwards is dropped.
    generation: u64,
}

impl Attached {
    pub(crate) fn busy(&self) -> bool {
        self.preparing > 0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.images.is_empty() && self.documents.is_empty()
    }

    pub(crate) fn has_images(&self) -> bool {
        !self.images.is_empty()
    }

    /// What goes with the message.
    pub(crate) fn contents(&self) -> Attachments {
        Attachments {
            images: self.images.clone(),
            documents: self.documents.iter().map(|d| d.document.clone()).collect(),
        }
    }

    /// Empties the box.
    pub(crate) fn clear(&mut self) {
        self.stop_preparing();
        self.problem = None;
        self.note = None;
        self.images.clear();
        self.documents.clear();
    }

    fn stop_preparing(&mut self) {
        std::mem::take(&mut self.cancel).cancel();
        self.generation += 1;
        self.preparing = 0;
    }

    /// Puts a sent message's files back, to edit it.
    pub(crate) fn replace(&mut self, images: Vec<ImageFile>, documents: &[DocumentFile]) {
        self.clear();
        self.images = images;
        self.documents = documents
            .iter()
            .map(|d| Waiting {
                name: d.name.clone(),
                pages: d.pages,
                size: d.size,
                document: NewDocument::CopyOf(d.id),
            })
            .collect();
    }

    fn add(&mut self, prepared: Prepared) {
        match prepared {
            Prepared::Image(_) if self.images.len() >= MAX_IMAGES => {
                self.problem = Some(
                    count!(
                        MAX_IMAGES,
                        "A message can carry 1 image.",
                        "A message can carry {n} images."
                    )
                    .into(),
                );
            }
            Prepared::Image(image) => self.images.push(image),
            Prepared::Document { .. } if self.documents.len() >= MAX_DOCUMENTS => {
                self.problem = Some(
                    count!(
                        MAX_DOCUMENTS,
                        "A message can carry 1 document.",
                        "A message can carry {n} documents."
                    )
                    .into(),
                );
            }
            Prepared::Document {
                waiting,
                pages_without_text,
            } => {
                if let (Some(pages), 1..) = (waiting.pages, pages_without_text) {
                    self.note = Some(
                        tr!(
                            "{name}: {missing} of {pages} pages are pictures, so the model will \
                             not see what they say.",
                            name = waiting.name,
                            missing = pages_without_text,
                            pages
                        )
                        .into(),
                    );
                }
                self.documents.push(waiting);
            }
        }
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

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr("Attach").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| {
                    // What comes next is the question, not another file.
                    this.chats.focus_composer = true;
                    this.attach_files(paths, cx);
                });
            }
        })
        .detach();
    }

    /// Files dropped on the chat.
    pub(crate) fn drop_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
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
        let no_images = (!self.chat_reads_images()).then(|| self.no_images_reason());
        let attached = &mut self.attached;
        let taken = attached.images.len() + attached.documents.len() + attached.preparing;
        let room = (MAX_IMAGES + MAX_DOCUMENTS).saturating_sub(taken);
        attached.note = None;
        attached.problem = (sources.len() > room).then(|| {
            tr!(
                "A message can carry {images} images and {documents} documents.",
                images = MAX_IMAGES,
                documents = MAX_DOCUMENTS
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
        let cancel = attached.cancel.clone();
        let dir = self.folder.images_dir();
        let prepared = cx.background_executor().spawn(async move {
            sources
                .into_iter()
                .map_while(|source| {
                    (!cancel.is_cancelled())
                        .then(|| prepare_one(source, &dir, no_images.as_ref(), &cancel))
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
                for result in results {
                    match result {
                        Ok(prepared) => attached.add(prepared),
                        Err(problem) => attached.problem = Some(problem),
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

    fn remove_image(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.attached.images.len() {
            self.attached.images.remove(ix);
            self.attached.problem = None;
            cx.notify();
        }
    }

    fn remove_document(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.attached.documents.len() {
            self.attached.documents.remove(ix);
            self.attached.problem = None;
            self.attached.note = None;
            cx.notify();
        }
    }

    /// The button in the message box that attaches files.
    pub(crate) fn attach_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = if self.chat_reads_images() {
            tr("Attach images or documents: text, PDF or Word")
        } else {
            tr("Attach documents: text, PDF or Word. This model does not read images.")
        };
        icon_button(
            "attach",
            "paperclip",
            label,
            &self.theme,
            cx.listener(|this, _, _, cx| this.pick_files(cx)),
        )
        .into_any_element()
    }

    /// The files waiting to be sent, and what went wrong with the last one.
    pub(crate) fn attached_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let attached = &self.attached;
        if attached.is_empty() && attached.preparing == 0 && attached.problem.is_none() {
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
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_image(ix, cx)))
                        .child(icon("x", 12., t.text)),
                )
        });
        let documents = attached.documents.iter().enumerate().map(|(ix, d)| {
            document_card(&d.name, d.pages, d.size, &t).child(icon_button(
                ("undocument", ix),
                "x",
                tr("Remove document"),
                &t,
                cx.listener(move |this, _, _, cx| this.remove_document(ix, cx)),
            ))
        });
        let preparing = (attached.preparing > 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(count!(
                    attached.preparing,
                    "Reading 1 file",
                    "Reading {n} files"
                ))
                .child(icon_button(
                    "stop-reading",
                    "x",
                    tr("Stop reading"),
                    &t,
                    cx.listener(|this, _, _, cx| {
                        this.attached.stop_preparing();
                        cx.notify();
                    }),
                ))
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
                        .children(documents),
                )
                .children(preparing)
                .when_some(attached.note.clone(), |d, note| {
                    d.child(div().text_size(px(12.)).text_color(t.warning).child(note))
                })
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

    /// A sent message's documents. The files were not kept, so there is nothing to open.
    pub(crate) fn message_documents(&self, documents: &[DocumentFile]) -> Option<AnyElement> {
        if documents.is_empty() {
            return None;
        }
        let cards = documents
            .iter()
            .map(|d| document_card(&d.name, d.pages, d.size, &self.theme));
        Some(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.))
                .children(cards)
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

/// A file that can go with the message.
enum Prepared {
    Image(ImageFile),
    Document {
        waiting: Waiting,
        pages_without_text: u32,
    },
}

/// Reads one file. `no_images` is why the chat takes no images, if it does not. The error is
/// what to tell the user.
fn prepare_one(
    source: Source,
    images_dir: &Path,
    no_images: Option<&SharedString>,
    cancel: &Cancel,
) -> Result<Prepared, SharedString> {
    let name = source.name();
    let image = |bytes: Result<Vec<u8>, ImageError>| {
        if let Some(reason) = no_images {
            return Err(reason.clone());
        }
        bytes
            .and_then(|bytes| store::prepare_image(images_dir, &bytes))
            .map(Prepared::Image)
            .map_err(|error| tr!("{name} was not attached: {error}.", name, error).into())
    };
    match source {
        Source::Bytes(bytes) => image(Ok(bytes)),
        Source::File(path) if store::is_image_file(&path) => image(store::read_image_file(&path)),
        Source::File(path) => {
            let read = read_document(&path, cancel);
            let document = read.map_err(|error| document_problem(&name, &error))?;
            Ok(Prepared::Document {
                waiting: Waiting {
                    name: name.clone(),
                    pages: document.pages,
                    size: document.text.len() as u64,
                    document: NewDocument::Read {
                        name,
                        pages: document.pages,
                        text: document.text.into(),
                    },
                },
                pages_without_text: document.pages_without_text,
            })
        }
    }
}

fn read_document(path: &Path, cancel: &Cancel) -> Result<documents::Document, ReadError> {
    let bytes = documents::read_file(path)?;
    let exe = std::env::current_exe().map_err(ReadError::Start)?;
    documents::read_apart(&exe, bytes, READ_TIMEOUT, || cancel.is_cancelled())
}

fn document_problem(name: &str, error: &ReadError) -> SharedString {
    let megabytes = |bytes: u64| bytes / 1_000_000;
    match error {
        ReadError::File(error) | ReadError::Start(error) => {
            tr!("{name} was not attached: {error}.", name, error)
        }
        ReadError::TooLarge => tr!(
            "{name} was not attached: it is larger than {limit} MB.",
            name,
            limit = megabytes(MAX_FILE)
        ),
        ReadError::TimedOut => tr!(
            "{name} was not attached: it could not be read in {seconds} seconds.",
            name,
            seconds = READ_TIMEOUT.as_secs()
        ),
        ReadError::Refused(Refusal::Unsupported) => tr!(
            "{name} was not attached: only text, PDF and Word (.docx) files can be read. An old \
             text file may have to be saved as UTF-8 first.",
            name
        ),
        ReadError::Refused(Refusal::OldOffice) => tr!(
            "{name} was not attached: it is an old Office file or has a password. Save it as \
             .docx without a password.",
            name
        ),
        ReadError::Refused(Refusal::Password) => tr!(
            "{name} was not attached: it has a password. Save a copy without one.",
            name
        ),
        ReadError::Refused(Refusal::Empty) => {
            tr!("{name} was not attached: there is no text in it.", name)
        }
        ReadError::Refused(Refusal::Scanned) => tr!(
            "{name} was not attached: its pages are pictures, with no text in them.",
            name
        ),
        ReadError::Refused(Refusal::TooLong) => tr!(
            "{name} was not attached: it has more than {limit} MB of text.",
            name,
            limit = megabytes(MAX_TEXT as u64)
        ),
        ReadError::Refused(Refusal::Damaged) | ReadError::Stopped | ReadError::Cancelled => tr!(
            "{name} was not attached: it is damaged or cannot be read.",
            name
        ),
    }
    .into()
}

/// A document's name, and how long it is.
fn document_card(name: &str, pages: Option<u32>, size: u64, t: &Theme) -> Div {
    let text = tr!("{size} of text", size = format::bytes(size));
    let length = match pages {
        Some(pages) => format!("{}, {text}", count!(pages, "1 page", "{n} pages")),
        None => text,
    };
    div()
        .w(px(DOCUMENT_WIDTH))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.divider)
        .bg(t.panel)
        .child(icon("file-text", 16., t.text_muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(SharedString::from(name.to_owned())))
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(length),
                ),
        )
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
