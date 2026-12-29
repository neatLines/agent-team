use super::*;
use axum::extract::{DefaultBodyLimit, Multipart};
use std::{
    fs::{self, File, OpenOptions},
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path as DiskPath, PathBuf},
};
use tokio::io::AsyncWriteExt;

const MAX_FILES: usize = 8;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const TOO_LARGE: StatusCode = StatusCode::PAYLOAD_TOO_LARGE;

pub(crate) fn route() -> axum::routing::MethodRouter<App> {
    // Allow for multipart headers and the separate message field.
    post(send).layer(DefaultBodyLimit::max(MAX_BYTES + 128 * 1024))
}

async fn send(State(app): State<App>, Path(id): Path<i64>, form: Multipart) -> Result<StatusCode> {
    let r = {
        let db = app.db.lock().map_err(|_| ERR)?;
        room(&db, id)?
    };
    if r.space.archived {
        return Err(BAD);
    }
    let delivery = receive(&r, id, form).await?;
    dispatch::submit(&app, id, &delivery.message)?;
    delivery.commit();
    Ok(StatusCode::ACCEPTED)
}

// Keep the sandbox-writable directories open. Linux resolves each child
// relative to its original parent even if a sandbox replaces a directory.
fn open_dir(path: &DiskPath) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| ERR)
}

fn child(parent: &File, name: &str) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd())).join(name)
}

struct Delivery {
    uploads: File,
    pending: Vec<(String, File, String)>,
    message: String,
}

impl Delivery {
    fn create(&mut self, name: &str) -> Result<(String, tokio::fs::File)> {
        if self.pending.len() >= MAX_FILES {
            return Err(TOO_LARGE);
        }
        if name.trim().is_empty()
            || name.len() > 255
            || matches!(name, "." | "..")
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
        {
            return Err(BAD);
        }
        let key = uuid::Uuid::new_v4().simple().to_string();
        let path = child(&self.uploads, &key);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|_| ERR)?;
        let (dir, file) = open_dir(&path)
            .and_then(|dir| {
                let file = OpenOptions::new()
                    .write(true)
                    .mode(0o600)
                    .create_new(true)
                    .open(child(&dir, name))
                    .map_err(|_| ERR)?;
                Ok((dir, file))
            })
            .inspect_err(|_| {
                let _ = fs::remove_dir(&path);
            })?;
        let relative = format!("{key}/{name}");
        self.pending.push((key, dir, name.to_owned()));
        Ok((relative, tokio::fs::File::from_std(file)))
    }

    fn commit(mut self) {
        self.pending.clear();
    }
}

impl Drop for Delivery {
    fn drop(&mut self) {
        // A cancelled stream, invalid later field, or failed dispatch rolls
        // back only files created by this request.
        for (key, dir, name) in &self.pending {
            let _ = fs::remove_file(child(dir, name));
            let _ = fs::remove_dir(child(&self.uploads, key));
        }
    }
}

async fn receive(r: &Room, id: i64, mut form: Multipart) -> Result<Delivery> {
    let (base, mount) = if r.dm {
        (
            bindings::directory("employees", &r.space.lead)?,
            "/personal",
        )
    } else {
        (bindings::directory("groups", &id.to_string())?, "/shared")
    };
    let path = DiskPath::new(&base).join("uploads");
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&path)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(ERR);
    }
    let mut delivery = Delivery {
        uploads: open_dir(&path)?,
        pending: Vec::new(),
        message: String::new(),
    };
    let mut message = None;
    let mut remaining = MAX_BYTES;
    let mut paths = Vec::new();
    while let Some(mut field) = form.next_field().await.map_err(|e| e.status())? {
        match field.name() {
            Some("message") if message.is_none() && field.file_name().is_none() => {
                let mut data = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(|e| e.status())? {
                    if data.len() + chunk.len() > 4 * 6000 {
                        return Err(BAD);
                    }
                    data.extend_from_slice(&chunk);
                }
                let text = String::from_utf8(data).map_err(|_| BAD)?;
                if text.chars().count() > 6000 {
                    return Err(BAD);
                }
                message = Some(text);
            }
            Some("file") => {
                let (path, mut file) = delivery.create(field.file_name().ok_or(BAD)?)?;
                while let Some(chunk) = field.chunk().await.map_err(|e| e.status())? {
                    remaining = remaining.checked_sub(chunk.len()).ok_or(TOO_LARGE)?;
                    file.write_all(&chunk).await.map_err(|_| ERR)?;
                }
                file.flush().await.map_err(|_| ERR)?;
                paths.push(format!("{mount}/uploads/{path}"));
            }
            _ => return Err(BAD),
        }
    }
    if paths.is_empty() {
        return Err(BAD);
    }
    let text = message.as_deref().unwrap_or_default().trim();
    delivery.message = format!(
        "{}\n附件路径\n{}",
        if text.is_empty() {
            "请查看附件。"
        } else {
            text
        },
        paths.join("\n")
    );
    Ok(delivery)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, extract::FromRequest};
    use std::os::unix::fs::symlink;

    async fn form(names: &[&str]) -> Multipart {
        let mut body =
            "--test\r\nContent-Disposition: form-data; name=\"message\"\r\n\r\n@Max 汇总\r\n"
                .as_bytes()
                .to_vec();
        for name in names {
            body.extend(format!("--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n").as_bytes());
            body.extend(b"PK\x03\x04\x00\xffraw-data\r\n");
        }
        body.extend(b"--test--\r\n");
        let req = Request::builder()
            .header("content-type", "multipart/form-data; boundary=test")
            .body(Body::from(body))
            .unwrap();
        Multipart::from_request(req, &()).await.unwrap()
    }

    #[tokio::test]
    async fn same_named_files_keep_binary_content_and_use_the_room_mount() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        for dm in [true, false] {
            let id = insert(&db, &direct("max"), dm).unwrap();
            let r = room(&db, id).unwrap();
            let (mount, root) = if dm {
                (
                    "/personal",
                    bindings::directory("employees", "max").unwrap(),
                )
            } else {
                (
                    "/shared",
                    bindings::directory("groups", &id.to_string()).unwrap(),
                )
            };
            let files = form(&["报表 1.xlsx", "报表 1.xlsx"]).await;
            let delivery = receive(&r, id, files).await.unwrap();
            assert!(delivery.message.starts_with("@Max 汇总\n"));
            assert!(!delivery.message.contains("raw-data"));
            let paths = delivery
                .message
                .lines()
                .filter_map(|line| line.strip_prefix(mount))
                .collect::<Vec<_>>();
            assert_eq!(paths.len(), 2);
            assert_ne!(paths[0], paths[1]);
            for path in paths {
                assert!(path.starts_with("/uploads/") && path.ends_with("/报表 1.xlsx"));
                assert_eq!(
                    fs::read(format!("{root}{path}")).unwrap(),
                    b"PK\x03\x04\x00\xffraw-data"
                );
            }
            delivery.commit();
            assert_eq!(fs::read_dir(format!("{root}/uploads")).unwrap().count(), 2);
        }
    }

    #[tokio::test]
    async fn aborted_or_invalid_batches_leave_no_files_and_cannot_follow_symlinks() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let id = insert(&db, &direct("max"), false).unwrap();
        let r = room(&db, id).unwrap();
        let root = resources::managed_root()
            .unwrap()
            .join(format!("groups/{id}"));
        drop(
            receive(&r, id, form(&["cancelled.xlsx"]).await)
                .await
                .unwrap(),
        );
        for names in [
            &[][..],
            &["ok.txt", "../bad"],
            &["ok.txt", ".."],
            &["ok"; 9],
        ] {
            assert!(receive(&r, id, form(names).await).await.is_err());
        }
        fs::remove_dir(root.join("uploads")).unwrap();
        let outside = root.join("other");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, root.join("uploads")).unwrap();
        assert!(receive(&r, id, form(&["no.pdf"]).await).await.is_err());
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }
}
