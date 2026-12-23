#[cfg(feature = "local")]
use calamine::{open_workbook_auto, Reader};
use mxr_core::types::AttachmentMeta;
use mxr_reader::{clean, ReaderConfig};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const MAX_EXTRACTED_ATTACHMENT_BYTES: usize = 64 * 1024;
const MAX_TEXT_FILE_BYTES: u64 = 16 * 1024 * 1024;
#[cfg(feature = "local")]
const MIN_PDF_TEXT_NON_WHITESPACE: usize = 24;
const OCR_MAX_PAGES: &str = "4";
const OCR_COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const OCR_POLL_INTERVAL: Duration = Duration::from_millis(25);
static OCR_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AttachmentKind {
    Text,
    Html,
    Pdf,
    OfficeDocument,
    Spreadsheet,
    Image,
    Unknown,
}

pub fn is_extractable_attachment(filename: &str, mime_type: &str) -> bool {
    matches!(
        classify(mime_type, extension_from_name(filename).as_deref()),
        AttachmentKind::Text
            | AttachmentKind::Html
            | AttachmentKind::Pdf
            | AttachmentKind::OfficeDocument
            | AttachmentKind::Spreadsheet
    )
}

pub fn extract_attachment_text(attachment: &AttachmentMeta) -> Option<String> {
    let path = attachment.local_path.as_ref()?;
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .or_else(|| extension_from_name(&attachment.filename));
    let raw = match classify(&attachment.mime_type, ext.as_deref()) {
        AttachmentKind::Text => read_text_file(path, false),
        AttachmentKind::Html => read_text_file(path, true),
        AttachmentKind::Pdf => read_pdf_file(path),
        AttachmentKind::OfficeDocument => read_office_file(path),
        AttachmentKind::Spreadsheet => {
            read_spreadsheet_file(&attachment.mime_type, ext.as_deref(), path)
        }
        AttachmentKind::Image | AttachmentKind::Unknown => None,
    }?;
    sanitize_layout(&raw)
}

fn extension_from_name(filename: &str) -> Option<String> {
    let (_, ext) = filename.rsplit_once('.')?;
    let trimmed = ext.trim().to_ascii_lowercase();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn classify(mime_type: &str, extension: Option<&str>) -> AttachmentKind {
    let mime = mime_type.trim().to_ascii_lowercase();

    if mime == "text/html" || matches!(extension, Some("html" | "htm")) {
        return AttachmentKind::Html;
    }

    if mime.starts_with("text/")
        || matches!(
            mime.as_str(),
            "application/json"
                | "application/xml"
                | "application/x-yaml"
                | "application/yaml"
                | "application/markdown"
        )
        || matches!(
            extension,
            Some("txt" | "md" | "markdown" | "json" | "xml" | "yaml" | "yml" | "csv" | "tsv")
        )
    {
        return AttachmentKind::Text;
    }

    if mime == "application/pdf" || matches!(extension, Some("pdf")) {
        return AttachmentKind::Pdf;
    }

    if matches!(
        mime.as_str(),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
    ) || matches!(extension, Some("docx" | "pptx"))
    {
        return AttachmentKind::OfficeDocument;
    }

    if matches!(
        mime.as_str(),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            | "application/vnd.ms-excel"
            | "application/vnd.ms-excel.sheet.binary.macroenabled.12"
            | "application/vnd.ms-excel.sheet.macroenabled.12"
            | "application/vnd.oasis.opendocument.spreadsheet"
    ) || matches!(extension, Some("xlsx" | "xlsm" | "xlsb" | "xls" | "ods"))
    {
        return AttachmentKind::Spreadsheet;
    }

    if mime.starts_with("image/")
        || matches!(
            extension,
            Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff")
        )
    {
        return AttachmentKind::Image;
    }

    AttachmentKind::Unknown
}

fn read_text_file(path: &Path, is_html: bool) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_TEXT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_TEXT_FILE_BYTES {
        return None;
    }
    let content = String::from_utf8_lossy(&bytes);
    if is_html {
        return Some(clean(None, Some(&content), &ReaderConfig::default()).content);
    }
    Some(content.into_owned())
}

#[cfg(feature = "local")]
fn read_pdf_file(path: &Path) -> Option<String> {
    if let Ok(markdown) = unpdf::to_markdown(path) {
        if has_enough_pdf_text(&markdown) {
            return Some(markdown);
        }
    }
    ocr_pdf_file(path)
}

#[cfg(not(feature = "local"))]
fn read_pdf_file(path: &Path) -> Option<String> {
    ocr_pdf_file(path)
}

#[cfg(feature = "local")]
fn has_enough_pdf_text(text: &str) -> bool {
    text.chars().filter(|ch| !ch.is_whitespace()).count() >= MIN_PDF_TEXT_NON_WHITESPACE
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_command_with_timeout(
    command: &mut Command,
    capture_stdout: bool,
    timeout: Duration,
) -> Option<Vec<u8>> {
    command.stdin(Stdio::null()).stderr(Stdio::null());
    if capture_stdout {
        command.stdout(Stdio::piped());
    } else {
        command.stdout(Stdio::null());
    }
    let mut child = command.spawn().ok()?;
    let reader = if capture_stdout {
        child.stdout.take().map(|pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut limited = pipe.take((MAX_EXTRACTED_ATTACHMENT_BYTES * 2) as u64);
                let _ = limited.read_to_end(&mut buf);
                buf
            })
        })
    } else {
        None
    };
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(OCR_POLL_INTERVAL);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    match reader {
        Some(handle) => handle.join().ok(),
        None => Some(Vec::new()),
    }
}

fn ocr_pdf_file(path: &Path) -> Option<String> {
    let seq = OCR_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let temp_dir =
        std::env::temp_dir().join(format!("mxr-pdf-ocr-{}-{seq}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&temp_dir).ok()?;
    let _guard = TempDirGuard(temp_dir.clone());
    let prefix = temp_dir.join("page");
    let mut pdftoppm = Command::new("pdftoppm");
    pdftoppm
        .args(["-png", "-r", "150", "-f", "1", "-l", OCR_MAX_PAGES])
        .arg(path)
        .arg(&prefix);
    run_command_with_timeout(&mut pdftoppm, false, OCR_COMMAND_TIMEOUT)?;
    let mut pages: Vec<PathBuf> = std::fs::read_dir(&temp_dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|entry| {
            entry
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();
    pages.sort();
    let mut sections = Vec::new();
    for page in pages.into_iter().take(4) {
        let mut tesseract = Command::new("tesseract");
        tesseract.arg(&page).arg("stdout").args(["--psm", "6"]);
        let Some(stdout) = run_command_with_timeout(&mut tesseract, true, OCR_COMMAND_TIMEOUT)
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&stdout).trim().to_string();
        if !text.is_empty() {
            sections.push(text);
        }
    }
    (!sections.is_empty()).then(|| sections.join("\n\n"))
}

#[cfg(feature = "local")]
fn read_office_file(path: &Path) -> Option<String> {
    undoc::to_markdown(path).ok()
}

#[cfg(not(feature = "local"))]
fn read_office_file(_path: &Path) -> Option<String> {
    None
}

#[cfg(feature = "local")]
fn read_spreadsheet_file(mime_type: &str, extension: Option<&str>, path: &Path) -> Option<String> {
    let mime = mime_type.trim().to_ascii_lowercase();
    let undoc_text = (mime == "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        || matches!(extension, Some("xlsx")))
    .then(|| read_office_file(path))
    .flatten();
    let table_text = read_spreadsheet_tables(path);
    combine_extracted_texts([undoc_text, table_text])
}

#[cfg(not(feature = "local"))]
fn read_spreadsheet_file(
    _mime_type: &str,
    _extension: Option<&str>,
    _path: &Path,
) -> Option<String> {
    None
}

#[cfg(feature = "local")]
fn read_spreadsheet_tables(path: &Path) -> Option<String> {
    let mut workbook = open_workbook_auto(path).ok()?;
    let mut sections = Vec::new();
    for sheet_name in workbook.sheet_names().clone() {
        let Ok(range) = workbook.worksheet_range(&sheet_name) else {
            continue;
        };
        let mut rows = Vec::new();
        for row in range.rows() {
            let cells = row
                .iter()
                .map(ToString::to_string)
                .map(|cell| cell.trim().to_string())
                .filter(|cell| !cell.is_empty())
                .collect::<Vec<_>>();
            if !cells.is_empty() {
                rows.push(cells.join(" | "));
            }
        }
        if !rows.is_empty() {
            sections.push(format!("sheet {sheet_name}\n{}", rows.join("\n")));
        }
    }
    (!sections.is_empty()).then(|| sections.join("\n\n"))
}

#[cfg(feature = "local")]
fn combine_extracted_texts<I>(parts: I) -> Option<String>
where
    I: IntoIterator<Item = Option<String>>,
{
    let mut combined = Vec::new();
    for part in parts.into_iter().flatten() {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if combined.iter().any(|existing: &String| {
            let existing_lower = existing.to_ascii_lowercase();
            existing_lower == lower
                || existing_lower.contains(&lower)
                || lower.contains(&existing_lower)
        }) {
            continue;
        }
        combined.push(trimmed.to_string());
    }
    (!combined.is_empty()).then(|| combined.join("\n\n"))
}

fn sanitize_layout(raw: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len().min(MAX_EXTRACTED_ATTACHMENT_BYTES));
    let mut blank_run = 0usize;
    for raw_line in normalized.split('\n') {
        let mut line = String::with_capacity(raw_line.len());
        for ch in raw_line.chars() {
            if ch == '\t' {
                line.push(' ');
            } else if !ch.is_control() {
                line.push(ch);
            }
        }
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            if !out.is_empty() && blank_run == 0 {
                out.push('\n');
                blank_run = 1;
            }
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        blank_run = 0;
        out.push_str(trimmed);
        if out.len() >= MAX_EXTRACTED_ATTACHMENT_BYTES {
            mxr_core::text::truncate_to_char_boundary(&mut out, MAX_EXTRACTED_ATTACHMENT_BYTES);
            break;
        }
    }
    let trimmed = out.trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::id::{AttachmentId, MessageId};
    use mxr_core::types::AttachmentDisposition;
    use tempfile::tempdir;

    fn meta(path: &Path, filename: &str, mime_type: &str) -> AttachmentMeta {
        AttachmentMeta {
            id: AttachmentId::new(),
            message_id: MessageId::new(),
            filename: filename.to_string(),
            mime_type: mime_type.to_string(),
            disposition: AttachmentDisposition::Attachment,
            content_id: None,
            content_location: None,
            size_bytes: 0,
            local_path: Some(path.to_path_buf()),
            provider_id: "att-1".to_string(),
        }
    }

    #[test]
    fn preserves_line_breaks_and_casing_for_invoice_text() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("invoice.txt");
        std::fs::write(
            &path,
            "Invoice INV-4402\r\nAmount due: R 2,372.15\r\nDue date: 25 December 2026\r\n\r\nBanking details\r\nBank: FNB\r\nAccount number: 6200123456\r\n",
        )
        .expect("write invoice text");
        let extracted =
            extract_attachment_text(&meta(&path, "invoice.txt", "text/plain")).expect("extracted");
        assert!(extracted.contains("Amount due: R 2,372.15"));
        assert!(extracted.contains("\nBanking details\nBank: FNB\nAccount number: 6200123456"));
    }

    #[test]
    fn extracts_html_and_ignores_images() {
        let dir = tempdir().expect("tempdir");
        let html = dir.path().join("statement.html");
        std::fs::write(&html, "<p>Amount due: £120.00</p><p>Due by 10 Nov 2026</p>")
            .expect("write html");
        let extracted =
            extract_attachment_text(&meta(&html, "statement.html", "text/html")).expect("html");
        assert!(extracted.contains("£120.00"));

        let png = dir.path().join("logo.png");
        std::fs::write(&png, b"\x89PNG").expect("write png");
        assert!(extract_attachment_text(&meta(&png, "logo.png", "image/png")).is_none());
    }

    #[cfg(feature = "local")]
    #[test]
    fn extracts_text_from_real_pdf_invoice_under_local_feature() {
        let dir = tempdir().expect("tempdir");
        let pdf_path = dir.path().join("invoice-7701.pdf");
        write_minimal_text_pdf(
            &pdf_path,
            &[
                "Invoice INV-7701",
                "Total due: GBP 145.00",
                "Due date: 20 December 2026",
                "Sort code: 20-30-40 Account number: 12345678",
            ],
        );
        let extracted =
            extract_attachment_text(&meta(&pdf_path, "invoice-7701.pdf", "application/pdf"))
                .expect("extracted pdf");
        assert!(extracted.contains("INV-7701"), "{extracted}");
        assert!(extracted.contains("145.00"), "{extracted}");
        assert!(extracted.contains("20-30-40"), "{extracted}");
    }

    #[cfg(feature = "local")]
    fn write_minimal_text_pdf(path: &Path, lines: &[&str]) {
        let mut stream = String::from("BT\n/F1 12 Tf\n72 720 Td\n16 TL\n");
        for (idx, line) in lines.iter().enumerate() {
            let escaped = line
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            if idx == 0 {
                stream.push_str(&format!("({escaped}) Tj\n"));
            } else {
                stream.push_str(&format!("T* ({escaped}) Tj\n"));
            }
        }
        stream.push_str("ET\n");
        let objects = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n".to_string(),
            format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
                stream.len(),
                stream
            ),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::with_capacity(objects.len());
        for obj in &objects {
            offsets.push(pdf.len());
            pdf.push_str(obj);
        }
        let xref_offset = pdf.len();
        pdf.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for offset in offsets {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        ));
        std::fs::write(path, pdf.as_bytes()).expect("write pdf");
    }
}
