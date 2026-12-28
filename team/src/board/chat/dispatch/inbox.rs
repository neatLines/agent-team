use super::*;

// Link a single delivery to each request. The queue, chat timeline and wake-up
// mechanism remain shared with ordinary messages. Caller holds a transaction.
fn deliver(db: &Connection, request: i64, body: &str, automatic: bool) -> Result<(i64, String)> {
    let (room, sender, target, root): (i64, String, String, i64) = db
        .query_row(
            "SELECT room,target,sender,root FROM turns JOIN dispatch ON id=turn WHERE id=?",
            [request],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| ERR)?;
    let delivery = insert_turn(db, room, &target, body, Some((&sender, root)), "queued")?;
    db.execute(
        "INSERT INTO responses(request,delivery,automatic) VALUES(?,?,?)",
        params![request, delivery, automatic],
    )
    .map_err(|_| CONFLICT)?;
    Ok((delivery, target))
}

// Never auto-answer a response. A request folded into a busy session shares
// the session's final result unless it received a more specific reply first.
pub(super) fn return_results(db: &Connection, turn: i64, answer: &str) -> Result<Vec<String>> {
    let mut query = db
        .prepare(
            "SELECT turn FROM dispatch WHERE sender IS NOT NULL
        AND (turn=?1 OR (parent=?1 AND state='read'))
        AND state!='notice' AND turn NOT IN (SELECT request FROM responses)
        AND turn NOT IN (SELECT delivery FROM responses)",
        )
        .map_err(|_| ERR)?;
    let ids = query
        .query_map([turn], |r| r.get(0))
        .map_err(|_| ERR)?
        .collect::<rusqlite::Result<Vec<i64>>>()
        .map_err(|_| ERR)?;
    let body = if answer.trim().is_empty() {
        "本轮已结束，未提供结论。"
    } else {
        answer
    };
    ids.into_iter()
        .map(|id| deliver(db, id, body, true).map(|(_, to)| to))
        .collect()
}

impl Channel {
    pub(super) fn reply(&self, db: &Connection, request: i64, body: &str) -> Result<(i64, String)> {
        if body.trim().is_empty() || body.chars().count() > 6000 {
            return Err(BAD);
        }
        let tx = db.unchecked_transaction().map_err(|_| ERR)?;
        let allowed: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM turns JOIN dispatch ON turn=id
            WHERE id=? AND room=? AND target=? AND sender IS NOT NULL
            AND state IN ('running','read') AND id NOT IN (SELECT delivery FROM responses))",
                params![request, self.id, self.member],
                |r| r.get(0),
            )
            .map_err(|_| ERR)?;
        if !allowed {
            return Err(BAD);
        }
        let result = deliver(&tx, request, body, false)?;
        tx.commit().map_err(|_| ERR)?;
        Ok(result)
    }

    // inbox drains unread peer messages. wait also allows re-reading an
    // answer that already arrived via ACP, without scheduling it again.
    pub(super) fn receive(&self, db: &Connection, request: Option<i64>) -> Result<String> {
        let tx = db.unchecked_transaction().map_err(|_| ERR)?;
        let ids = if let Some(id) = request {
            let (reply, failed): (Option<i64>, bool) = tx
                .query_row(
                    "SELECT r.delivery,t.failed OR coalesce(p.failed,0) FROM turns t JOIN dispatch d ON d.turn=t.id
                 LEFT JOIN turns p ON p.id=d.parent
                 LEFT JOIN responses r ON r.request=t.id
                 WHERE t.id=? AND t.room=? AND d.sender=? AND d.state!='notice'
                 AND t.id NOT IN (SELECT delivery FROM responses)",
                    params![id, self.id, self.member],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|_| ERR)?
                .ok_or(BAD)?;
            match reply {
                Some(delivery) => vec![delivery],
                None if failed => return Ok("failed 对方本轮执行失败".into()),
                None => return Ok("pending".into()),
            }
        } else {
            let mut q=tx.prepare("SELECT turn FROM dispatch JOIN turns ON turns.id=turn
                WHERE room=? AND target=? AND sender IS NOT NULL AND state='queued' ORDER BY turn LIMIT 12").map_err(|_|ERR)?;
            q.query_map(params![self.id, self.member], |r| r.get(0))
                .map_err(|_| ERR)?
                .collect::<rusqlite::Result<Vec<i64>>>()
                .map_err(|_| ERR)?
        };
        let mut messages = Vec::new();
        for id in ids {
            messages.push(text(&tx, id)?);
            if tx
                .execute(
                    "UPDATE dispatch SET state='read',parent=? WHERE turn=? AND state='queued'",
                    params![self.turn, id],
                )
                .map_err(|_| ERR)?
                == 1
            {
                tx.execute("UPDATE turns SET reply='' WHERE id=?", [id])
                    .map_err(|_| ERR)?;
            }
        }
        tx.commit().map_err(|_| ERR)?;
        if messages.is_empty() {
            Ok("ok 暂无未读消息".into())
        } else {
            Ok(format!("ok {}", messages.join("\n\n")))
        }
    }
}
