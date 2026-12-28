// Presentation order is independent of the per-member context cursor.
use managed_agents_sdk::sessions::Activity;
use rusqlite::{Connection, Result, params};

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "
    CREATE TABLE IF NOT EXISTS chat_events(
        seq INTEGER PRIMARY KEY, room INTEGER NOT NULL, turn INTEGER NOT NULL REFERENCES turns(id),
        answer INTEGER NOT NULL, stamp INTEGER NOT NULL, UNIQUE(turn,answer));
    CREATE INDEX IF NOT EXISTS chat_events_room ON chat_events(room,seq);
    CREATE TRIGGER IF NOT EXISTS chat_sent AFTER INSERT ON turns BEGIN
        INSERT INTO chat_events(room,turn,answer,stamp) VALUES(new.room,new.id,0,new.stamp);
        INSERT INTO chat_events(room,turn,answer,stamp)
        SELECT new.room,new.id,1,new.stamp WHERE new.reply!='' OR new.failed=1;
    END;
    CREATE TRIGGER IF NOT EXISTS chat_answered AFTER UPDATE OF reply,failed ON turns
    WHEN old.reply IS NULL AND old.failed=0 AND (new.reply!='' OR new.failed=1) BEGIN
        INSERT INTO chat_events(room,turn,answer,stamp) VALUES(new.room,new.id,1,unixepoch());
    END;",
    )
}

pub(crate) fn missing(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM turns) AND NOT EXISTS(SELECT 1 FROM chat_events)",
        [],
        |r| r.get(0),
    )
}

// Earlier turns only stored the request time. Use the local activity record
// when available, otherwise the latest report or the original timestamp.
pub(crate) fn restore(db: &mut Connection, activity: Vec<Activity>) -> Result<()> {
    let tx = db.transaction()?;
    tx.execute_batch("CREATE TEMP TABLE reply_times(turn INTEGER PRIMARY KEY,stamp INTEGER);")?;
    for a in activity {
        if let Some(turn) = a
            .request
            .strip_prefix("turn/")
            .and_then(|n| n.parse::<i64>().ok())
        {
            tx.execute(
                "INSERT OR IGNORE INTO reply_times VALUES(?,?)",
                params![turn, a.started.saturating_add(a.elapsed_ms / 1000)],
            )?;
        }
    }
    tx.execute_batch("
    INSERT INTO chat_events(room,turn,answer,stamp)
    SELECT room,id,answer,stamp FROM (
      SELECT room,id,0 AS answer,stamp FROM turns
      UNION ALL
      SELECT t.room,t.id,1,max(t.stamp,coalesce(rt.stamp,(SELECT max(stamp) FROM reports WHERE turn=t.id),t.stamp))
      FROM turns t LEFT JOIN reply_times rt ON rt.turn=t.id WHERE t.reply!='' OR t.failed=1
    ) ORDER BY stamp,id,answer;
    DROP TABLE reply_times;")?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_completion_times_and_skips_empty_receipts() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE turns(id INTEGER PRIMARY KEY,room,message,stamp,reply,failed);
         CREATE TABLE reports(turn,stamp);
         INSERT INTO turns VALUES(1,1,'ask',1,'summary',0),(2,1,'@B',3,'result',0),(3,1,'notice',5,'',0);").unwrap();
        init(&db).unwrap();
        assert!(missing(&db).unwrap());
        let data = [(1, 1, 9000), (2, 3, 4000)].map(|(turn, started, elapsed_ms)| Activity {
            request: format!("turn/{turn}"),
            started,
            elapsed_ms,
            ..Default::default()
        });
        restore(&mut db, data.into()).unwrap();
        assert!(!missing(&db).unwrap());
        let mut st = db
            .prepare("SELECT turn,stamp FROM chat_events ORDER BY seq")
            .unwrap();
        let rows = st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows, [(1, 1), (2, 3), (3, 5), (2, 7), (1, 10)]);
    }
}
