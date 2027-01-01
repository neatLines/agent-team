//! Read completed artifacts from the session's explicit, shared host workspace.
//! The host chooses the root. Agent-provided names are resolved one component at
//! a time beneath pinned directory descriptors, never via a shell or a symlink.
use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    },
};

#[derive(Clone)]
pub struct Artifacts(Session);
impl Session {
    pub fn artifacts(&self) -> Artifacts {
        Artifacts(self.clone())
    }
}

fn io(e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::NotFound => Error::NotFound,
        std::io::ErrorKind::AlreadyExists => Error::Conflict,
        _ => Error::Forbidden,
    }
}

fn fd(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn open(path: &Path, dir: bool) -> SdkResult<File> {
    let flags = libc::O_NOFOLLOW | libc::O_PATH | if dir { libc::O_DIRECTORY } else { 0 };
    let f = File::options()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .map_err(io)?;
    let meta = f.metadata().map_err(io)?;
    if !dir && (!meta.is_file() || meta.nlink() != 1) {
        return Err(Error::Forbidden);
    }
    // Open for reading only after checking the pinned inode, never a device or FIFO.
    if dir {
        Ok(f)
    } else {
        File::open(fd(&f)).map_err(io)
    }
}

fn root(ws: &WorkspaceSpec) -> SdkResult<File> {
    if !cfg!(target_os = "linux") {
        return Err(Error::Unsupported);
    }
    ws.mounts_json().map_err(|_| Error::Invalid)?;
    if ["/run/secrets", "/harness-config", "/agent-state"]
        .iter()
        .any(|p| ws.cwd == *p || ws.cwd.starts_with(&format!("{p}/")))
    {
        return Err(Error::Forbidden);
    }
    let m = ws
        .mounts
        .iter()
        .find(|m| m.target == ws.cwd)
        .ok_or(Error::Unsupported)?;
    open(Path::new(&m.source), true)
}
fn resolve(mut current: File, name: &str, directory: bool) -> SdkResult<File> {
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        if matches!(part, "" | "." | "..") || part.contains('\0') {
            return Err(Error::Invalid);
        }
        current = open(
            &fd(&current).join(part),
            directory || parts.peek().is_some(),
        )?;
    }
    Ok(current)
}

fn read(ws: &WorkspaceSpec, name: &str, limit: usize, preview: bool) -> SdkResult<Vec<u8>> {
    let file = resolve(root(ws)?, name, false)?;
    let before = file.metadata().map_err(io)?;
    if !preview && before.len() > limit as u64 {
        return Err(Error::Invalid);
    }
    let expected = before.len().min(limit as u64);
    let mut bytes = Vec::new();
    (&file).take(expected).read_to_end(&mut bytes).map_err(io)?;
    let after = file.metadata().map_err(io)?;
    if bytes.len() as u64 != expected
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || after.nlink() != 1
    {
        return Err(Error::Conflict);
    }
    // Artifacts must be byte-exact. Reject rather than rewrite a mounted secret.
    for mount in &ws.mounts {
        if mount.target.starts_with("/run/secrets/") {
            let value = fs::read_to_string(Path::new(&mount.source).join("value"))
                .map_err(|_| Error::Forbidden)?;
            let secret = value.trim_end().as_bytes();
            if !secret.is_empty()
                && (bytes.windows(secret.len()).any(|b| b == secret)
                    || (preview
                        && expected < before.len()
                        && (1..secret.len()).any(|n| bytes.ends_with(&secret[..n]))))
            {
                return Err(Error::Forbidden);
            }
        }
    }
    Ok(bytes)
}

impl Artifacts {
    fn workspace(&self) -> SdkResult<WorkspaceSpec> {
        let c = self.0.client.db.lock().map_err(|_| ERR)?;
        live::idle(&c, self.0.id)?;
        Ok(session::settings(&c, self.0.id)?.workspace)
    }

    /// Sorted UTF-8 filenames of regular, single-link files in the working directory.
    pub async fn list(&self) -> SdkResult<Vec<String>> {
        self.list_dir("").await
    }
    pub async fn list_dir(&self, name: &str) -> SdkResult<Vec<String>> {
        let ws = self.workspace()?;
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            let root = root(&ws)?;
            let dir = if name.is_empty() {
                root
            } else {
                resolve(root, &name, true)?
            };
            let mut names = Vec::new();
            for entry in fs::read_dir(fd(&dir)).map_err(io)? {
                let entry = entry.map_err(io)?;
                let meta = entry.metadata().map_err(io)?;
                if meta.is_file()
                    && meta.nlink() == 1
                    && let Ok(name) = entry.file_name().into_string()
                {
                    names.push(name)
                }
            }
            names.sort();
            Ok(names)
        })
        .await
        .map_err(|_| ERR)?
    }
    pub async fn read(&self, name: &str) -> SdkResult<Vec<u8>> {
        self.read_limited(name, usize::MAX).await
    }
    /// Reject oversized files; never return a truncated prefix.
    pub async fn read_limited(&self, name: &str, limit: usize) -> SdkResult<Vec<u8>> {
        let ws = self.workspace()?;
        let name = name.to_string();
        tokio::task::spawn_blocking(move || read(&ws, &name, limit, false))
            .await
            .map_err(|_| ERR)?
    }
    /// Explicitly read at most the first limit bytes for display.
    pub async fn preview(&self, name: &str, limit: usize) -> SdkResult<Vec<u8>> {
        let ws = self.workspace()?;
        let name = name.to_string();
        tokio::task::spawn_blocking(move || read(&ws, &name, limit, true))
            .await
            .map_err(|_| ERR)?
    }
    pub async fn read_text(&self, name: &str) -> SdkResult<String> {
        String::from_utf8(self.read(name).await?).map_err(|_| Error::Invalid)
    }
    /// Copy into a new, caller-selected local file. Existing destinations are never overwritten.
    pub async fn download(&self, name: &str, destination: impl AsRef<Path>) -> SdkResult<()> {
        let bytes = self.read(name).await?;
        let path = destination.as_ref().to_owned();
        tokio::task::spawn_blocking(move || {
            let mut out = File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .map_err(io)?;
            if let Err(e) = out.write_all(&bytes).and_then(|_| out.sync_all()) {
                let _ = fs::remove_file(path);
                return Err(io(e));
            }
            Ok(())
        })
        .await
        .map_err(|_| ERR)?
    }
}
