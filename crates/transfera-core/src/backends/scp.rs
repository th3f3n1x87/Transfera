//! SCP backend: file transfers speak the classic `scp -t` / `scp -f` protocol over an SSH exec
//! channel, while browsing and file management run POSIX shell commands (`ls`, `mkdir`, `mv`…).
//!
//! Resumed transfers fall back to `tail -c +N` (download) and `cat >>` (upload) because the SCP
//! protocol itself has no notion of offsets.

use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use bytes::{Buf, Bytes};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc};
use russh::client::Handle;
use russh::{ChannelMsg, ChannelReadHalf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::ssh::{self, ClientHandler};
use crate::known_hosts::KnownHosts;
use crate::path;
use crate::vfs::{Entry, EntryKind, RemoteFs, Sink, Source};
use crate::{Error, Protocol, Result, Site};

/// Live SCP session (one SSH connection, one exec channel per operation).
pub struct ScpFs {
    session: Handle<ClientHandler>,
    /// `ls --time-style` is a GNU extension; cleared after the first failure (BSD, BusyBox).
    gnu_ls: AtomicBool,
}

fn conn_err(e: russh::Error) -> Error {
    Error::Connection(e.to_string())
}

/// Quotes `s` for a POSIX shell.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Output of a finished remote command.
struct Output {
    status: Option<u32>,
    stdout: Vec<u8>,
    stderr: String,
}

/// Turns a failed command's stderr into the closest error kind.
fn command_error(what: &str, stderr: &str) -> Error {
    let msg = format!("{what}: {}", stderr.trim());
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("no such file") || lower.contains("not found") {
        Error::NotFound(msg)
    } else if lower.contains("permission denied") || lower.contains("operation not permitted") {
        Error::PermissionDenied(msg)
    } else if lower.contains("file exists") {
        Error::AlreadyExists(msg)
    } else {
        Error::Protocol(msg)
    }
}

/// Buffered reader over the incoming messages of an exec channel.
struct ChannelReader {
    rx: ChannelReadHalf,
    buf: Bytes,
    stderr: Vec<u8>,
    status: Option<u32>,
    eof: bool,
}

impl ChannelReader {
    fn new(rx: ChannelReadHalf) -> Self {
        Self {
            rx,
            buf: Bytes::new(),
            stderr: Vec::new(),
            status: None,
            eof: false,
        }
    }

    /// Fills `buf` with the next stdout chunk. Returns `false` at end of stream.
    async fn fill(&mut self) -> bool {
        while self.buf.is_empty() && !self.eof {
            match self.rx.wait().await {
                Some(ChannelMsg::Data { data }) => self.buf = data,
                Some(ChannelMsg::ExtendedData { data, .. }) => self.stderr.extend_from_slice(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => self.status = Some(exit_status),
                Some(ChannelMsg::Eof | ChannelMsg::Close) | None => self.eof = true,
                Some(_) => {}
            }
        }
        !self.buf.is_empty()
    }

    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }

    async fn byte(&mut self) -> Result<u8> {
        if !self.fill().await {
            return Err(Error::Connection(format!(
                "connection closed unexpectedly {}",
                self.stderr().trim()
            )));
        }
        Ok(self.buf.get_u8())
    }

    async fn line(&mut self) -> Result<String> {
        let mut out = Vec::new();
        loop {
            match self.byte().await? {
                b'\n' => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b => out.push(b),
            }
        }
    }

    /// Reads an SCP acknowledgement: `\0` is OK, `\x01`/`\x02` carry an error message.
    async fn ack(&mut self, what: &str) -> Result<()> {
        match self.byte().await? {
            0 => Ok(()),
            1 | 2 => Err(command_error(what, &self.line().await?)),
            other => Err(Error::Protocol(format!(
                "{what}: unexpected SCP reply byte {other:#04x}"
            ))),
        }
    }

    /// Copies exactly `n` bytes of stdout into `sink`.
    async fn copy_exact(&mut self, sink: Sink<'_>, mut n: u64) -> Result<()> {
        while n > 0 {
            if !self.fill().await {
                return Err(Error::Connection(
                    "connection closed during transfer".into(),
                ));
            }
            let take = (self.buf.len() as u64).min(n) as usize;
            let chunk = self.buf.split_to(take);
            sink.write_all(&chunk).await?;
            n -= take as u64;
        }
        Ok(())
    }

    /// Copies stdout into `sink` until the remote side closes it.
    async fn copy_to_end(&mut self, sink: Sink<'_>) -> Result<u64> {
        let mut n = 0u64;
        while self.fill().await {
            let chunk = std::mem::take(&mut self.buf);
            sink.write_all(&chunk).await?;
            n += chunk.len() as u64;
        }
        Ok(n)
    }

    /// Drains the channel and returns the exit status.
    async fn finish(&mut self) -> Option<u32> {
        loop {
            match self.rx.wait().await {
                Some(ChannelMsg::ExtendedData { data, .. }) => self.stderr.extend_from_slice(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => self.status = Some(exit_status),
                Some(ChannelMsg::Close) | None => return self.status,
                Some(_) => {}
            }
        }
    }
}

impl ScpFs {
    pub async fn connect(site: &Site) -> Result<Self> {
        Self::connect_with(site, KnownHosts::load_default()?).await
    }

    /// Connects using an explicit known-hosts store (used by tests).
    pub async fn connect_with(site: &Site, known_hosts: KnownHosts) -> Result<Self> {
        let session = ssh::connect(site, known_hosts).await?;
        let fs = Self {
            session,
            gnu_ls: AtomicBool::new(true),
        };
        // Fail early when the account has no usable shell (e.g. SFTP-only accounts).
        let out = fs.run("pwd").await?;
        if out.status != Some(0) {
            return Err(Error::Unsupported(format!(
                "the server does not allow shell commands, which SCP needs: {}",
                out.stderr.trim()
            )));
        }
        Ok(fs)
    }

    /// Opens an exec channel running `sh -c <script>`.
    async fn open(
        &self,
        script: &str,
    ) -> Result<(ChannelReader, russh::ChannelWriteHalf<russh::client::Msg>)> {
        let channel = self
            .session
            .channel_open_session()
            .await
            .map_err(conn_err)?;
        channel
            .exec(true, format!("sh -c {}", shell_quote(script)))
            .await
            .map_err(conn_err)?;
        let (rx, tx) = channel.split();
        Ok((ChannelReader::new(rx), tx))
    }

    /// Runs `script` to completion and collects its output.
    async fn run(&self, script: &str) -> Result<Output> {
        let (mut reader, tx) = self.open(script).await?;
        tx.eof().await.ok();
        let mut stdout = Vec::new();
        reader.copy_to_end(&mut stdout).await?;
        let status = reader.finish().await;
        Ok(Output {
            status,
            stdout,
            stderr: reader.stderr(),
        })
    }

    /// Runs `script` and maps a non-zero exit status to an error.
    async fn run_ok(&self, what: &str, script: &str) -> Result<Output> {
        let out = self.run(script).await?;
        if out.status == Some(0) {
            Ok(out)
        } else {
            Err(command_error(what, &out.stderr))
        }
    }

    /// `ls -l` of `target` (`-d` for a single entry), retrying without GNU options if needed.
    async fn ls(&self, target: &str, single: bool) -> Result<(Vec<u8>, bool)> {
        let flags = if single { "-ldL" } else { "-lAL" };
        let q = shell_quote(target);
        if self.gnu_ls.load(Ordering::Relaxed) {
            let out = self
                .run(&format!("LC_ALL=C ls {flags} --time-style=+%s -- {q}"))
                .await?;
            // `ls` exits with 1 for "minor problems" such as one broken link: keep the output.
            if !out.stdout.is_empty() || out.status == Some(0) {
                return Ok((out.stdout, true));
            }
            let err = out.stderr.to_ascii_lowercase();
            if !(err.contains("option") || err.contains("usage")) {
                return Err(command_error(&format!("ls {target}"), &out.stderr));
            }
            self.gnu_ls.store(false, Ordering::Relaxed);
        }
        let out = self.run(&format!("LC_ALL=C ls {flags} -- {q}")).await?;
        if out.stdout.is_empty() && out.status != Some(0) {
            return Err(command_error(&format!("ls {target}"), &out.stderr));
        }
        Ok((out.stdout, false))
    }
}

/// Splits `line` into whitespace separated fields, returning each field with its byte offset.
fn fields(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                out.push((s, &line[s..i]));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, &line[s..]));
    }
    out
}

fn month(name: &str) -> Option<u32> {
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = name.to_ascii_lowercase();
    months
        .iter()
        .position(|m| *m == lower)
        .map(|i| i as u32 + 1)
}

/// Parses `Mon DD HH:MM` (within the last year) or `Mon DD YYYY`.
fn parse_ls_date(
    mon: &str,
    day: &str,
    time_or_year: &str,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let m = month(mon)?;
    let d: u32 = day.parse().ok()?;
    if let Some((h, min)) = time_or_year.split_once(':') {
        let (h, min): (u32, u32) = (h.parse().ok()?, min.parse().ok()?);
        let mut year = now.year();
        let mk = |y| {
            NaiveDate::from_ymd_opt(y, m, d)
                .and_then(|date| date.and_hms_opt(h, min, 0))
                .map(|dt: NaiveDateTime| Utc.from_utc_datetime(&dt))
        };
        let mut dt = mk(year)?;
        // `ls` shows the time only for recent files: a date "in the future" belongs to last year.
        if dt > now + chrono::Duration::days(1) {
            year -= 1;
            dt = mk(year)?;
        }
        Some(dt)
    } else {
        let y: i32 = time_or_year.parse().ok()?;
        NaiveDate::from_ymd_opt(y, m, d)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|dt| Utc.from_utc_datetime(&dt))
    }
}

/// Parses one line of `ls -l` output (`epoch` = produced with `--time-style=+%s`).
pub fn parse_ls_line(dir: &str, line: &str, epoch: bool, now: DateTime<Utc>) -> Option<Entry> {
    let f = fields(line);
    let date_fields = if epoch { 1 } else { 3 };
    // perms links owner group size <date…> name
    if f.len() < 5 + date_fields + 1 {
        return None;
    }
    let perms = f[0].1;
    let kind = match perms.chars().next()? {
        'd' => EntryKind::Dir,
        'l' => EntryKind::Symlink,
        '-' => EntryKind::File,
        _ => return None, // devices, sockets, "total N"…
    };
    if perms.len() < 10 {
        return None;
    }
    let size: u64 = f[4].1.parse().ok()?;
    let modified = if epoch {
        f[5].1
            .parse::<i64>()
            .ok()
            .and_then(|t| DateTime::<Utc>::from_timestamp(t, 0))
    } else {
        parse_ls_date(f[5].1, f[6].1, f[7].1, now)
    };
    let name_start = f[5 + date_fields].0;
    let mut name = &line[name_start..];
    if kind == EntryKind::Symlink
        && let Some((n, _target)) = name.split_once(" -> ")
    {
        name = n;
    }
    // `ls -d` prints the full path we asked for.
    let name = path::file_name(name.trim_end_matches(['\r', '\n']));
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let mut mode = 0u32;
    for (i, c) in perms[1..10].chars().enumerate() {
        if c != '-' {
            mode |= 1 << (8 - i);
        }
    }
    Some(Entry {
        path: path::join(dir, &name),
        name,
        kind,
        size: if kind == EntryKind::Dir { 0 } else { size },
        modified,
        permissions: Some(mode),
    })
}

#[async_trait]
impl RemoteFs for ScpFs {
    fn protocol(&self) -> Protocol {
        Protocol::Scp
    }

    async fn home(&self) -> Result<String> {
        let out = self.run_ok("pwd", "pwd").await?;
        Ok(path::normalize(String::from_utf8_lossy(&out.stdout).trim()))
    }

    async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        let dir = path::normalize(dir);
        let (stdout, epoch) = self.ls(&dir, false).await?;
        let now = Utc::now();
        Ok(String::from_utf8_lossy(&stdout)
            .lines()
            .filter_map(|l| parse_ls_line(&dir, l, epoch, now))
            .collect())
    }

    async fn stat(&self, p: &str) -> Result<Entry> {
        let p = path::normalize(p);
        if p == "/" {
            return Ok(Entry {
                name: "/".into(),
                path: p,
                kind: EntryKind::Dir,
                size: 0,
                modified: None,
                permissions: None,
            });
        }
        let (stdout, epoch) = self.ls(&p, true).await?;
        let parent = path::parent(&p).unwrap_or_else(|| "/".into());
        let text = String::from_utf8_lossy(&stdout);
        let line = text
            .lines()
            .next()
            .ok_or_else(|| Error::NotFound(p.clone()))?;
        let mut e = parse_ls_line(&parent, line, epoch, Utc::now())
            .ok_or_else(|| Error::Protocol(format!("cannot parse `ls` output: {line}")))?;
        e.name = path::file_name(&p);
        e.path = p;
        Ok(e)
    }

    async fn mkdir(&self, p: &str) -> Result<()> {
        let p = path::normalize(p);
        self.run_ok(
            &format!("mkdir {p}"),
            &format!("mkdir -- {}", shell_quote(&p)),
        )
        .await
        .map(|_| ())
    }

    async fn remove_file(&self, p: &str) -> Result<()> {
        let p = path::normalize(p);
        self.run_ok(&format!("rm {p}"), &format!("rm -- {}", shell_quote(&p)))
            .await
            .map(|_| ())
    }

    async fn remove_dir(&self, p: &str) -> Result<()> {
        let p = path::normalize(p);
        self.run_ok(
            &format!("rmdir {p}"),
            &format!("rmdir -- {}", shell_quote(&p)),
        )
        .await
        .map(|_| ())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (from, to) = (path::normalize(from), path::normalize(to));
        let (qf, qt) = (shell_quote(&from), shell_quote(&to));
        // `mv` silently replaces the target; refuse like the other backends do.
        let script = format!(
            "if [ -e {qt} ]; then echo \"{to}: File exists\" >&2; exit 1; fi; mv -- {qf} {qt}"
        );
        self.run_ok(&format!("mv {from}"), &script)
            .await
            .map(|_| ())
    }

    async fn download(&self, p: &str, sink: Sink<'_>) -> Result<u64> {
        let p = path::normalize(p);
        let what = format!("scp {p}");
        let (mut reader, tx) = self.open(&format!("scp -f -- {}", shell_quote(&p))).await?;
        let mut w = tx.make_writer();
        w.write_all(&[0]).await?;
        w.flush().await?;
        // Optional `T<mtime> 0 <atime> 0` record precedes the file header when -p is used.
        let header = loop {
            match reader.byte().await? {
                b'T' => {
                    reader.line().await?;
                    w.write_all(&[0]).await?;
                    w.flush().await?;
                }
                b'C' => break reader.line().await?,
                1 | 2 => return Err(command_error(&what, &reader.line().await?)),
                b'D' => {
                    return Err(Error::Protocol(format!("{what}: is a directory")));
                }
                other => {
                    return Err(Error::Protocol(format!(
                        "{what}: unexpected SCP record {other:#04x}"
                    )));
                }
            }
        };
        // "0644 <size> <name>"
        let size: u64 = header
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| Error::Protocol(format!("{what}: bad SCP header `{header}`")))?;
        w.write_all(&[0]).await?;
        w.flush().await?;
        reader.copy_exact(sink, size).await?;
        reader.ack(&what).await?;
        w.write_all(&[0]).await?;
        w.flush().await?;
        tx.eof().await.ok();
        reader.finish().await;
        sink.flush().await?;
        Ok(size)
    }

    async fn upload(&self, p: &str, source: Source<'_>, size: u64) -> Result<u64> {
        let p = path::normalize(p);
        let what = format!("scp {p}");
        let (mut reader, tx) = self.open(&format!("scp -t -- {}", shell_quote(&p))).await?;
        let mut w = tx.make_writer();
        reader.ack(&what).await?;
        let name = path::file_name(&p).replace('\n', " ");
        w.write_all(format!("C0644 {size} {name}\n").as_bytes())
            .await?;
        w.flush().await?;
        reader.ack(&what).await?;
        let sent = tokio::io::copy(&mut source.take(size), &mut w).await?;
        if sent != size {
            return Err(Error::Protocol(format!(
                "{what}: source ended after {sent} of {size} bytes"
            )));
        }
        w.write_all(&[0]).await?;
        w.flush().await?;
        reader.ack(&what).await?;
        tx.eof().await.ok();
        reader.finish().await;
        Ok(sent)
    }

    fn can_resume_download(&self) -> bool {
        true
    }

    fn can_resume_upload(&self) -> bool {
        true
    }

    async fn download_from(&self, p: &str, offset: u64, sink: Sink<'_>) -> Result<u64> {
        if offset == 0 {
            return self.download(p, sink).await;
        }
        let p = path::normalize(p);
        let (mut reader, tx) = self
            .open(&format!("tail -c +{} -- {}", offset + 1, shell_quote(&p)))
            .await?;
        tx.eof().await.ok();
        let n = reader.copy_to_end(sink).await?;
        if reader.finish().await != Some(0) {
            return Err(command_error(&format!("tail {p}"), &reader.stderr()));
        }
        sink.flush().await?;
        Ok(n)
    }

    async fn upload_from(
        &self,
        p: &str,
        offset: u64,
        source: Source<'_>,
        size: u64,
    ) -> Result<u64> {
        if offset == 0 {
            return self.upload(p, source, size).await;
        }
        let p = path::normalize(p);
        let (mut reader, tx) = self.open(&format!("cat >> {}", shell_quote(&p))).await?;
        let mut w = tx.make_writer();
        let sent = tokio::io::copy(source, &mut w).await?;
        w.flush().await?;
        tx.eof().await.ok();
        if reader.finish().await != Some(0) {
            return Err(command_error(&format!("cat >> {p}"), &reader.stderr()));
        }
        Ok(sent)
    }

    async fn disconnect(&self) -> Result<()> {
        ssh::disconnect(&self.session).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 10, 12, 0, 0).unwrap()
    }

    #[test]
    fn quotes_for_the_shell() {
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn parses_gnu_epoch_listing() {
        let lines = [
            "total 12",
            "drwxr-xr-x 2 bob bob 4096 1700000000 My Docs",
            "-rw-r--r-- 1 bob bob 1234 1700000001 notes final.txt",
            "lrwxrwxrwx 1 bob bob    7 1700000002 link -> target",
            "crw-rw-rw- 1 root root 1, 3 1700000003 null",
        ];
        let entries: Vec<_> = lines
            .iter()
            .filter_map(|l| parse_ls_line("/home/bob", l, true, now()))
            .collect();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "My Docs");
        assert!(entries[0].is_dir());
        assert_eq!(entries[1].path, "/home/bob/notes final.txt");
        assert_eq!(entries[1].size, 1234);
        assert_eq!(entries[1].permissions_string(), "-rw-r--r--");
        assert_eq!(entries[1].modified.unwrap().timestamp(), 1_700_000_001);
        assert_eq!(entries[2].name, "link");
        assert_eq!(entries[2].kind, EntryKind::Symlink);
    }

    #[test]
    fn parses_classic_dates() {
        let recent =
            parse_ls_line("/", "-rw-r--r-- 1 u g 5 Feb 28 09:15 a.txt", false, now()).unwrap();
        assert_eq!(recent.modified.unwrap().year(), 2026);
        // December with a time can only be last year when "now" is March.
        let last_year =
            parse_ls_line("/", "-rw-r--r-- 1 u g 5 Dec 24 18:00 b.txt", false, now()).unwrap();
        assert_eq!(last_year.modified.unwrap().year(), 2025);
        let old =
            parse_ls_line("/", "-rw-r--r-- 1 u g 5 Jan  2  2019 c d.txt", false, now()).unwrap();
        assert_eq!(old.name, "c d.txt");
        assert_eq!(old.modified.unwrap().year(), 2019);
    }

    #[test]
    fn single_entry_listing_uses_basename() {
        let e = parse_ls_line(
            "/srv",
            "-rw-r--r-- 1 u g 9 1700000000 /srv/data.bin",
            true,
            now(),
        )
        .unwrap();
        assert_eq!(e.name, "data.bin");
        assert_eq!(e.path, "/srv/data.bin");
    }
}
