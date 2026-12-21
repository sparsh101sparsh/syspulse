use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossterm::event::{self, Event, KeyEvent, KeyEventKind};

use crate::collectors::{SystemCollector, SystemSnapshot};
use crate::errors::{CollectorError, ProcessActionError, TerminalError};

/// Commands sent from the UI thread to the background collector worker.
#[derive(Debug)]
pub enum CollectorCommand {
    RefreshNow,
    UpdateInterval(Duration),
    TerminateProcess { pid: u32 },
    Shutdown,
}

/// Messages emitted from the background collector worker to the UI thread.
#[derive(Debug)]
pub enum CollectorEvent {
    Snapshot(Box<SystemSnapshot>),
    ProcessTerminated {
        pid: u32,
        result: Result<(), ProcessActionError>,
    },
}

/// Manages the lifecycle of the non-blocking background metrics collector thread.
pub struct CollectorHandle {
    cmd_tx: Sender<CollectorCommand>,
    event_rx: Receiver<CollectorEvent>,
    worker: Option<JoinHandle<()>>,
}

impl CollectorHandle {
    /// Starts the background collector thread.
    /// Sends an immediate initial snapshot, waits `MINIMUM_CPU_UPDATE_INTERVAL` for the first
    /// valid CPU delta, and continues sampling periodically without blocking UI input.
    pub fn spawn(
        refresh_interval: Duration,
        max_processes: usize,
    ) -> Result<Self, CollectorError> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<CollectorCommand>();
        let (event_tx, event_rx) = mpsc::channel::<CollectorEvent>();

        let worker = thread::Builder::new()
            .name("syspulse-collector".to_string())
            .spawn(move || {
                let mut collector = SystemCollector::new();
                // Emit an immediate structural snapshot (host, memory, disks, process list),
                // then complete the CPU warmup interval for accurate CPU & network rates.
                let initial = collector.collect_snapshot(max_processes);
                if event_tx.send(CollectorEvent::Snapshot(Box::new(initial))).is_err() {
                    return;
                }

                collector.ensure_warmup();
                let warmed = collector.collect_snapshot(max_processes);
                if event_tx.send(CollectorEvent::Snapshot(Box::new(warmed))).is_err() {
                    return;
                }

                let mut interval = refresh_interval;

                loop {
                    match cmd_rx.recv_timeout(interval) {
                        Ok(CollectorCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                            break;
                        }
                        Ok(CollectorCommand::RefreshNow) => {
                            let snap = collector.collect_snapshot(max_processes);
                            if event_tx.send(CollectorEvent::Snapshot(Box::new(snap))).is_err() {
                                break;
                            }
                        }
                        Ok(CollectorCommand::UpdateInterval(new_interval)) => {
                            interval = new_interval;
                        }
                        Ok(CollectorCommand::TerminateProcess { pid }) => {
                            let result = collector.terminate_process(pid);
                            if event_tx
                                .send(CollectorEvent::ProcessTerminated { pid, result })
                                .is_err()
                            {
                                break;
                            }
                            let snap = collector.collect_snapshot(max_processes);
                            if event_tx.send(CollectorEvent::Snapshot(Box::new(snap))).is_err() {
                                break;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            let snap = collector.collect_snapshot(max_processes);
                            if event_tx.send(CollectorEvent::Snapshot(Box::new(snap))).is_err() {
                                break;
                            }
                        }
                    }
                }
            })?;

        Ok(Self {
            cmd_tx,
            event_rx,
            worker: Some(worker),
        })
    }

    pub fn request_refresh(&self) {
        let _ = self.cmd_tx.send(CollectorCommand::RefreshNow);
    }

    pub fn request_terminate(&self, pid: u32) {
        let _ = self.cmd_tx.send(CollectorCommand::TerminateProcess { pid });
    }

    pub fn set_interval(&self, interval: Duration) {
        let _ = self.cmd_tx.send(CollectorCommand::UpdateInterval(interval));
    }

    /// Non-blocking drain of all pending messages from the collector thread.
    pub fn drain_events(&self) -> Vec<CollectorEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

impl Drop for CollectorHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(CollectorCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Polls for terminal keyboard or resize events up to `timeout`.
pub fn poll_input_event(timeout: Duration) -> Result<Option<TerminalInput>, TerminalError> {
    let available = event::poll(timeout).map_err(TerminalError::EventPoll)?;
    if !available {
        return Ok(None);
    }

    match event::read().map_err(TerminalError::EventPoll)? {
        Event::Key(key) if key.kind == KeyEventKind::Press => Ok(Some(TerminalInput::Key(key))),
        Event::Resize(_, _) => Ok(Some(TerminalInput::Resize)),
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, Copy)]
pub enum TerminalInput {
    Key(KeyEvent),
    Resize,
}
