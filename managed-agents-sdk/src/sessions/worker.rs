use super::*;
use std::time::Duration;
use tokio::task::JoinSet;

/// Independent owner of durable jobs. Run in a separate supervised process.
/// The application's Client retains exclusive ownership of all inline work.
pub struct RunWorker {
    pub(super) db: Db,
}

impl Session {
    /// Persist a new input without launching a thread in the application.
    pub async fn enqueue(&self, message: &Message) -> SdkResult<Run> {
        if self.client.db._owner.is_none() {
            return Err(Error::Unsupported);
        }
        runtime::admit_mode(&self.client.db, self.id, &self.input(message)?, true)?;
        self.get_run(&message.request_id)
    }
}

impl Client {
    /// Discover unfinished durable inputs, including paused and cancelling jobs.
    pub fn pending_runs(&self) -> SdkResult<Vec<Receipt>> {
        let db = self.db.lock().map_err(|_| ERR)?;
        let mut stmt = db
            .prepare(
                "SELECT r.sid,r.request FROM durable_jobs d
            JOIN runs r ON r.id=d.run JOIN message_results p ON p.run=d.run
            WHERE p.state IN ('pending','cancelling') ORDER BY d.run",
            )
            .map_err(|_| ERR)?;
        stmt.query_map([], |r| {
            Ok(Receipt {
                session_id: r.get(0)?,
                request_id: r.get(1)?,
            })
        })
        .map_err(|_| ERR)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| ERR)
    }
}

impl RunWorker {
    pub fn open(path: impl AsRef<Path>, runtime: RuntimeConfig) -> std::io::Result<Self> {
        if runtime.timeout_seconds == Some(0) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let path = path.as_ref();
        let lock = File::options()
            .create(true)
            .append(true)
            .open(path.with_added_extension("worker.lock"))?;
        lock.try_lock().map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "another worker owns this queue",
            )
        })?;
        let mut conn = Connection::open(path).map_err(std::io::Error::other)?;
        init(&mut conn, true).map_err(std::io::Error::other)?;
        Ok(Self {
            db: Arc::new(Database {
                runtime,
                conn: Mutex::new(conn),
                _owner: Some(lock),
            }),
        })
    }

    /// Process at most one input. A failed agent turn is a persisted result, not a worker failure.
    pub async fn run_once(&self) -> SdkResult<bool> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || process(&db))
            .await
            .map_err(|_| ERR)?
    }

    async fn poll(self) -> SdkResult<()> {
        loop {
            if !self.run_once().await? {
                tokio::time::sleep(Duration::from_millis(350)).await;
            }
        }
    }

    /// Run until the hosting service shuts down. Only the worker's own concurrency is limited.
    pub async fn serve(self, concurrency: usize) -> SdkResult<()> {
        if concurrency == 0 {
            return Err(Error::Invalid);
        }
        let mut workers = JoinSet::new();
        for _ in 0..concurrency {
            let worker = Self {
                db: self.db.clone(),
            };
            workers.spawn(worker.poll());
        }
        workers.join_next().await.ok_or(ERR)?.map_err(|_| ERR)?
    }
}

fn process(db: &Db) -> SdkResult<bool> {
    let Some(job) = runtime::claim(db)? else {
        return Ok(false);
    };
    match job.perform(db, Box::new(|_| None)) {
        Err(Error::Internal) => Err(ERR),
        _ => Ok(true),
    }
}
