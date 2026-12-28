use super::*;
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

pub(super) const PERSONAL: &str =
    "# 个人工作指南\n\n- 先了解项目约定，完成后验证结果。\n- 个人笔记和常用脚本放在 /personal。";
pub(super) const GROUP: &str = "# 项目协作指南\n\n- 开始前确认分工，修改共享文件前查看已有工作。\n- 团队资料和交付物放在 /shared，在群里说明位置。";

#[derive(Default, Deserialize)]
pub(super) struct Edit {
    guide: Option<String>,
    previous: Option<String>,
}

fn path(kind: &str, id: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(bindings::directory(kind, id)?).join("AGENTS.md"))
}

const MAX: u64 = 64 * 1024;
pub(super) fn read(kind: &str, id: &str) -> Result<String> {
    let file = path(kind, id)?;
    match fs::symlink_metadata(&file) {
        Ok(info) if info.is_file() && info.len() <= MAX => (),
        Ok(_) => return Err(CONFLICT),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => return Err(ERR),
    }
    let mut text = String::new();
    fs::File::open(file)
        .map_err(|_| ERR)?
        .take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(|_| CONFLICT)?;
    if text.len() as u64 > MAX {
        return Err(CONFLICT);
    }
    Ok(text)
}

impl Edit {
    pub(super) fn create(&self, kind: &str, id: &str) -> Result<()> {
        let default = if kind == "employees" { PERSONAL } else { GROUP };
        write(kind, id, self.guide.as_deref().unwrap_or(default))
    }
    pub(super) fn update(&self, kind: &str, id: &str) -> Result<()> {
        let Some(text) = &self.guide else {
            return Ok(());
        };
        if self.previous.as_ref() == Some(text) {
            return Ok(());
        }
        let current = read(kind, id)?;
        if self.previous.as_ref() != Some(&current) {
            return Err(CONFLICT);
        }
        write(kind, id, text)
    }
}

fn write(kind: &str, id: &str, text: &str) -> Result<()> {
    if text.len() as u64 > MAX || text.contains('\0') {
        return Err(BAD);
    }
    let file = path(kind, id)?;
    let tmp = file.with_file_name(format!(".AGENTS-{}.tmp", std::process::id()));
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| ERR)?;
    if out
        .write_all(text.as_bytes())
        .and_then(|_| fs::rename(&tmp, file))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
        return Err(ERR);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_edits_are_file_backed_and_reject_stale_edits() {
        let initial = Edit::default();
        initial.create("employees", "test").unwrap();
        assert_eq!(read("employees", "test").unwrap(), PERSONAL);
        let path = path("employees", "test").unwrap();
        fs::write(&path, "edited by agent").unwrap();
        let edit = Edit {
            guide: Some("new".into()),
            previous: Some(PERSONAL.into()),
        };
        assert_eq!(edit.update("employees", "test"), Err(CONFLICT));
        assert_eq!(read("employees", "test").unwrap(), "edited by agent");
        Edit {
            previous: Some("edited by agent".into()),
            ..edit
        }
        .update("employees", "test")
        .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "new");
    }
}
