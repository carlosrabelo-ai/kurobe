use std::fmt::{self, Formatter};

use crate::display::transport::SerialTransport;
use crate::display::{Display, DisplayError};
use crate::gfx::diff::DiffError;
use crate::gfx::rgb565::Rgb565Frame;
use crate::tx::scheduler::{
    HEADER_BYTES, SchedulerState, TxConfig, apply_sent_block, latency_estimate, plan_cycle,
};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TxStats {
    pub budget: usize,
    pub sent_wire_bytes: usize,
    pub pending_bytes: usize,
    pub coalesced: u64,
    pub critical: u64,
    pub cycles: u64,
    pub band_skipped: u64,
    pub used_ratio: Option<f64>,
    pub latency_s: f64,
    pub rects: u32,
    pub payload_bytes: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransmitError {
    Diff(DiffError),
    Display(DisplayError),
}

impl fmt::Display for TransmitError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Diff(error) => write!(f, "{error}"),
            Self::Display(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for TransmitError {}

pub struct Transmitter<T: SerialTransport> {
    display: Display<T>,
    state: SchedulerState,
    sent: Option<Rgb565Frame>,
    desired: Option<Rgb565Frame>,
    desired_critical: bool,
}

impl<T: SerialTransport> Transmitter<T> {
    pub fn connect(mut display: Display<T>, brightness_percent: u8) -> Result<Self, DisplayError> {
        display.connect(brightness_percent)?;
        Ok(Self {
            display,
            state: SchedulerState::new(0),
            sent: None,
            desired: None,
            desired_critical: false,
        })
    }

    pub fn is_connected(&self) -> bool {
        self.display.connected()
    }

    pub fn needs_flood(&self) -> bool {
        self.display.needs_flood()
    }

    pub fn revision(&self) -> crate::protocol::RevARevision {
        self.display.revision()
    }

    pub fn submit_frame(&mut self, frame: Rgb565Frame, critical: bool) {
        self.desired = Some(frame);
        self.desired_critical = self.desired_critical || critical;
    }

    pub fn invalidate(&mut self) {
        self.sent = None;
        self.state.pending_bytes = 0;
    }

    pub fn run_cycle(&mut self, cfg: &TxConfig) -> Result<TxStats, TransmitError> {
        if !self.is_connected() {
            return Err(TransmitError::Display(DisplayError::NotConnected));
        }
        let Some(desired) = self.desired.take() else {
            return Ok(TxStats {
                budget: cfg.effective_budget(),
                coalesced: self.state.coalesced,
                critical: self.state.critical_count,
                cycles: self.state.cycle,
                band_skipped: self.state.band_skipped,
                ..TxStats::default()
            });
        };
        self.state.sync_band(cfg.refresh_band_px);
        let frame_critical = self.desired_critical || self.sent.is_none();
        let plan = match plan_cycle(
            self.sent.as_ref(),
            &desired,
            cfg,
            &mut self.state,
            frame_critical,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.desired = Some(desired);
                return Err(TransmitError::Diff(error));
            }
        };

        let width = usize::from(desired.width);
        let mut rects = 0u32;
        let mut payload_bytes = 0usize;
        let mut sent_wire_bytes = 0usize;
        for block in &plan.blocks {
            let rect = block.rect;
            let mut payload = Vec::with_capacity(rect.w as usize * rect.h as usize * 2);
            for y in rect.y..rect.y + rect.h {
                let row_start = y as usize * width + rect.x as usize;
                for index in row_start..row_start + rect.w as usize {
                    let pixel = desired.pixels[index];
                    payload.push((pixel & 0xFF) as u8);
                    payload.push((pixel >> 8) as u8);
                }
            }
            match self.display.send_bitmap(
                rect.x as u16,
                rect.y as u16,
                rect.w as u16,
                rect.h as u16,
                &payload,
            ) {
                Ok(_) => {
                    rects += 1;
                    payload_bytes += payload.len();
                    sent_wire_bytes += HEADER_BYTES + payload.len();
                    if !plan.critical {
                        let sent_frame = self
                            .sent
                            .as_mut()
                            .expect("non-critical cycle has a sent frame");
                        apply_sent_block(sent_frame, &desired, rect);
                    }
                }
                Err(error) => {
                    self.sent = None;
                    self.state.pending_bytes = 0;
                    self.desired = Some(desired);
                    return Err(TransmitError::Display(error));
                }
            }
        }
        if let Err(error) = self.display.flush() {
            self.sent = None;
            self.state.pending_bytes = 0;
            self.desired = Some(desired);
            return Err(TransmitError::Display(error));
        }
        if plan.critical {
            self.sent = Some(desired.clone());
            self.desired = Some(desired);
            self.desired_critical = false;
            self.state.pending_bytes = 0;
        } else {
            self.desired = Some(desired);
            self.state.pending_bytes = plan.pending_bytes;
        }

        let budget = plan.budget;
        let used_ratio = if budget > 0 {
            Some(sent_wire_bytes as f64 / budget as f64)
        } else {
            None
        };
        Ok(TxStats {
            budget,
            sent_wire_bytes,
            pending_bytes: plan.pending_bytes,
            coalesced: self.state.coalesced,
            critical: self.state.critical_count,
            cycles: self.state.cycle,
            band_skipped: self.state.band_skipped,
            used_ratio,
            latency_s: latency_estimate(plan.pending_bytes),
            rects,
            payload_bytes,
        })
    }

    pub fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError> {
        let result = self.display.set_brightness(percent);
        if result.is_err() {
            self.sent = None;
            self.state.pending_bytes = 0;
        }
        result
    }

    pub fn screen_off(&mut self) -> Result<(), DisplayError> {
        let result = self.display.screen_off();
        if result.is_err() {
            self.sent = None;
            self.state.pending_bytes = 0;
        }
        result
    }

    pub fn screen_on(&mut self) -> Result<(), DisplayError> {
        let result = self.display.screen_on();
        if result.is_err() {
            self.sent = None;
            self.state.pending_bytes = 0;
        }
        result
    }

    pub fn clear(&mut self) -> Result<(), DisplayError> {
        let result = self.display.clear();
        if result.is_err() {
            self.sent = None;
            self.state.pending_bytes = 0;
        }
        result
    }

    pub fn reset(&mut self) -> Result<(), DisplayError> {
        let result = self.display.reset();
        if result.is_err() {
            self.sent = None;
            self.state.pending_bytes = 0;
        }
        result
    }
}
