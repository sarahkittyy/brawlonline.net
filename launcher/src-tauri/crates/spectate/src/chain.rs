//! A chain of promises (`queue = queue.then(job).catch(log)`): jobs run one at a time, in the order
//! they were added, each to its end before the next starts. Not a file of the TypeScript: both the
//! watch's writes (spectate_client.ts `enqueue`) and the chat file's (spectator_chat.ts `changed`)
//! are such chains.

use futures::future::BoxFuture;
use std::future::Future;
use std::sync::Mutex;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot, watch};

type Job = BoxFuture<'static, ()>;

/// The runtime the module's own tasks run on: the caller's, or for a call from a thread that has
/// none (a settings listener may call `refresh` from one) the one a call was last made on.
fn runtime() -> Option<Handle> {
    static LAST: Mutex<Option<Handle>> = Mutex::new(None);
    match Handle::try_current() {
        Ok(handle) => {
            *LAST.lock().unwrap() = Some(handle.clone());
            Some(handle)
        }
        Err(_) => LAST.lock().unwrap().clone(),
    }
}

/// Notes the runtime of the caller, for later calls from outside it.
pub fn remember_runtime() {
    let _ = runtime();
}

/// `void promise`: runs on its own, nobody waits for it. Dropped when there is no runtime yet.
pub fn detach(work: impl Future<Output = ()> + Send + 'static) {
    if let Some(runtime) = runtime() {
        runtime.spawn(work);
    }
}

pub struct Chain {
    tx: mpsc::UnboundedSender<Job>,
    /// The jobs' other end, until the task that runs them has started.
    rx: Mutex<Option<mpsc::UnboundedReceiver<Job>>>,
    /// How many hold it back now.
    held: watch::Sender<usize>,
}

impl Default for Chain {
    fn default() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Chain { tx, rx: Mutex::new(Some(rx)), held: watch::Sender::new(0) }
    }
}

/// What waits for the disk waits here too while a stretch of JavaScript runs: in Node an I/O
/// completion is seen only once the microtasks queued before it have all run, so a promise chain
/// that waits for the disk cannot overtake what the code it raced with did without waiting.
pub struct Gate(watch::Sender<usize>);

impl Default for Gate {
    fn default() -> Self {
        Gate(watch::Sender::new(0))
    }
}

impl Gate {
    /// Closed until what this gives is dropped.
    pub fn hold(&self) -> Hold {
        self.0.send_modify(|held| *held += 1);
        Hold(self.0.clone())
    }

    /// Done when nothing holds the gate.
    pub async fn passed(&self) {
        let _ = self.0.subscribe().wait_for(|held| *held == 0).await;
    }
}

/// While this lives, the chain starts no job (one that runs goes on), or the gate stays closed.
pub struct Hold(watch::Sender<usize>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.send_modify(|held| *held -= 1);
    }
}

impl Chain {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a job to the end.
    pub fn then(&self, job: impl Future<Output = ()> + Send + 'static) {
        let _ = self.tx.send(Box::pin(job));
        let mut waiting = self.rx.lock().unwrap();
        if waiting.is_some() {
            if let Some(runtime) = runtime() {
                let mut rx = waiting.take().expect("checked");
                let mut held = self.held.subscribe();
                runtime.spawn(async move {
                    // Ends when the chain's owner is gone and its jobs are done.
                    while let Some(job) = rx.recv().await {
                        let _ = held.wait_for(|held| *held == 0).await;
                        job.await;
                    }
                });
            }
        }
    }

    /// No job starts until what this gives is dropped: what the caller does meanwhile comes before the
    /// jobs it added, as the rest of a stretch of JavaScript comes before the promises' turns.
    pub fn hold(&self) -> Hold {
        self.held.send_modify(|held| *held += 1);
        Hold(self.held.clone())
    }

    /// Done when every job added so far is done (the chain's promise, as it is now).
    pub fn settled(&self) -> impl Future<Output = ()> + Send + 'static {
        let (tx, rx) = oneshot::channel::<()>();
        self.then(async move {
            let _ = tx.send(());
        });
        async move {
            let _ = rx.await;
        }
    }
}
