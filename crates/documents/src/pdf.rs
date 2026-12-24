//! The text of a PDF, page by page.

use pdf_extract::{Error, OutputError, PlainTextOutput};

use crate::{Document, MAX_TEXT, Refusal, tidy};

pub(crate) fn read(bytes: &[u8]) -> Result<Document, Refusal> {
    let mut pdf = pdf_extract::Document::load_mem(bytes).map_err(|e| refusal(&e))?;
    if pdf.is_encrypted() {
        // Many files are encrypted only to forbid printing or copying; they open with an
        // empty password.
        pdf.decrypt("").map_err(|e| refusal(&e))?;
    }
    let pages = u32::try_from(pdf.get_pages().len()).map_err(|_| Refusal::TooLong)?;
    let mut text = String::new();
    let mut pages_without_text = 0;
    for page in 1..=pages {
        let mut written = String::new();
        // A page that cannot be read refuses the file: a gap nobody mentions would make the
        // model answer as if it had read everything.
        pdf_extract::output_doc_page(&pdf, &mut PlainTextOutput::new(&mut written), page).map_err(
            |e| match e {
                OutputError::PdfError(e) => refusal(&e),
                _ => Refusal::Damaged,
            },
        )?;
        let written = tidy(&written);
        if written.trim().is_empty() {
            pages_without_text += 1;
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&written);
        if text.len() > MAX_TEXT {
            return Err(Refusal::TooLong);
        }
    }
    if pages == 0 {
        return Err(Refusal::Damaged);
    }
    if text.is_empty() {
        return Err(Refusal::Scanned);
    }
    Ok(Document {
        text,
        pages: Some(pages),
        pages_without_text,
    })
}

fn refusal(error: &Error) -> Refusal {
    match error {
        Error::Decryption(_) | Error::InvalidPassword => Refusal::Password,
        _ => Refusal::Damaged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF with a page for each of `pages`; an empty string is a page that draws a line and
    /// says nothing, like a scan.
    fn pdf(pages: &[&str]) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Count {} /Kids [{}] >>",
                pages.len(),
                (0..pages.len())
                    .map(|i| format!("{} 0 R", 4 + i * 2))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
             /Encoding /WinAnsiEncoding >>"
                .to_owned(),
        ];
        for (i, text) in pages.iter().enumerate() {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R >> >> >>",
                5 + i * 2
            ));
            let content = if text.is_empty() {
                "0 0 m 100 100 l S".to_owned()
            } else {
                format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET")
            };
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        let mut out = "%PDF-1.4\n".to_owned();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
        }
        let table = out.len();
        out.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for offset in offsets {
            out.push_str(&format!("{offset:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            objects.len() + 1
        ));
        out.into_bytes()
    }

    #[test]
    fn pages_follow_each_other() {
        let read = read(&pdf(&["Rent is 900.", "Notice: two months."])).unwrap();
        assert_eq!(read.text, "Rent is 900.\n\nNotice: two months.");
        assert_eq!(read.pages, Some(2));
        assert_eq!(read.pages_without_text, 0);
    }

    #[test]
    fn pages_without_text_are_counted() {
        let some = read(&pdf(&["Rent is 900.", "", ""])).unwrap();
        assert_eq!((some.pages, some.pages_without_text), (Some(3), 2));
        assert_eq!(read(&pdf(&["", ""])), Err(Refusal::Scanned));
        assert_eq!(read(&pdf(&[])), Err(Refusal::Damaged));
    }

    #[test]
    fn a_file_cut_in_the_middle_is_damaged() {
        let whole = pdf(&["Rent is 900."]);
        assert_eq!(read(&whole[..whole.len() / 2]), Err(Refusal::Damaged));
    }
}
