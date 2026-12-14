//! Read local documents without changing the path used for navigation or watching.
use flate2::read::MultiGzDecoder;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub fn is_gzip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gz"))
}

pub fn extension(path: &Path) -> Option<&str> {
    let inner = if is_gzip(path) {
        Path::new(path.file_stem()?)
    } else {
        path
    };
    inner.extension()?.to_str()
}

// The viewer keeps decoded documents in memory. Fail explicitly at the limit
// rather than letting a truncated stream look like a valid table or document.
struct Limited<R>(io::Take<R>);

impl<R: Read> Read for Limited<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !buf.is_empty() && self.0.limit() == 0 {
            if self.0.get_mut().read(&mut [0])? != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Decompressed document exceeds 512 MiB",
                ));
            }
            return Ok(0);
        }
        self.0.read(buf)
    }
}

pub fn open(path: &Path) -> io::Result<Box<dyn Read>> {
    let file = File::open(path)?;
    if is_gzip(path) {
        Ok(Box::new(Limited(
            MultiGzDecoder::new(file).take(512 * 1024 * 1024),
        )))
    } else {
        Ok(Box::new(file))
    }
}

pub fn text(path: &Path) -> io::Result<String> {
    if !is_gzip(path) {
        return std::fs::read_to_string(path);
    }
    let mut text = String::new();
    open(path)?.read_to_string(&mut text)?;
    Ok(text)
}

// GPUI and AVFoundation need a seekable file with the original media extension.
// The temporary path is removed when its document leaves the viewer.
pub struct MediaPath {
    pub original: PathBuf,
    decoded: Option<tempfile::TempPath>,
}

impl MediaPath {
    pub fn open(path: &Path) -> io::Result<Self> {
        let decoded = if is_gzip(path) {
            let suffix = format!(".{}", extension(path).unwrap_or_default());
            let mut output = tempfile::Builder::new().suffix(&suffix).tempfile()?;
            io::copy(&mut open(path)?, &mut output)?;
            Some(output.into_temp_path())
        } else {
            None
        };
        Ok(Self {
            original: path.to_path_buf(),
            decoded,
        })
    }

    pub fn path(&self) -> &Path {
        self.decoded.as_deref().unwrap_or(&self.original)
    }
}

#[cfg(test)]
pub fn gzip_fixture(suffix: &str, members: &[&[u8]]) -> tempfile::NamedTempFile {
    use std::io::Write;
    let mut file = tempfile::Builder::new().suffix(suffix).tempfile().unwrap();
    for data in members {
        let mut encoder = flate2::write::GzEncoder::new(&mut file, flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap();
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_tree::{FileKind, classify_path};

    #[test]
    fn text_members_and_inner_extensions() {
        let file = gzip_fixture(".md.GZ", &[b"# Heading\n", "Café".as_bytes()]);
        assert_eq!(classify_path(file.path()), FileKind::Markdown);
        assert_eq!(text(file.path()).unwrap(), "# Heading\nCafé");
        assert_eq!(extension(Path::new("app.rs.gz")), Some("rs"));
        assert_eq!(extension(Path::new("app.rs")), Some("rs"));
        assert_eq!(extension(Path::new("log.gz")), None);
        assert_eq!(classify_path(Path::new("drawing.svg.gz")), FileKind::Svg);
    }

    #[test]
    fn corrupted_and_truncated_streams_fail() {
        let file = gzip_fixture(".txt.gz", &[b"hello"]);
        let mut bytes = std::fs::read(file.path()).unwrap();
        let crc_offset = bytes.len() - 8;
        bytes[crc_offset] ^= 1;
        std::fs::write(file.path(), &bytes).unwrap();
        assert!(text(file.path()).is_err());
        std::fs::write(file.path(), &bytes[..crc_offset]).unwrap();
        assert!(text(file.path()).is_err());
    }

    #[test]
    fn limit_rejects_overflow_without_truncating() {
        let mut output = Vec::new();
        assert!(
            Limited(b"abc".as_slice().take(3))
                .read_to_end(&mut output)
                .is_ok()
        );
        assert_eq!(output, b"abc");
        assert!(
            Limited(b"abcd".as_slice().take(3))
                .read_to_end(&mut output)
                .is_err()
        );
    }

    #[test]
    fn media_temp_file_is_removed_on_drop() {
        let file = gzip_fixture(".png.gz", &[b"\x89PNG"]);
        let media = MediaPath::open(file.path()).unwrap();
        let decoded = media.path().to_path_buf();
        assert_eq!(extension(&decoded), Some("png"));
        assert_eq!(std::fs::read(&decoded).unwrap(), b"\x89PNG");
        drop(media);
        assert!(!decoded.exists());
        assert!(file.path().exists());
    }
}
