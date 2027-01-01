use super::*;
use std::time::Duration;
use tokio::sync::mpsc;

/// A handle to one accepted input. Dropping it does not cancel the execution.
#[derive(Clone, Debug)]
pub struct Run {
    session: Session,
    request: String,
}

impl Session {
    pub async fn run(&self, message: &Message) -> SdkResult<Run> {
        self.submit(message).await?;
        self.get_run(&message.request_id)
    }

    /// Reattach without admitting or replaying a message.
    pub fn get_run(&self, request: &str) -> SdkResult<Run> {
        self.input_id(request)?;
        Ok(Run {
            session: self.clone(),
            request: request.to_owned(),
        })
    }
}

impl Client {
    pub fn get_run(&self, receipt: &Receipt) -> SdkResult<Run> {
        self.get_session(receipt.session_id)?
            .get_run(&receipt.request_id)
    }
}

impl Run {
    pub fn receipt(&self) -> Receipt {
        Receipt {
            session_id: self.session.id,
            request_id: self.request.clone(),
        }
    }
    pub fn status(&self) -> SdkResult<Activity> {
        self.session.status(&self.request)
    }
    pub fn result(&self) -> SdkResult<MessageResult> {
        self.session.result(&self.request)
    }
    pub async fn pause(&self) -> SdkResult<()> {
        self.session.pause(&self.request).await
    }
    pub async fn resume(&self) -> SdkResult<()> {
        self.session.resume(&self.request).await
    }
    pub async fn cancel(&self) -> SdkResult<()> {
        self.session.interrupt(&self.request).await
    }

    /// Wait for a persisted terminal result. A cancelled wait leaves the run intact.
    pub async fn wait(&self) -> SdkResult<MessageResult> {
        loop {
            match self.result() {
                Err(Error::Conflict) => tokio::time::sleep(Duration::from_millis(150)).await,
                value => return value,
            }
        }
    }

    /// None means the caller's wait expired. A run timeout is Err(Error::TimedOut).
    pub async fn wait_timeout(&self, timeout: Duration) -> SdkResult<Option<MessageResult>> {
        match tokio::time::timeout(timeout, self.wait()).await {
            Ok(value) => value.map(Some),
            Err(_) => Ok(None),
        }
    }

    pub fn events(&self) -> SdkResult<mpsc::Receiver<SdkResult<Event>>> {
        self.events_after(None)
    }

    /// Replay only this input, then follow it through its terminal event.
    pub fn events_after(
        &self,
        mut cursor: Option<i64>,
    ) -> SdkResult<mpsc::Receiver<SdkResult<Event>>> {
        self.session.input_id(&self.request)?;
        let handle = tokio::runtime::Handle::try_current().map_err(|_| Error::Unavailable)?;
        let (tx, rx) = mpsc::channel(32);
        let run = self.clone();
        handle.spawn(async move {
            loop {
                let page = match run.session.event_page(cursor, Some(&run.request)) {
                    Ok(events) => events,
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                };
                if page.is_empty() {
                    // A terminal write can race the first empty page. Check again after seeing it.
                    if !matches!(run.result(), Err(Error::Conflict)) {
                        match run.session.event_page(cursor, Some(&run.request)) {
                            Ok(p) if !p.is_empty() => continue,
                            Err(e) => {
                                let _ = tx.send(Err(e)).await;
                            }
                            _ => {}
                        }
                        return;
                    }
                    tokio::select! {
                        _=tx.closed()=>return,
                        _=tokio::time::sleep(Duration::from_millis(150))=>{}
                    }
                }
                for event in page {
                    cursor = Some(event.id);
                    let done = matches!(
                        event.kind,
                        EventKind::Completed
                            | EventKind::Cancelled
                            | EventKind::Failed
                            | EventKind::Unknown
                            | EventKind::TimedOut
                    );
                    if tx.send(Ok(event)).await.is_err() || done {
                        return;
                    }
                }
            }
        });
        Ok(rx)
    }
}
