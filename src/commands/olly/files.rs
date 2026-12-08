//! Files attached to `cx olly ask --file`: local checks and the storage upload.

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::multipart::{Form, Part};

use super::api::{PresignedPost, UploadOptions};
use crate::error::{CxError, Result};

/// File extension to the content type Olly expects for it.
const EXTENSION_TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("pdf", "application/pdf"),
    ("json", "application/json"),
    ("csv", "text/csv"),
    ("txt", "text/plain"),
    ("md", "text/markdown"),
];

const UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// A local file that passed the checks that need no network.
#[derive(Debug)]
pub struct Attachment {
    pub path: PathBuf,
    pub file_name: String,
    pub content_type: &'static str,
    pub size: u64,
}

/// Check that every path is a readable file of a supported type.
pub fn resolve_attachments(paths: &[PathBuf]) -> Result<Vec<Attachment>> {
    paths.iter().map(|path| resolve_attachment(path)).collect()
}

fn resolve_attachment(path: &Path) -> Result<Attachment> {
    let content_type = content_type_for(path)?;
    let unreadable = |e| invalid(format!("Cannot read file {}: {e}", path.display()));
    let metadata = std::fs::metadata(path).map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(invalid(format!("{} is not a file", path.display())));
    }
    // Metadata alone does not show a file the user may not read.
    std::fs::File::open(path).map_err(unreadable)?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Attachment {
        path: path.to_path_buf(),
        file_name,
        content_type,
        size: metadata.len(),
    })
}

fn content_type_for(path: &Path) -> Result<&'static str> {
    let extension = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    EXTENSION_TYPES
        .iter()
        .find(|(ext, _)| Some(*ext) == extension.as_deref())
        .map(|(_, content_type)| *content_type)
        .ok_or_else(|| {
            let allowed: Vec<String> = EXTENSION_TYPES
                .iter()
                .map(|(ext, _)| format!(".{ext}"))
                .collect();
            invalid(format!(
                "Unsupported file type: {}. Allowed types: {}",
                path.display(),
                allowed.join(", ")
            ))
        })
}

/// Check the files against Olly's current limits. Olly and the storage
/// enforce them too; this check gives an error that names the file.
pub fn check_limits(files: &[Attachment], options: &UploadOptions) -> Result<()> {
    if files.len() > options.max_files_per_message {
        return Err(invalid(format!(
            "Too many files: {} given, Olly accepts at most {} per message",
            files.len(),
            options.max_files_per_message
        )));
    }

    let text_limit = options.max_plaintext_total_size_bytes;
    let mut text_total = 0;
    for file in files {
        if !options
            .allowed_content_types
            .iter()
            .any(|allowed| allowed == file.content_type)
        {
            return Err(invalid(format!(
                "Olly does not accept {} files ({}). Allowed types: {}",
                file.content_type,
                file.file_name,
                options.allowed_content_types.join(", ")
            )));
        }
        let is_text = options
            .plaintext_content_types
            .iter()
            .any(|text| text == file.content_type);
        let (kind, limit) = if is_text {
            text_total += file.size;
            ("text files", text_limit)
        } else {
            ("images and PDFs", options.max_file_size_bytes)
        };
        if file.size > limit {
            return Err(invalid(format!(
                "{} is too large: {}, and the limit for {kind} is {}",
                file.file_name,
                human_size(file.size),
                human_size(limit)
            )));
        }
    }

    if text_total > text_limit {
        return Err(invalid(format!(
            "The text files are too large together: {}, and the limit per message is {}",
            human_size(text_total),
            human_size(text_limit)
        )));
    }
    Ok(())
}

/// Upload one file to the storage URL Olly returned for it.
///
/// Uses its own client: the storage rejects a request that carries the
/// Coralogix `Authorization` header.
pub async fn upload_to_storage(
    target: &PresignedPost,
    file: &Attachment,
    bytes: Vec<u8>,
) -> Result<()> {
    // The storage reads the form in order and ignores what follows the file.
    let mut form = Form::new();
    for (name, value) in &target.fields {
        form = form.text(name.clone(), value.clone());
    }
    let part = Part::bytes(bytes)
        .file_name(file.file_name.clone())
        .mime_str(file.content_type)?;
    form = form.part("file", part);

    let response = reqwest::Client::new()
        .post(&target.url)
        .multipart(form)
        .timeout(UPLOAD_TIMEOUT)
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        // The body says why: the file grew past the limit, the URL expired.
        let reason: String = response
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect();
        return Err(CxError::Api {
            status: status.as_u16(),
            message: format!("The storage refused {}: {reason}", file.file_name),
        });
    }
    Ok(())
}

fn invalid(message: String) -> CxError {
    CxError::InvalidArgument(message)
}

/// The exact byte count is included because two sizes one byte apart round
/// to the same number.
fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let size = bytes as f64;
    if size >= KB * KB {
        format!("{:.1} MB ({bytes} bytes)", size / (KB * KB))
    } else {
        format!("{:.1} KB ({bytes} bytes)", size / KB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> UploadOptions {
        UploadOptions {
            allowed_content_types: EXTENSION_TYPES
                .iter()
                .map(|(_, content_type)| content_type.to_string())
                .collect(),
            max_file_size_bytes: 2000,
            max_plaintext_total_size_bytes: 200,
            max_files_per_message: 3,
            plaintext_content_types: vec!["text/csv".into(), "text/plain".into()],
        }
    }

    fn attachment(file_name: &str, size: u64) -> Attachment {
        Attachment {
            path: PathBuf::from(file_name),
            file_name: file_name.to_string(),
            content_type: content_type_for(Path::new(file_name)).unwrap(),
            size,
        }
    }

    fn limit_error(files: &[Attachment]) -> String {
        check_limits(files, &options()).unwrap_err().to_string()
    }

    #[test]
    fn content_type_comes_from_the_extension() {
        for (extension, expected) in EXTENSION_TYPES {
            let path = PathBuf::from(format!("dir/report.{extension}"));
            assert_eq!(content_type_for(&path).unwrap(), *expected);
        }
        assert_eq!(
            content_type_for(Path::new("SHOT.PNG")).unwrap(),
            "image/png"
        );
    }

    #[test]
    fn unsupported_extension_lists_the_allowed_types() {
        for name in ["archive.zip", "no_extension"] {
            let error = content_type_for(Path::new(name)).unwrap_err().to_string();
            assert!(error.contains(name), "{error}");
            assert!(error.contains(".png") && error.contains(".md"), "{error}");
        }
    }

    #[test]
    fn missing_file_is_named() {
        let error = resolve_attachments(&[PathBuf::from("/no/such/file.png")])
            .unwrap_err()
            .to_string();
        assert!(error.contains("/no/such/file.png"), "{error}");
    }

    #[test]
    fn directory_is_not_a_file() {
        let dir = std::env::temp_dir().join(format!("cx_olly_files_{}.png", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let error = resolve_attachments(std::slice::from_ref(&dir)).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(error.to_string().contains("is not a file"), "{error}");
    }

    #[test]
    fn files_at_the_limits_pass() {
        let files = [
            attachment("a.png", 2000),
            attachment("b.csv", 150),
            attachment("c.txt", 50),
        ];
        check_limits(&files, &options()).unwrap();
    }

    #[test]
    fn too_many_files() {
        let files: Vec<_> = (0..4).map(|_| attachment("a.png", 1)).collect();
        assert!(limit_error(&files).contains("at most 3"));
    }

    #[test]
    fn image_over_the_limit_is_named() {
        let error = limit_error(&[attachment("big.png", 2001)]);
        assert!(
            error.contains("big.png") && error.contains("images and PDFs"),
            "{error}"
        );
    }

    #[test]
    fn text_file_over_the_limit_is_named() {
        let error = limit_error(&[attachment("big.csv", 201)]);
        assert!(
            error.contains("(201 bytes)") && error.contains("(200 bytes)"),
            "{error}"
        );
        assert!(
            error.contains("big.csv") && error.contains("text files"),
            "{error}"
        );
    }

    #[test]
    fn text_total_over_the_limit() {
        let error = limit_error(&[attachment("a.csv", 150), attachment("b.txt", 51)]);
        assert!(error.contains("together"), "{error}");
    }

    #[test]
    fn type_that_olly_no_longer_accepts() {
        let mut options = options();
        options
            .allowed_content_types
            .retain(|t| t != "application/pdf");
        let error = check_limits(&[attachment("doc.pdf", 1)], &options)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("application/pdf") && error.contains("doc.pdf"),
            "{error}"
        );
    }
}
