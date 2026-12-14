# 0014. Images in chats

Accepted, 2026-12-14.

## Context

Models such as Gemma 3, Qwen2.5-VL and SmolVLM read images through a second GGUF file, a
projector (`mmproj-*.gguf`), which llama-server loads with `--mmproj` and which turns an
image into tokens the model reads. Without it the same model reads text only. Images are
user content: they stay on this computer, are kept like messages and go only to the
runtime.

## Decision

### Which models read images

A model reads images when a projector for it lies in the same folder: a `.gguf` file whose
name starts with `mmproj`, whose header says `general.architecture` is `clip` with a vision
encoder, and whose `clip.vision.projection_dim`, when present, equals the model's
`<arch>.embedding_length`. This is how Hugging Face repositories, LM Studio and llama.cpp's
own `-hf` lay them out, so imported folders work as they are. With several candidates the
app takes F16, then BF16, then Q8_0, then the smallest; at most 256 entries of a folder are
looked at, and each header is read with the limits of the model import.

The check runs with the other file checks when the model list loads, off the UI thread.
Nothing is stored: moving or deleting the projector changes the answer at the next check.

Discover lists a repository's projectors apart from its models. Downloading a model from a
repository that has one downloads the chosen projector first, pinned by its SHA-256 like
the model (ADR 0008), into the same folder; the progress is one figure for both. Deleting
the last managed model of a folder deletes the managed projectors in it too. A projector
next to an imported model is the user's and is never deleted.

### Memory

llama.cpp's planner does not take a projector (`llama-fit-params` refuses `--mmproj`), so
the estimate adds the projector's file size to the weights on the graphics card, or in
memory when the model runs on the processor, which is where llama-server puts it. Its
working buffers, tens of megabytes, are not in the estimate. After load, the measured bar
counts the projector from the server's log (`load_hparams: model size`, placed on the
device `mtmd_backends` names) and its compute buffers like the model's.

If the server fails to start with the projector, it is started again without it, the chat
works with text, and the model is marked as not reading images until the app restarts.

### Attaching and keeping images

An image is attached with a button in the message box, by dropping files on the chat, or
by pasting from the clipboard (the PNG, JPEG or GIF formats that screenshot tools and
browsers put there). Only when the chosen model reads images; otherwise the button says why
it is off. PNG, JPEG, WebP, GIF (first frame) and BMP are read; at most 8 images per
message and 30 MB per file, and decoding is refused beyond 16,384 px on a side or 320 MB of
pixels. Images are prepared one after another, so a handful of large photos is never
decoded at once.

Each image is decoded off the UI thread, scaled down to 1,536 px on its longest side when
larger (vision encoders resize to less than that, and a larger image only costs tokens),
flattened on white and encoded as JPEG at quality 90 into `images\<sha256>.jpg` in the data
folder, plus a thumbnail of 320 px, `images\<sha256>.thumb.jpg`. Files are written
atomically. The original stays where it was; the app never keeps a copy of it, nor any
metadata it carried (EXIF, location), since only pixels are re-encoded.

Schema 8 adds `attachments`: the message, the position, the file name and its size in
pixels, deleted with the message. The window shows only thumbnails, so a chat with many
images costs their thumbnails, not the full pictures; clicking one opens the image in the
system viewer.

An image file no message refers to is deleted: after a chat is deleted, and once at start.
Images attached to a message box but not sent yet are kept by that sweep.

### Sending

A user message with images is sent in the OpenAI form: content as an array of a text part
and `image_url` parts holding `data:image/jpeg;base64,...`. The files are read off the UI
thread for each request. When the chat's model does not read images, sending a message
with images is refused with that reason, and earlier images in the conversation are left
out of what is sent.

The local API (ADR 0012) stays text-only: it rebuilds each message from its text and
refuses other parts. llama-server fetches an `image_url` that is an `http` address itself,
which would let a caller make it reach the network, offline mode or not.

Counting the conversation for the context limit counts text only: the runtime's template
turns an image into a marker, and how many tokens an image takes is known only once the
runtime reads it. A conversation that ends up too long for the context is refused by the
runtime with the message that says so.

## Rejected

- Storing the projector's path in the database: it goes stale when files move, and the
  folder convention is what every other tool uses.
- Keeping the original image file: it can be large and carries metadata the user did not
  mean to keep; the model never sees more than the scaled copy.
- Images as blobs in the database: the database stays small and quick to copy, and the
  files can be cleaned and measured on their own.
- Letting GPUI decode the stored images for display: a 1,536 px image is 9 MB of pixels
  once decoded, and a long chat would hold many.
- Sending images by path or URL: llama-server would read files or fetch addresses on our
  behalf; data URLs keep it to bytes the app chose.

## Failure modes

- A file that is not an image, too large, or broken: refused with the reason when attached.
- The disk is full while an image is written: the temporary file is removed and the image
  is not attached.
- An image file deleted from `images\` behind the app's back: the thumbnail shows as
  missing, and sending refuses with a message to remove it.
- A projector the runtime cannot load: see Memory.

## Threat model

Image files are hostile input. They are decoded by the `image` crate (already linked for
GPUI) with limits on dimensions and allocation, and the decoder sees only files the user
chose, dropped or pasted. File names stored in the database are checked against the
pattern the app gives (`<64 hex digits>.jpg`) before they become paths, so a damaged
database cannot point outside `images\`. Projector files are GGUF headers read with the
model import's limits; a projector is loaded only from the model's own folder. The runtime receives re-encoded JPEG bytes, never the original file. Logs
never contain image data or paths; failures are logged by class.
