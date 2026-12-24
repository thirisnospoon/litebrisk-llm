//! The text of a Word file: a zip with the document as XML inside.

use std::io::{Cursor, Read};

use roxmltree::Node;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::{MAX_TEXT, Refusal, tidy};

/// The most XML of one part that is unpacked. Word wraps a few letters of text in a hundred of
/// markup, so this is far more than the text limit.
const MAX_XML: u64 = 100_000_000;

pub(crate) fn read(bytes: &[u8]) -> Result<String, Refusal> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Refusal::Damaged)?;
    // Spreadsheets, presentations, e-books and plain archives are zips too.
    let mut text = part(&mut archive, "word/document.xml")?.ok_or(Refusal::Unsupported)?;
    for notes in ["word/footnotes.xml", "word/endnotes.xml"] {
        if let Some(notes) = part(&mut archive, notes)? {
            text.push_str("\n\n");
            text.push_str(&notes);
        }
        if text.len() > MAX_TEXT {
            return Err(Refusal::TooLong);
        }
    }
    Ok(tidy(&text))
}

/// The text of the part called `name`, or `None` when the file has no such part.
fn part(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Option<String>, Refusal> {
    let file = match archive.by_name(name) {
        Ok(file) => file,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err(Refusal::Damaged),
    };
    let mut xml = Vec::new();
    file.take(MAX_XML + 1)
        .read_to_end(&mut xml)
        .map_err(|_| Refusal::Damaged)?;
    if xml.len() as u64 > MAX_XML {
        return Err(Refusal::TooLong);
    }
    let xml = String::from_utf8(xml).map_err(|_| Refusal::Damaged)?;
    let document = roxmltree::Document::parse(&xml).map_err(|_| Refusal::Damaged)?;
    let mut text = String::new();
    write_text(document.root(), &mut text);
    Ok(Some(text))
}

/// Appends what `node` says. Elements are told apart by their local names, which are the same
/// in the two namespaces Word writes.
fn write_text(node: Node<'_, '_>, out: &mut String) {
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "t" => out.push_str(child.text().unwrap_or_default()),
            "tab" => out.push('\t'),
            "br" | "cr" => out.push('\n'),
            "noBreakHyphen" => out.push('-'),
            "p" => {
                // The number itself is not in the file: Word counts when it draws.
                if is_list_item(child) {
                    out.push_str("- ");
                }
                write_text(child, out);
                out.push('\n');
            }
            "tr" => {
                let cells: Vec<String> = child
                    .children()
                    .filter(|c| c.has_tag_name_local("tc"))
                    .map(|cell| {
                        let mut text = String::new();
                        write_text(cell, &mut text);
                        text.split_whitespace().collect::<Vec<_>>().join(" ")
                    })
                    .collect();
                out.push_str(&cells.join("\t"));
                out.push('\n');
            }
            // How it looks, a second copy of a drawing for old versions, and the place a
            // passage was moved from.
            "pPr" | "rPr" | "tblPr" | "sectPr" | "Fallback" | "moveFrom" => {}
            _ => write_text(child, out),
        }
    }
}

fn is_list_item(paragraph: Node<'_, '_>) -> bool {
    paragraph
        .children()
        .filter(|c| c.has_tag_name_local("pPr"))
        .any(|p| p.children().any(|c| c.has_tag_name_local("numPr")))
}

trait LocalName {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl LocalName for Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use zip::write::SimpleFileOptions;

    use super::*;

    fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in parts {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn body(xml: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><w:document xmlns:w=\"w\" xmlns:mc=\"mc\"><w:body>{xml}\
             </w:body></w:document>"
        )
    }

    #[test]
    fn paragraphs_lists_and_tables_become_lines() {
        let xml = body(
            "<w:p><w:pPr><w:tabs><w:tab/></w:tabs></w:pPr><w:r><w:t>\u{414}\u{43e}</w:t></w:r>\
             <w:r><w:t>\u{433}\u{43e}\u{432}\u{456}\u{440} &amp; Co</w:t><w:tab/><w:t>1</w:t></w:r>\
             </w:p>\
             <w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>first</w:t></w:r></w:p>\
             <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Rent</w:t></w:r></w:p></w:tc>\
             <w:tc><w:p><w:r><w:t>900</w:t></w:r></w:p><w:p><w:r><w:t>EUR</w:t></w:r></w:p></w:tc>\
             </w:tr></w:tbl>",
        );
        assert_eq!(
            read(&zip(&[("word/document.xml", &xml)])).unwrap(),
            "\u{414}\u{43e}\u{433}\u{43e}\u{432}\u{456}\u{440} & Co\t1\n- first\nRent\t900 EUR"
        );
    }

    #[test]
    fn deleted_moved_and_repeated_text_is_left_out_and_notes_are_kept() {
        let xml = body(
            "<w:p><w:r><w:t>kept</w:t></w:r><w:del><w:r><w:delText>gone</w:delText></w:r></w:del>\
             <w:moveFrom><w:r><w:t>moved</w:t></w:r></w:moveFrom>\
             <mc:AlternateContent><mc:Choice><w:r><w:t> box</w:t></w:r></mc:Choice>\
             <mc:Fallback><w:r><w:t> box</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>",
        );
        let notes = body("<w:p><w:r><w:t>a footnote</w:t></w:r></w:p>");
        let file = zip(&[("word/document.xml", &xml), ("word/footnotes.xml", &notes)]);
        assert_eq!(read(&file).unwrap(), "kept box\n\na footnote");
    }

    #[test]
    fn other_archives_and_broken_ones_are_refused() {
        assert_eq!(
            read(&zip(&[("xl/workbook.xml", "<a/>")])),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            read(&zip(&[("word/document.xml", "<a>")])),
            Err(Refusal::Damaged)
        );
        // Entities that multiply are not even read.
        let entities = "<!DOCTYPE a [<!ENTITY b \"cc\">]><a>&b;</a>";
        assert_eq!(
            read(&zip(&[("word/document.xml", entities)])),
            Err(Refusal::Damaged)
        );
    }
}
