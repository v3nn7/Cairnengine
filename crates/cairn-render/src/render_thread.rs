//! Dedicated background render thread with a command queue, graceful shutdown,
//! and atomic completed-frame tracking.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

/// Commands enqueued onto the background [`RenderThread`].
pub enum RenderCommand {
    /// Marks the start of a new frame.
    BeginFrame { frame_index: u64 },
    /// Updates the swapchain / viewport dimensions.
    Resize { width: u32, height: u32 },
    /// Updates the clear color in linear RGBA.
    SetClearColor { rgba: [f32; 4] },
    /// Executes an arbitrary task on the render thread.
    Custom(Box<dyn FnOnce() + Send + 'static>),
    /// Synchronizes the caller with the render thread once all prior commands complete.
    Sync(Sender<()>),
    /// Marks the end of a frame and increments the completed frame counter.
    EndFrame { frame_index: u64 },
    /// Requests graceful shutdown after processing all previously queued commands.
    Shutdown,
}

impl fmt::Debug for RenderCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BeginFrame { frame_index } => f
                .debug_struct("BeginFrame")
                .field("frame_index", frame_index)
                .finish(),
            Self::Resize { width, height } => f
                .debug_struct("Resize")
                .field("width", width)
                .field("height", height)
                .finish(),
            Self::SetClearColor { rgba } => {
                f.debug_struct("SetClearColor").field("rgba", rgba).finish()
            }
            Self::Custom(_) => f.write_str("Custom(<fn>)"),
            Self::Sync(_) => f.write_str("Sync(<sender>)"),
            Self::EndFrame { frame_index } => f
                .debug_struct("EndFrame")
                .field("frame_index", frame_index)
                .finish(),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// Errors returned by [`RenderThread`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderThreadError {
    /// The background render thread has already stopped or disconnected.
    Disconnected,
    /// The background render thread panicked while joining.
    ThreadPanicked,
}

impl fmt::Display for RenderThreadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disconnected => f.write_str("render thread is not running"),
            Self::ThreadPanicked => f.write_str("render thread panicked"),
        }
    }
}

impl std::error::Error for RenderThreadError {}

/// Background `std::thread` that drains a FIFO [`RenderCommand`] queue.
pub struct RenderThread {
    sender: Option<Sender<RenderCommand>>,
    handle: Option<JoinHandle<()>>,
    completed_frames: Arc<AtomicU64>,
    commands_processed: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
}

impl RenderThread {
    /// Spawns a render thread with a default no-op command handler.
    pub fn spawn() -> io::Result<Self> {
        Self::with_handler("cairn-render-thread", |_| {})
    }

    /// Spawns a named render thread that invokes `handler` for non-control commands
    /// (`BeginFrame`, `Resize`, `SetClearColor`, `EndFrame`).
    ///
    /// `Custom` closures are executed directly on the render thread, `Sync` notifies
    /// the caller, `EndFrame` increments [`Self::completed_frames`], and `Shutdown`
    /// exits the worker loop after draining earlier commands.
    pub fn with_handler<F>(name: impl Into<String>, mut handler: F) -> io::Result<Self>
    where
        F: FnMut(&RenderCommand) + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel::<RenderCommand>();
        let completed_frames = Arc::new(AtomicU64::new(0));
        let commands_processed = Arc::new(AtomicU64::new(0));
        let running = Arc::new(AtomicBool::new(true));

        let worker_completed = Arc::clone(&completed_frames);
        let worker_processed = Arc::clone(&commands_processed);
        let worker_running = Arc::clone(&running);

        let handle = thread::Builder::new().name(name.into()).spawn(move || {
            while let Ok(cmd) = receiver.recv() {
                worker_processed.fetch_add(1, Ordering::Release);
                match cmd {
                    RenderCommand::Shutdown => {
                        break;
                    }
                    RenderCommand::Custom(task) => {
                        task();
                    }
                    RenderCommand::Sync(ack) => {
                        let _ = ack.send(());
                    }
                    RenderCommand::EndFrame { .. } => {
                        handler(&cmd);
                        worker_completed.fetch_add(1, Ordering::Release);
                    }
                    other => {
                        handler(&other);
                    }
                }
            }
            worker_running.store(false, Ordering::Release);
        })?;

        Ok(Self {
            sender: Some(sender),
            handle: Some(handle),
            completed_frames,
            commands_processed,
            running,
        })
    }

    /// Enqueues a single [`RenderCommand`] for execution on the render thread.
    pub fn send(&self, cmd: RenderCommand) -> Result<(), RenderThreadError> {
        let sender = self
            .sender
            .as_ref()
            .ok_or(RenderThreadError::Disconnected)?;
        sender
            .send(cmd)
            .map_err(|_| RenderThreadError::Disconnected)
    }

    /// Convenience helper that enqueues `BeginFrame` followed by `EndFrame`.
    pub fn submit_frame(&self, frame_index: u64) -> Result<(), RenderThreadError> {
        self.send(RenderCommand::BeginFrame { frame_index })?;
        self.send(RenderCommand::EndFrame { frame_index })
    }

    /// Blocks until the render thread has processed all commands queued before this call.
    pub fn flush(&self) -> Result<(), RenderThreadError> {
        let (tx, rx) = mpsc::channel();
        self.send(RenderCommand::Sync(tx))?;
        rx.recv().map_err(|_| RenderThreadError::Disconnected)
    }

    /// Returns the total number of completed `EndFrame` commands.
    pub fn completed_frames(&self) -> u64 {
        self.completed_frames.load(Ordering::Acquire)
    }

    /// Returns the total number of commands dequeued and processed (including `Sync`/`Shutdown`).
    pub fn commands_processed(&self) -> u64 {
        self.commands_processed.load(Ordering::Acquire)
    }

    /// Returns `true` while the background thread has not shut down.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Requests graceful shutdown, drains all previously queued commands, and joins the thread.
    ///
    /// Calling `shutdown` more than once is a no-op returning `Ok(())`.
    pub fn shutdown(&mut self) -> Result<(), RenderThreadError> {
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(RenderCommand::Shutdown);
        }
        if let Some(handle) = self.handle.take() {
            handle
                .join()
                .map_err(|_| RenderThreadError::ThreadPanicked)?;
        }
        Ok(())
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn submits_frames_and_counts_completed() {
        let mut rt = RenderThread::spawn().expect("spawn render thread");
        assert!(rt.is_running());

        for i in 0..5 {
            rt.submit_frame(i).expect("submit frame");
        }
        rt.flush().expect("flush");

        assert_eq!(rt.completed_frames(), 5);
        // 5 * (BeginFrame + EndFrame) + 1 Sync = 11
        assert_eq!(rt.commands_processed(), 11);

        rt.shutdown().expect("shutdown");
        assert!(!rt.is_running());
    }

    #[test]
    fn custom_commands_run_on_background_thread_in_fifo_order() {
        let caller_id = thread::current().id();
        let order = Arc::new(Mutex::new(Vec::new()));
        let seen_thread_id = Arc::new(Mutex::new(None));

        let rt = RenderThread::spawn().expect("spawn render thread");

        for i in 0..4u32 {
            let order = Arc::clone(&order);
            let seen_thread_id = Arc::clone(&seen_thread_id);
            rt.send(RenderCommand::Custom(Box::new(move || {
                *seen_thread_id.lock().unwrap() = Some(thread::current().id());
                order.lock().unwrap().push(i);
            })))
            .expect("send custom command");
        }

        rt.flush().expect("flush");

        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3]);
        assert_ne!(*seen_thread_id.lock().unwrap(), Some(caller_id));
    }

    #[test]
    fn handler_receives_state_and_frame_commands() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let worker_log = Arc::clone(&log);

        let mut rt = RenderThread::with_handler("test-render", move |cmd| {
            worker_log.lock().unwrap().push(format!("{cmd:?}"));
        })
        .expect("spawn render thread");

        rt.send(RenderCommand::Resize {
            width: 1280,
            height: 720,
        })
        .unwrap();
        rt.send(RenderCommand::SetClearColor {
            rgba: [0.1, 0.2, 0.3, 1.0],
        })
        .unwrap();
        rt.submit_frame(42).unwrap();
        rt.shutdown().unwrap();

        let entries = log.lock().unwrap().clone();
        assert_eq!(
            entries,
            vec![
                "Resize { width: 1280, height: 720 }",
                "SetClearColor { rgba: [0.1, 0.2, 0.3, 1.0] }",
                "BeginFrame { frame_index: 42 }",
                "EndFrame { frame_index: 42 }",
            ]
        );
        assert_eq!(rt.completed_frames(), 1);
    }

    #[test]
    fn shutdown_drains_queue_is_idempotent_and_rejects_new_commands() {
        let mut rt = RenderThread::spawn().expect("spawn render thread");

        for i in 0..10 {
            rt.send(RenderCommand::EndFrame { frame_index: i }).unwrap();
        }
        rt.shutdown().expect("first shutdown");
        rt.shutdown().expect("second shutdown is no-op");

        assert!(!rt.is_running());
        assert_eq!(rt.completed_frames(), 10);
        assert_eq!(
            rt.send(RenderCommand::EndFrame { frame_index: 10 }),
            Err(RenderThreadError::Disconnected)
        );
        assert_eq!(rt.flush(), Err(RenderThreadError::Disconnected));
    }

    #[test]
    fn drop_shuts_down_gracefully() {
        let executed = Arc::new(AtomicBool::new(false));
        let worker_executed = Arc::clone(&executed);

        {
            let rt = RenderThread::spawn().expect("spawn render thread");
            rt.send(RenderCommand::Custom(Box::new(move || {
                worker_executed.store(true, Ordering::Release);
            })))
            .unwrap();
        }

        assert!(executed.load(Ordering::Acquire));
    }
}
