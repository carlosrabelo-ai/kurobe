pub mod away;
pub mod channels;
pub mod control;
pub mod logind;
pub mod schedule;
pub mod state;
pub mod watch;

use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, after, select};

use crate::display::DisplayError;
use crate::gfx::rgb565::Rgb565Frame;
use crate::runtime::channels::{FrameJob, IoCommand, LatestReceiver};
use crate::tx::scheduler::TxConfig;
use crate::tx::transmitter::{TransmitError, TxStats};

pub trait DisplaySession: Send {
    fn try_connect(&mut self) -> bool;
    fn disconnect(&mut self);
    fn is_connected(&self) -> bool;
    fn needs_flood(&self) -> bool;
    fn submit_frame(&mut self, frame: Rgb565Frame, critical: bool);
    fn invalidate(&mut self);
    fn run_cycle(&mut self, cfg: &TxConfig) -> Result<TxStats, TransmitError>;
    fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError>;
    fn screen_on(&mut self) -> Result<(), DisplayError>;
    fn screen_off(&mut self) -> Result<(), DisplayError>;
    fn clear(&mut self) -> Result<(), DisplayError>;
    fn reset(&mut self) -> Result<(), DisplayError>;
}

pub struct IoWorker {
    session: Box<dyn DisplaySession>,
    frames: LatestReceiver<FrameJob>,
    control: Receiver<IoCommand>,
    desired_brightness: u8,
    desired_panel_on: bool,
    connected: bool,
    next_connect_at: Instant,
    reconnect_delay: Duration,
}

impl IoWorker {
    pub fn new(
        session: Box<dyn DisplaySession>,
        frames: LatestReceiver<FrameJob>,
        control: Receiver<IoCommand>,
        initial_brightness: u8,
    ) -> Self {
        Self {
            session,
            frames,
            control,
            desired_brightness: initial_brightness,
            desired_panel_on: true,
            connected: false,
            next_connect_at: Instant::now(),
            reconnect_delay: Duration::from_secs(1),
        }
    }

    fn mark_link_lost(&mut self) {
        if self.connected || self.session.is_connected() {
            self.session.disconnect();
        }
        self.connected = false;
        eprintln!("kurobe: display link lost; reconnecting");
        self.next_connect_at = Instant::now() + self.reconnect_delay;
    }

    fn try_connect_and_apply(&mut self, now: Instant) {
        if !self.session.try_connect() {
            self.next_connect_at = now + self.reconnect_delay;
            return;
        }
        self.connected = true;
        let mut ok = self.session.set_brightness(self.desired_brightness).is_ok();
        if ok {
            let result = if self.desired_panel_on {
                self.session.screen_on()
            } else {
                self.session.screen_off()
            };
            ok = result.is_ok();
        }
        if !ok {
            self.mark_link_lost();
        }
    }

    fn handle_command(&mut self, command: IoCommand) -> bool {
        match command {
            IoCommand::SetBrightness(percent) => {
                self.desired_brightness = percent;
                if self.connected && self.session.set_brightness(percent).is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::ScreenOn => {
                self.desired_panel_on = true;
                if self.connected && self.session.screen_on().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::ScreenOff => {
                self.desired_panel_on = false;
                if self.connected && self.session.screen_off().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::Clear => {
                if self.connected && self.session.clear().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::Reset => {
                if self.connected && self.session.reset().is_err() {
                    self.mark_link_lost();
                }
            }
            IoCommand::Invalidate => {
                if self.connected {
                    self.session.invalidate();
                }
            }
            IoCommand::Reconnect => {
                self.session.disconnect();
                self.connected = false;
                self.next_connect_at = Instant::now();
            }
            IoCommand::AwayShutdown { frame, cfg, ack } => {
                if self.connected
                    && let Some(frame) = frame
                {
                    self.session.submit_frame(frame, true);
                    match self.session.run_cycle(&cfg) {
                        Ok(_) => {}
                        Err(TransmitError::Display(_)) => self.mark_link_lost(),
                        Err(TransmitError::Diff(error)) => {
                            eprintln!("kurobe: render: {error}");
                        }
                    }
                }
                let _ = ack.send(());
            }
            IoCommand::Stop => return false,
        }
        true
    }

    pub fn run(mut self) {
        loop {
            let now = Instant::now();
            if !self.connected && now >= self.next_connect_at {
                self.try_connect_and_apply(now);
            }
            let frames_wake = self.frames.wake();
            select! {
                recv(self.control) -> message => match message {
                    Ok(command) => {
                        if !self.handle_command(command) {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                recv(frames_wake) -> _ => {
                    if let Some(job) = self.frames.take()
                        && self.connected
                    {
                        self.session.submit_frame(job.frame, job.critical);
                        match self.session.run_cycle(&job.cfg) {
                            Ok(_) => {}
                            Err(TransmitError::Display(_)) => self.mark_link_lost(),
                            Err(TransmitError::Diff(error)) => {
                                eprintln!("kurobe: render: {error}");
                            }
                        }
                    }
                },
                recv(after(Duration::from_millis(100))) -> _ => {}
            }
        }
    }
}
