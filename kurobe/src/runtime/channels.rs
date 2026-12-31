use std::sync::{Arc, Mutex};

use crossbeam_channel::{Receiver, Sender, bounded};

use crate::gfx::canvas::Canvas;
use crate::gfx::rgb565::Rgb565Frame;
use crate::runtime::away::AwayReason;
use crate::tx::scheduler::TxConfig;

pub struct LatestSender<T> {
    slot: Arc<Mutex<Option<T>>>,
    wake: Sender<()>,
}

pub struct LatestReceiver<T> {
    slot: Arc<Mutex<Option<T>>>,
    wake: Receiver<()>,
}

pub fn latest_channel<T: Send>() -> (LatestSender<T>, LatestReceiver<T>) {
    let slot = Arc::new(Mutex::new(None));
    let (wake, wake_receiver) = bounded(1);
    (
        LatestSender {
            slot: Arc::clone(&slot),
            wake,
        },
        LatestReceiver {
            slot,
            wake: wake_receiver,
        },
    )
}

impl<T> LatestSender<T> {
    pub fn send(&self, value: T) -> bool {
        let replaced = {
            let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
            slot.replace(value).is_some()
        };
        let _ = self.wake.try_send(());
        replaced
    }
}

impl<T> LatestReceiver<T> {
    pub fn take(&self) -> Option<T> {
        self.slot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }

    pub fn wake(&self) -> &Receiver<()> {
        &self.wake
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrameJob {
    pub frame: Rgb565Frame,
    pub canvas: Option<Canvas>,
    pub critical: bool,
    pub cfg: TxConfig,
}

#[derive(Debug, Clone)]
pub enum IoCommand {
    SetBrightness(u8),
    ScreenOn,
    ScreenOff,
    Clear,
    Reset,
    Invalidate,
    Reconnect,
    AwayShutdown {
        frame: Option<Rgb565Frame>,
        canvas: Option<Canvas>,
        cfg: TxConfig,
        ack: Sender<()>,
    },
    Stop,
}

impl PartialEq for IoCommand {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::SetBrightness(left), Self::SetBrightness(right)) => left == right,
            (Self::ScreenOn, Self::ScreenOn)
            | (Self::ScreenOff, Self::ScreenOff)
            | (Self::Clear, Self::Clear)
            | (Self::Reset, Self::Reset)
            | (Self::Invalidate, Self::Invalidate)
            | (Self::Reconnect, Self::Reconnect)
            | (Self::Stop, Self::Stop) => true,
            (
                Self::AwayShutdown {
                    frame: left_frame,
                    canvas: left_canvas,
                    cfg: left_cfg,
                    ack: left_ack,
                },
                Self::AwayShutdown {
                    frame: right_frame,
                    canvas: right_canvas,
                    cfg: right_cfg,
                    ack: right_ack,
                },
            ) => {
                left_frame == right_frame
                    && left_canvas == right_canvas
                    && left_cfg == right_cfg
                    && left_ack.same_channel(right_ack)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlCommand {
    Brightness(u8),
    Page(String),
    Off,
    On,
    Theme(String),
    Status,
    Snapshot,
}

#[derive(Debug, Clone)]
pub struct ControlRequest {
    pub command: ControlCommand,
    pub reply: Sender<Result<String, String>>,
}

impl PartialEq for ControlRequest {
    fn eq(&self, other: &Self) -> bool {
        self.command == other.command && self.reply.same_channel(&other.reply)
    }
}

#[derive(Debug, Clone)]
pub enum RenderEvent {
    Control(ControlRequest),
    Away(AwayReason),
    AwayEnd,
    Resize(u32, u32),
    Shutdown {
        reason: AwayReason,
        done: Sender<()>,
    },
}

impl PartialEq for RenderEvent {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Control(left), Self::Control(right)) => left == right,
            (Self::Away(left), Self::Away(right)) => left == right,
            (Self::AwayEnd, Self::AwayEnd) => true,
            (Self::Resize(lw, lh), Self::Resize(rw, rh)) => lw == rw && lh == rh,
            (
                Self::Shutdown {
                    reason: left_reason,
                    done: left_done,
                },
                Self::Shutdown {
                    reason: right_reason,
                    done: right_done,
                },
            ) => left_reason == right_reason && left_done.same_channel(right_done),
            _ => false,
        }
    }
}
