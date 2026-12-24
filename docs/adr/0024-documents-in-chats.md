# 0024. Documents in chats

Accepted, 2026-12-24.

## Context

People want to ask about a file they have: a contract, a paper, a log, a source file. Until
now they had to open it elsewhere and paste its text. A model reads text, so the app has to
get the text out of the file, and files from elsewhere are hostile input.

## Decision

### What can be attached

Text in any extension (source code, Markdown, CSV, logs), PDF with a text layer, and Word's
`.docx`. What a file is, its content decides, not its name: `%PDF-` at the start, a zip with
`word/document.xml`, or bytes that read as UTF-8 or as UTF-16 with a byte order mark. At most
4 documents per message, 50 MB per file and 4 MB of text from each. A PDF of scanned pages has
no text; it is refused with that reason, and one where only some pages are scans is attached with
a note that says how many. Any model can be asked about a document; images still
need one that reads images.

### Reading happens in another process

The app starts its own executable with a hidden argument, as it starts the runtime (ADR 0002):
suspended, in a job that ends with the app, environment cleared, no window. The job also limits
its memory to 1 GB, and the app ends it after 30 seconds. The app opens the file itself and
sends the bytes through the child's stdin; text comes back through stdout, cut off at the text
limit. The child gets no path and needs no network or data folder. The job lets it start no
other process, and a crash leaves no Windows error report, which could hold the document.

A parser that panics, loops or asks for all memory then costs one refused document. In the
app's own process a panic would close it with a reply half written: release builds abort.

### Keeping

Schema 16 adds `documents`: the message, the position, the file name without its folder, the
number of pages when known, and the text. They go with their message. The file itself is
neither copied nor remembered, so a chat keeps working after the file is moved, and a changed
file has to be attached again. The search over chats does not look in documents.

### Sending

A document goes before the text of the message it is attached to, between two lines that name
it. It is never shortened silently. When the message with its documents does not fit the
model's context, it is kept in the chat and not sent: the app says how much it takes and how much
there is, and offers the longer context when this computer has the memory for it.

When a chat is trimmed (ADR 0023), the documents of the trimmed part are left out, the line in
the chat says so, and attaching again brings one back. The user's messages that go along after
a trim are taken without their documents.

A remote server gets the text like any other message; the model button says where words go.

## Rejected

- Searching the document for the parts that match the question. It needs an embedding model,
  its memory and an index, and answers about the whole document ("summarize this") get worse.
  Worth doing once whole documents work and people hit the limit.
- Cutting a long document to what fits. The model answers as if it had read everything.
- Keeping the original file. It can be large and may hold more than the user meant to keep.
- Pictures of scanned pages sent to a model that reads images: slow, and small models misread
  them.

## Threat model

- A file built to exploit or stall the parser: see the process above. The child runs as the
  user, so code execution in it is not contained; the parsers are safe Rust, which leaves
  panics, loops and memory.
- A zip or a PDF stream that unpacks to gigabytes: the text limit and the memory limit.
- Text in a document that gives the model orders. The app gives the model no tools in a chat,
  so it can change only what the model says. This has to be looked at again before a chat gets
  tools.
- Document text and file names are user content: never in logs.

## The PDF library

`pdf-extract` (MIT). A program with nothing else in it is 1.8 MB. Measured on files made for
this and one paper from arXiv:

- Russian, Ukrainian and English text, typographic quotes, a table (one line per row) and two
  columns come out right and in reading order.
- 300 pages, 1.1 million characters: 0.7 s. The 15-page paper with formulas: 0.4 s.
- A PDF cut off in the middle is refused with an error.

`pdf_oxide` was tried too: the same small program with it is 14.6 MB, more than the whole app.
PDFium is a C++ library, several megabytes to ship and to keep patched.

Tried through the app's own reader (debug build): a PDF page and a `.docx` that unpack to 2 GB and
more, and XML of 22 million elements, are refused in under a second, by the memory limit or the
text limit. A PDF of scans and one with a password are refused with their reason; one encrypted
only to forbid printing is read. A text file in Windows-1251 is refused as not UTF-8: guessing an
old encoding wrong would give the model nonsense that looks read.
