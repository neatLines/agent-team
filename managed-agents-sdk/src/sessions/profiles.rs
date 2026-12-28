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

impl Profile {
    pub fn adapter_id(&self) -> &str {
        self.adapter
            .as_deref()
            .unwrap_or(crate::acp::adapters::DEFAULT_ADAPTER)
    }
}
impl Client {
    pub async fn profile(&self, id: &str) -> SdkResult<Profile> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        get_profile(&conn, id)
    }
    pub async fn configure(&self, id: &str, p: &Profile) -> SdkResult<()> {
        if p.instructions.len() > 16000
            || !valid_model(&p.model)
            || (!p.reasoning_effort.is_empty()
                && !reasoning_efforts(p.adapter_id()).contains(&p.reasoning_effort.as_str()))
            || p.timeout_seconds.is_some_and(|s| !(1..=86400).contains(&s))
            || p.adapter
                .as_deref()
                .is_some_and(|s| capabilities(s).is_none())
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
    /// Empty leaves the native session setting unchanged.
    pub reasoning_effort: String,
    /// Optional execution limit in seconds (1..=86400).
    pub timeout_seconds: Option<u64>,
}
