//! Event abstraction and event loop for the TUI.
//!
//! This module provides a unified event stream for keyboard, mouse, and tick events.

use crossterm::event::{self, Event as CrosstermEvent};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Application-level event abstraction.
#[derive(Debug, Clone)]
pub enum Event {
    /// Terminal input event (keyboard, mouse, etc.)
    Input(CrosstermEvent),
    /// Periodic tick event for UI updates.
    Tick,
}

/// Event handler with a background thread for polling events.
pub struct Events {
    rx: mpsc::Receiver<Event>,
    _tx: mpsc::Sender<Event>, // Keep sender alive for lifetime management
}

impl Events {
    /// Spawns the event handler thread.
    ///
    /// # Arguments
    /// * `tick_rate` - Duration between tick events.
    pub fn new(tick_rate: Duration) -> Self {
        let (tx, rx) = mpsc::channel();
        let event_tx = tx.clone();

        thread::spawn(move || {
            let mut last_tick = Instant::now();
            loop {
                // Poll for input events with timeout for tick
                let timeout = tick_rate
                    .checked_sub(last_tick.elapsed())
                    .unwrap_or_else(|| Duration::from_secs(0));

                if event::poll(timeout).unwrap_or(false) {
                    if let Ok(evt) = event::read() {
                        if event_tx.send(Event::Input(evt)).is_err() {
                            break;
                        }
                    }
                }

                if last_tick.elapsed() >= tick_rate {
                    if event_tx.send(Event::Tick).is_err() {
                        break;
                    }
                    last_tick = Instant::now();
                }
            }
        });

        Self { rx, _tx: tx }
    }

    /// Blocks until the next event is available.
    pub fn next(&self) -> Result<Event, mpsc::RecvError> {
        self.rx.recv()
    }
}
