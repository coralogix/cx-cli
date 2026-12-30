use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use serde_json::Value;

use crate::error::{CxError, Result};

/// Download the bytes behind a presigned URL.
pub async fn download_content(url: &str) -> Result<Vec<u8>> {
    let response = reqwest::get(url).await?;

    if !response.status().is_success() {
        return Err(CxError::Api {
            status: response.status().as_u16(),
            message: "Failed to download artifact content".to_string(),
        });
    }

    Ok(response.bytes().await?.to_vec())
}

/// Decompress gzip data. Anything else is returned as it is.
pub fn decompress_gzip(data: Vec<u8>) -> Vec<u8> {
    let mut decompressed = Vec::new();
    match GzDecoder::new(data.as_slice()).read_to_end(&mut decompressed) {
        Ok(_) => decompressed,
        Err(_) => data,
    }
}

/// The extension to save an artifact's `data` with. `params.file_name` comes
/// from the server and ends up in a path, so only a short extension of ASCII
/// letters and digits is taken from it.
pub fn file_extension<'a>(params: Option<&'a Value>, data: &[u8]) -> &'a str {
    params
        .and_then(|params| params["file_name"].as_str())
        .and_then(|name| Path::new(name).extension()?.to_str())
        .filter(|ext| (1..=10).contains(&ext.len()))
        .filter(|ext| ext.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or(if std::str::from_utf8(data).is_ok() {
            "txt"
        } else {
            "bin"
        })
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gzip(data: &[u8]) -> Vec<u8> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;

        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn decompress_gzip_unpacks_only_gzip() {
        for data in [b"Hello, world!".as_slice(), &[0xff, 0xfe, 0x00, 0x01]] {
            assert_eq!(decompress_gzip(gzip(data)), data);
            assert_eq!(decompress_gzip(data.to_vec()), data);
        }
    }

    #[test]
    fn file_extension_is_only_letters_and_digits() {
        let ext = |name: &str| {
            let params = json!({ "file_name": name });
            file_extension(Some(&params), b"text").to_string()
        };
        assert_eq!(ext("report.html"), "html");
        assert_eq!(ext("Report.PDF"), "PDF");
        assert_eq!(ext("logs.tar.gz"), "gz");
        assert_eq!(ext("a.abcdefghij"), "abcdefghij");
        for name in [
            "a.abcdefghijk",
            "noext",
            ".html",
            "a.",
            "a.h tml",
            "a.html;x",
            "a.x/../../evil",
            "a.é",
            "",
        ] {
            assert_eq!(ext(name), "txt", "{name}");
        }
    }

    #[test]
    fn file_extension_without_a_name_depends_on_the_data() {
        assert_eq!(file_extension(None, b"text"), "txt");
        assert_eq!(file_extension(None, &[0xff, 0xfe]), "bin");
        assert_eq!(
            file_extension(Some(&json!({"query": "up"})), b"text"),
            "txt"
        );
    }
}
