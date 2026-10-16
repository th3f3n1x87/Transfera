//! Helpers for POSIX-style remote paths (`/a/b/c`).
//!
//! Every remote backend speaks POSIX paths; only the local backend uses native OS paths.

/// Normalises a remote path: forward slashes, a single leading `/`, no trailing `/`,
/// `.` segments removed and `..` resolved.
pub fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    format!("/{}", parts.join("/"))
}

/// Joins `name` onto directory `dir`.
pub fn join(dir: &str, name: &str) -> String {
    if name.starts_with('/') {
        return normalize(name);
    }
    normalize(&format!("{}/{}", dir.trim_end_matches('/'), name))
}

/// Parent directory, or `None` for the root.
pub fn parent(path: &str) -> Option<String> {
    let norm = normalize(path);
    if norm == "/" {
        return None;
    }
    let idx = norm.rfind('/').unwrap_or(0);
    Some(if idx == 0 {
        "/".to_owned()
    } else {
        norm[..idx].to_owned()
    })
}

/// Last path component (empty for the root).
pub fn file_name(path: &str) -> String {
    normalize(path)
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Splits a path into breadcrumb segments: `/a/b` → `[("/", "/"), ("a", "/a"), ("b", "/a/b")]`.
pub fn breadcrumbs(path: &str) -> Vec<(String, String)> {
    let norm = normalize(path);
    let mut out = vec![("/".to_owned(), "/".to_owned())];
    let mut acc = String::new();
    for seg in norm.split('/').filter(|s| !s.is_empty()) {
        acc.push('/');
        acc.push_str(seg);
        out.push((seg.to_owned(), acc.clone()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(normalize(""), "/");
        assert_eq!(normalize("a/b/"), "/a/b");
        assert_eq!(normalize("/a/./b/../c"), "/a/c");
        assert_eq!(normalize("/../.."), "/");
        assert_eq!(normalize("\\win\\style"), "/win/style");
    }

    #[test]
    fn joins_and_parents() {
        assert_eq!(join("/", "x"), "/x");
        assert_eq!(join("/a/", "b"), "/a/b");
        assert_eq!(join("/a", "/abs"), "/abs");
        assert_eq!(parent("/a/b").as_deref(), Some("/a"));
        assert_eq!(parent("/a").as_deref(), Some("/"));
        assert_eq!(parent("/"), None);
        assert_eq!(file_name("/a/b.txt"), "b.txt");
    }

    #[test]
    fn crumbs() {
        let c = breadcrumbs("/a/b");
        assert_eq!(c.len(), 3);
        assert_eq!(c[2], ("b".into(), "/a/b".into()));
    }
}
