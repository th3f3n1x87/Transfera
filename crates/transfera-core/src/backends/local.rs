//! Local file-system backend (left pane, tests, local-to-local copies).

use std::io::SeekFrom;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result};

/// Native file system access. Paths are OS-native strings.
#[derive(Debug, Default, Clone)]
pub struct LocalFs {
    home: Option<PathBuf>,
}

impl LocalFs {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self { home }
    }

    /// Lists the drive roots on Windows (`C:\`, `D:\`…), or `/` elsewhere.
    pub fn roots() -> Vec<String> {
        #[cfg(windows)]
        {
            (b'A'..=b'Z')
                .map(|c| format!("{}:\\", c as char))
                .filter(|d| Path::new(d).exists())
                .collect()
        }
        #[cfg(not(windows))]
        {
            vec!["/".to_owned()]
        }
    }
}

fn entry_from_meta(path: &Path, meta: &std::fs::Metadata) -> Entry {
    let kind = if meta.is_dir() {
        EntryKind::Dir
    } else if meta.file_type().is_symlink() {
        EntryKind::Symlink
    } else {
        EntryKind::File
    };
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode() & 0o777)
    };
    #[cfg(not(unix))]
    let permissions = None;
    Entry {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        path: path.to_string_lossy().into_owned(),
        kind,
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: meta.modified().ok().map(DateTime::<Utc>::from),
        permissions,
    }
}

#[async_trait]
impl RemoteFs for LocalFs {
    fn protocol(&self) -> Protocol {
        Protocol::Local
    }

    async fn home(&self) -> Result<String> {
        let home = self
            .home
            .clone()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        Ok(home.to_string_lossy().into_owned())
    }

    async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let mut rd = tokio::fs::read_dir(path).await?;
        let mut out = Vec::new();
        while let Some(de) = rd.next_entry().await? {
            let p = de.path();
            // Follow symlinks for metadata but fall back to the link itself if broken.
            let meta = match tokio::fs::metadata(&p).await {
                Ok(m) => m,
                Err(_) => match tokio::fs::symlink_metadata(&p).await {
                    Ok(m) => m,
                    Err(_) => continue,
                },
            };
            out.push(entry_from_meta(&p, &meta));
        }
        Ok(out)
    }

    async fn stat(&self, path: &str) -> Result<Entry> {
        let meta = tokio::fs::metadata(path).await?;
        Ok(entry_from_meta(Path::new(path), &meta))
    }

    async fn mkdir(&self, path: &str) -> Result<()> {
        Ok(tokio::fs::create_dir(path).await?)
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        Ok(tokio::fs::remove_file(path).await?)
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        Ok(tokio::fs::remove_dir(path).await?)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        if tokio::fs::try_exists(to).await.unwrap_or(false) {
            return Err(Error::AlreadyExists(to.to_owned()));
        }
        Ok(tokio::fs::rename(from, to).await?)
    }

    async fn download(&self, path: &str, sink: Sink<'_>) -> Result<u64> {
        let mut file = tokio::fs::File::open(path).await?;
        let n = tokio::io::copy(&mut file, sink).await?;
        sink.flush().await?;
        Ok(n)
    }

    async fn upload(&self, path: &str, source: Source<'_>, _size: u64) -> Result<u64> {
        let mut file = tokio::fs::File::create(path).await?;
        let n = tokio::io::copy(source, &mut file).await?;
        file.flush().await?;
        file.sync_all().await.ok();
        Ok(n)
    }

    fn can_resume_download(&self) -> bool {
        true
    }

    fn can_resume_upload(&self) -> bool {
        true
    }

    async fn download_from(&self, path: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        let mut file = tokio::fs::File::open(path).await?;
        file.seek(SeekFrom::Start(offset)).await?;
        let n = tokio::io::copy(&mut file, sink).await?;
        sink.flush().await?;
        Ok(n)
    }

    async fn upload_from(
        &self,
        path: &str,
        offset: u64,
        source: Source<'_>,
        size: u64,
    ) -> Result<u64> {
        if offset == 0 {
            return self.upload(path, source, size).await;
        }
        let mut file = tokio::fs::OpenOptions::new().write(true).open(path).await?;
        file.set_len(offset).await?;
        file.seek(SeekFrom::Start(offset)).await?;
        let n = tokio::io::copy(source, &mut file).await?;
        file.flush().await?;
        file.sync_all().await.ok();
        Ok(n)
    }

    fn join(&self, dir: &str, name: &str) -> String {
        Path::new(dir).join(name).to_string_lossy().into_owned()
    }

    fn parent(&self, path: &str) -> Option<String> {
        Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|p| !p.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn basic_operations() {
        let dir = tempfile::tempdir().unwrap();
        let fs = LocalFs::new(Some(dir.path().to_owned()));
        let root = fs.home().await.unwrap();
        let sub = fs.join(&root, "sub");
        fs.mkdir(&sub).await.unwrap();

        let file = fs.join(&sub, "hello.txt");
        let data = b"hello transfera".to_vec();
        let mut src: &[u8] = &data;
        fs.upload(&file, &mut src, data.len() as u64).await.unwrap();

        let listing = fs.list(&sub).await.unwrap();
        assert_eq!(listing.len(), 1);
        assert_eq!(listing[0].name, "hello.txt");
        assert_eq!(listing[0].size, data.len() as u64);

        let mut out = Vec::new();
        fs.download(&file, &mut out).await.unwrap();
        assert_eq!(out, data);

        let renamed = fs.join(&sub, "renamed.txt");
        fs.rename(&file, &renamed).await.unwrap();
        assert!(fs.stat(&file).await.is_err());
        assert_eq!(fs.parent(&renamed).unwrap(), sub);

        let sub_entry = fs.stat(&sub).await.unwrap();
        crate::vfs::remove_recursive(&fs, &sub_entry).await.unwrap();
        assert!(fs.list(&root).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn missing_path_maps_to_not_found() {
        let fs = LocalFs::default();
        let err = fs.stat("/definitely/not/here/xyz").await.unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    }
}
