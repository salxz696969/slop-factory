//! The server that runs inside this program, when no other one was named.

use std::path::PathBuf;
use std::sync::mpsc;
use tokio::sync::oneshot;

pub struct Inside {
    /// The pairing link once the server listens, or why it could not start.
    pub news: mpsc::Receiver<Result<String, String>>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Inside {
    pub fn start(data_dir: PathBuf, port: u16, wake: impl Fn() + Send + 'static) -> Self {
        let (tell, news) = mpsc::channel();
        let (stop, stopped) = oneshot::channel::<()>();
        let run = move || {
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
            let outcome = match runtime {
                Ok(runtime) => {
                    let ready = tell.clone();
                    let up = |link| {
                        let _ = ready.send(Ok(link));
                        wake();
                    };
                    let end = async move {
                        let _ = stopped.await;
                    };
                    let served = runtime.block_on(slop_factory_server::run_inside(&data_dir, port, up, end));
                    served.map_err(|error| error.to_string())
                }
                Err(error) => Err(error.to_string()),
            };
            if let Err(problem) = outcome {
                let _ = tell.send(Err(problem));
                wake();
            }
        };
        let thread = std::thread::Builder::new().name("server".into()).spawn(run).ok();
        Inside { news, stop: Some(stop), thread }
    }
}

impl Drop for Inside {
    /// Agents and terminals end with the server, so the program waits until it is done.
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
