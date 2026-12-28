use super::*;
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

pub(super) const PERSONAL: &str = "# 个人工作指南

- 执行器支持时，可自主使用原生 Subagent。
- 个人笔记和常用脚本放在 /personal。

## 个人记忆

- `/personal/MEMORY.md` 只记稳定的用户偏好和跨项目可复用的经验。遇到可复用的经验，简述适用条件和做法。项目专属决策留在群里。
- 写前先读。按主题更新原条目，合并重复内容，移除已确认过期或被替代的结论。没有新增或变化就不写，文件可留空。
- 临时分支、提交号、补丁和测试日志放在交付文档或验证报告中。记忆里不写凭据、逐轮记录或临时推测。";
pub(super) const GROUP: &str = "# 项目协作指南

- 多人协作时明确目标、基线和交付要求。
- 团队资料和交付物放在 /shared，在群里说明位置。修改共享文件前查看已有工作。

## 项目记忆

- `/shared/MEMORY.md` 只记已确认且长期有效的项目决策、接口约定和关键背景，简述结论及适用范围。任务进度写入 `/shared/TASKS.md`。
- 写前先读。按主题更新原条目，合并重复内容，移除已确认过期或被替代的结论。没有新增或变化就不写，文件可留空。
- 临时分支、提交号、补丁和测试日志放在交付文档或验证报告中。记忆里不写凭据、逐轮记录或临时推测。";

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
    read_file(path(kind, id)?)
}

pub(super) fn checklist(id: &str) -> Result<Vec<Value>> {
    let text = read_file(path("groups", id)?.with_file_name("TASKS.md"))?;
    Ok(text
        .lines()
        .filter_map(|line| {
            let (mark, title) = line.trim().strip_prefix("- [")?.split_once("] ")?;
            let stage = match mark {
                " " => "todo",
                "~" => "running",
                "!" => "blocked",
                "x" | "X" => "done",
                _ => return None,
            };
            let title = title.trim();
            (!title.is_empty()).then(|| json!({"title":title,"stage":stage}))
        })
        .collect())
}

fn read_file(file: PathBuf) -> Result<String> {
    match fs::symlink_metadata(&file) {
        Ok(info) if info.is_file() && info.len() <= MAX => (),
        Ok(_) => return Err(CONFLICT),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => return Err(ERR),
    }
    let mut text = String::new();
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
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
        let file = path(kind, id)?;
        write(file.clone(), self.guide.as_deref().unwrap_or(default))?;
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(file.with_file_name("MEMORY.md"))
        {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => memory(kind, id).map(|_| ()),
            Err(_) => Err(ERR),
        }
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
        write(path(kind, id)?, text)
    }
}

pub(super) fn memory(kind: &str, id: &str) -> Result<String> {
    read_file(path(kind, id)?.with_file_name("MEMORY.md"))
}
pub(super) fn save_memory(kind: &str, id: &str, previous: &str, text: &str) -> Result<()> {
    if memory(kind, id)? != previous {
        return Err(CONFLICT);
    }
    write(path(kind, id)?.with_file_name("MEMORY.md"), text)
}
fn write(file: PathBuf, text: &str) -> Result<()> {
    if text.len() as u64 > MAX || text.contains('\0') {
        return Err(BAD);
    }
    let tmp = file.with_file_name(format!(
        ".team-{}-{}.tmp",
        std::process::id(),
        file.file_name().unwrap_or_default().to_string_lossy()
    ));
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
    fn memory_guidance_distinguishes_personal_and_project_scope() {
        assert!(PERSONAL.contains("跨项目") && PERSONAL.contains("用户偏好"));
        assert!(GROUP.contains("项目决策") && GROUP.contains("/shared/TASKS.md"));
        for guide in [PERSONAL, GROUP] {
            for rule in ["可留空", "更新原条目", "过期", "日志", "凭据"] {
                assert!(guide.contains(rule), "missing guidance: {rule}");
            }
        }
    }

    #[test]
    fn default_guides_describe_their_own_memory_scope() {
        assert!(PERSONAL.contains("/personal/MEMORY.md") && PERSONAL.contains("用户偏好"));
        assert!(GROUP.contains("/shared/MEMORY.md") && GROUP.contains("项目决策"));
        assert!(!GROUP.contains("/personal/MEMORY.md"));
        assert!(!PERSONAL.contains("/shared/MEMORY.md"));
    }
    #[test]
    fn memory_is_separate_from_guides_and_scoped_to_its_owner() {
        for kind in ["employees", "groups"] {
            Edit::default().create(kind, "616").unwrap();
            assert!(
                path(kind, "616")
                    .unwrap()
                    .with_file_name("MEMORY.md")
                    .is_file()
            );
            assert_eq!(memory(kind, "616").unwrap(), "");
        }
        save_memory("employees", "616", "", "private").unwrap();
        assert_eq!(memory("groups", "616").unwrap(), "");
        assert_eq!(read("employees", "616").unwrap(), PERSONAL);
        assert_eq!(save_memory("employees", "616", "", "stale"), Err(CONFLICT));
        assert_eq!(memory("employees", "616").unwrap(), "private");
        let file = path("groups", "616").unwrap().with_file_name("MEMORY.md");
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", file).unwrap();
        assert_eq!(memory("groups", "616"), Err(CONFLICT));
        assert_eq!(save_memory("groups", "616", "", "unsafe"), Err(CONFLICT));
    }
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

#[cfg(test)]
mod checklist_tests {
    use super::*;
    #[test]
    fn checklist_tracks_group_file_and_rejects_symlinks() {
        let dir = bindings::directory("groups", "checklist").unwrap();
        let path = PathBuf::from(dir).join("TASKS.md");
        fs::write(
            &path,
            "# Sprint\n- [ ] Plan\n- [~] @Ada code\n- [!] test\n- [x] done\nother",
        )
        .unwrap();
        let list = checklist("checklist").unwrap();
        assert_eq!(list.len(), 4);
        assert_eq!(list[1]["title"], "@Ada code");
        assert_eq!(list[2]["stage"], "blocked");
        fs::remove_file(&path).unwrap();
        assert!(checklist("checklist").unwrap().is_empty());
        std::os::unix::fs::symlink("AGENTS.md", &path).unwrap();
        assert!(checklist("checklist").is_err());
        fs::remove_file(&path).unwrap();
    }
}
