//! The virtual file-system abstraction implemented by every protocol backend.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{Protocol, Result};

/// Kind of a directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EntryKind {
    File,
    Dir,
    Symlink,
}

/// A single file or directory as shown in a file pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Display name (last path component).
    pub name: String,
    /// Full path, in the backend's own path syntax.
    pub path: String,
    pub kind: EntryKind,
    /// Size in bytes (0 for directories).
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    /// Unix permission bits when the protocol exposes them.
    pub permissions: Option<u32>,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Dir
    }

    /// `rwxr-xr-x` style rendering of [`Entry::permissions`].
    pub fn permissions_string(&self) -> String {
        let Some(mode) = self.permissions else {
            return String::new();
        };
        let mut s = String::with_capacity(10);
        s.push(match self.kind {
            EntryKind::Dir => 'd',
            EntryKind::Symlink => 'l',
            EntryKind::File => '-',
        });
        for shift in [6, 3, 0] {
            let bits = (mode >> shift) & 0o7;
            s.push(if bits & 4 != 0 { 'r' } else { '-' });
            s.push(if bits & 2 != 0 { 'w' } else { '-' });
            s.push(if bits & 1 != 0 { 'x' } else { '-' });
        }
        s
    }
}

/// Byte sink used by [`RemoteFs::download`].
pub type Sink<'a> = &'a mut (dyn AsyncWrite + Unpin + Send);
/// Byte source used by [`RemoteFs::upload`].
pub type Source<'a> = &'a mut (dyn AsyncRead + Unpin + Send);

/// A connected remote (or local) file system.
///
/// Implementations must be cheap to share (`&self` everywhere) and serialise access
/// internally when the underlying protocol is stateful (e.g. FTP).
#[async_trait]
pub trait RemoteFs: Send + Sync {
    /// Protocol this connection speaks.
    fn protocol(&self) -> Protocol;

    /// Directory to show right after connecting.
    async fn home(&self) -> Result<String>;

    /// Lists the direct children of `path` (never includes `.`/`..`).
    async fn list(&self, path: &str) -> Result<Vec<Entry>>;

    /// Metadata for a single path.
    async fn stat(&self, path: &str) -> Result<Entry>;

    async fn mkdir(&self, path: &str) -> Result<()>;
    async fn remove_file(&self, path: &str) -> Result<()>;
    /// Removes an *empty* directory. See [`remove_recursive`] for trees.
    async fn remove_dir(&self, path: &str) -> Result<()>;
    async fn rename(&self, from: &str, to: &str) -> Result<()>;

    /// Streams the file at `path` into `sink`, returning the number of bytes written.
    async fn download(&self, path: &str, sink: Sink<'_>) -> Result<u64>;

    /// Streams `source` (of `size` bytes) into a new file at `path`, replacing it.
    async fn upload(&self, path: &str, source: Source<'_>, size: u64) -> Result<u64>;

    /// Whether [`RemoteFs::download_from`] can start at a non-zero offset.
    fn can_resume_download(&self) -> bool {
        false
    }

    /// Whether [`RemoteFs::upload_from`] can append to a partially uploaded file.
    fn can_resume_upload(&self) -> bool {
        false
    }

    /// Streams the file at `path` from byte `offset` onwards into `sink`, returning the number
    /// of bytes written (the skipped prefix is not counted).
    async fn download_from(&self, path: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        if offset == 0 {
            return self.download(path, sink).await;
        }
        Err(crate::Error::Unsupported("resuming downloads".into()))
    }

    /// Writes `source` into `path` starting at byte `offset`, keeping the first `offset` bytes
    /// already on the server. `size` is the total size of the finished file.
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
        Err(crate::Error::Unsupported("resuming uploads".into()))
    }

    /// Gracefully closes the connection. Further calls may fail.
    async fn disconnect(&self) -> Result<()> {
        Ok(())
    }

    /// Joins a child name onto a directory using this backend's path syntax.
    fn join(&self, dir: &str, name: &str) -> String {
        crate::path::join(dir, name)
    }

    /// Parent of `path` in this backend's path syntax, `None` at the root.
    fn parent(&self, path: &str) -> Option<String> {
        crate::path::parent(path)
    }
}

/// Creates `path` and all missing parents (ignores "already exists" errors).
pub async fn mkdir_all(fs: &dyn RemoteFs, path: &str) -> Result<()> {
    let mut chain = vec![path.to_owned()];
    let mut cur = path.to_owned();
    while let Some(p) = fs.parent(&cur) {
        chain.push(p.clone());
        cur = p;
    }
    for dir in chain.into_iter().rev() {
        if fs.stat(&dir).await.map(|e| e.is_dir()).unwrap_or(false) {
            continue;
        }
        match fs.mkdir(&dir).await {
            Ok(()) | Err(crate::Error::AlreadyExists(_)) => {}
            Err(e) => {
                // Some servers report "exists" with a generic error; double-check.
                if !fs.stat(&dir).await.map(|e| e.is_dir()).unwrap_or(false) {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

/// Deletes a file or a whole directory tree.
pub async fn remove_recursive(fs: &dyn RemoteFs, entry: &Entry) -> Result<()> {
    if entry.kind != EntryKind::Dir {
        return fs.remove_file(&entry.path).await;
    }
    // Iterative post-order traversal keeps the future non-recursive.
    let mut stack = vec![(entry.clone(), false)];
    while let Some((e, visited)) = stack.pop() {
        if e.kind != EntryKind::Dir {
            fs.remove_file(&e.path).await?;
        } else if visited {
            fs.remove_dir(&e.path).await?;
        } else {
            stack.push((e.clone(), true));
            for child in fs.list(&e.path).await? {
                stack.push((child, false));
            }
        }
    }
    Ok(())
}

/// Sorts entries the way file managers do: directories first, then case-insensitive by name.
pub fn sort_entries(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        b.is_dir()
            .cmp(&a.is_dir())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, kind: EntryKind) -> Entry {
        Entry {
            name: name.into(),
            path: format!("/{name}"),
            kind,
            size: 0,
            modified: None,
            permissions: Some(0o754),
        }
    }

    #[test]
    fn perms() {
        assert_eq!(e("a", EntryKind::Dir).permissions_string(), "drwxr-xr--");
        assert_eq!(e("a", EntryKind::File).permissions_string(), "-rwxr-xr--");
    }

    #[test]
    fn sorting_puts_dirs_first() {
        let mut v = vec![
            e("b.txt", EntryKind::File),
            e("Zeta", EntryKind::Dir),
            e("a.txt", EntryKind::File),
            e("alpha", EntryKind::Dir),
        ];
        sort_entries(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["alpha", "Zeta", "a.txt", "b.txt"]);
    }
}
