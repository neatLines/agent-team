use super::*;

const BAD: Error = Error::Invalid;
pub(crate) fn get_profile(c: &Connection, id: &str) -> Result<Profile, Error> {
    agent(c, id)?;
    let row: Option<String> = c
        .query_row("SELECT body FROM profiles WHERE agent=?", [id], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|_| ERR)?;
    Ok(row
        .map(|s| serde_json::from_str(&s))
        .transpose()
        .map_err(|_| ERR)?
        .unwrap_or_default())
}

impl Client {
    pub async fn profile(&self, id: &str) -> SdkResult<Profile> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        get_profile(&conn, id)
    }
    pub async fn configure(&self, id: &str, p: &Profile) -> SdkResult<()> {
        if p.instructions.len() > 16000
            || !valid_model(&p.model)
            || p.timeout_seconds.is_some_and(|s| !(1..=1800).contains(&s))
            || p.adapter
                .as_deref()
                .is_some_and(|s| !matches!(s, "pi" | "dsh" | "codex" | "mcode"))
        {
            return Err(BAD);
        }
        let c = self.db.lock().map_err(|_| ERR)?;
        agent(&c, id)?;
        c.execute(
            "INSERT INTO profiles VALUES(?,?) ON CONFLICT(agent) DO UPDATE SET body=excluded.body WHERE profiles.body<>excluded.body",
            params![id, serde_json::to_string(&p).map_err(|_| ERR)?],
        )
        .map_err(|_| ERR)?;
        Ok(())
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub instructions: String,
    pub disabled: bool,
    pub adapter: Option<String>,
    pub model: String,
    pub timeout_seconds: Option<u64>,
}
