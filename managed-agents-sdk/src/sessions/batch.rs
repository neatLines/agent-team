use super::*;
use std::collections::{HashSet, VecDeque};
use tokio::{
    sync::watch,
    task::{JoinHandle, JoinSet},
};

type Results = Vec<SdkResult<MessageResult>>;

/// Bound concurrent executions across sessions. Inputs for one session stay ordered.
pub struct Batch {
    client: Client,
    tasks: Vec<(Session, Message)>,
    concurrency: usize,
}
/// A cloneable cancellation signal, usable even while another task waits for results.
#[derive(Clone)]
pub struct BatchCancel(watch::Sender<bool>);
impl BatchCancel {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
}
pub struct BatchHandle {
    cancel: watch::Sender<bool>,
    worker: JoinHandle<SdkResult<Results>>,
}

impl Client {
    pub fn batch(&self, tasks: impl IntoIterator<Item = (Session, Message)>) -> Batch {
        Batch {
            client: self.clone(),
            tasks: tasks.into_iter().collect(),
            concurrency: 1,
        }
    }
}

impl Batch {
    pub fn concurrency(mut self, n: usize) -> Self {
        self.concurrency = n;
        self
    }

    pub fn start(self) -> SdkResult<BatchHandle> {
        if self.concurrency == 0
            || self
                .tasks
                .iter()
                .any(|(s, _)| !Arc::ptr_eq(&s.client.db, &self.client.db))
        {
            return Err(Error::Invalid);
        }
        let rt = tokio::runtime::Handle::try_current().map_err(|_| Error::Unavailable)?;
        let (cancel, rx) = watch::channel(false);
        let keepalive = cancel.clone();
        let worker = rt.spawn(async move {
            let _keepalive = keepalive;
            self.drive(rx).await
        });
        Ok(BatchHandle { cancel, worker })
    }
    pub async fn run(self) -> SdkResult<Results> {
        self.start()?.wait().await
    }

    async fn drive(self, stop: watch::Receiver<bool>) -> SdkResult<Results> {
        let mut results: Results = (0..self.tasks.len())
            .map(|_| Err(Error::Cancelled))
            .collect();
        let mut queue: VecDeque<_> = self.tasks.into_iter().enumerate().collect();
        let mut sessions = HashSet::new();
        let mut active = JoinSet::new();
        loop {
            while active.len() < self.concurrency && !*stop.borrow() {
                let Some(index) = queue
                    .iter()
                    .position(|(_, (s, _))| !sessions.contains(&s.id))
                else {
                    break;
                };
                let (i, (session, message)) = queue.remove(index).ok_or(ERR)?;
                sessions.insert(session.id);
                let cancel = stop.clone();
                active.spawn(async move {
                    let value = execute(&session, &message, cancel).await;
                    (i, session.id, value)
                });
            }
            let Some(item) = active.join_next().await else {
                break;
            };
            let (i, sid, result) = item.map_err(|_| ERR)?;
            sessions.remove(&sid);
            results[i] = result;
        }
        Ok(results)
    }
}

async fn execute(
    s: &Session,
    m: &Message,
    mut stop: watch::Receiver<bool>,
) -> SdkResult<MessageResult> {
    if *stop.borrow() {
        return Err(Error::Cancelled);
    }
    let (_, worker) = runtime::start(s.client.db.clone(), s.id, &s.input(m)?, Box::new(|_| None))?;
    let run = s.get_run(&m.request_id)?;
    // A matching request already admitted outside this batch belongs to its original caller.
    let Some(mut job) = worker else {
        return tokio::select! { r=run.wait()=>r, _=stop.changed()=>Err(Error::Cancelled) };
    };
    tokio::select! {
        result=&mut job=>result.map_err(|_|ERR)?,
        _=stop.changed()=>{
            let _=run.cancel().await;
            job.await.map_err(|_|ERR)?
        }
    }
}
impl BatchHandle {
    pub fn cancellation(&self) -> BatchCancel {
        BatchCancel(self.cancel.clone())
    }
    pub fn cancel(&self) {
        self.cancellation().cancel();
    }
    pub async fn wait(self) -> SdkResult<Results> {
        self.worker.await.map_err(|_| ERR)?
    }
}
