use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, bounded, unbounded};
use kurobe::display::DisplayError;
use kurobe::gfx::rgb565::Rgb565Frame;
use kurobe::runtime::channels::{FrameJob, IoCommand, LatestSender, latest_channel};
use kurobe::runtime::{DisplaySession, IoWorker};
use kurobe::tx::scheduler::TxConfig;
use kurobe::tx::transmitter::{TransmitError, TxStats};

#[derive(Default)]
struct MockState {
    calls: Vec<String>,
    connect_times: Vec<Instant>,
    disconnect_times: Vec<Instant>,
    connect_results: VecDeque<bool>,
    connected: bool,
    fail_next_cycle: bool,
    frame_submits: Vec<(Rgb565Frame, bool)>,
    run_cycles: Vec<TxConfig>,
}

struct MockSession {
    state: Arc<Mutex<MockState>>,
}

impl MockSession {
    fn new(state: Arc<Mutex<MockState>>) -> Self {
        Self { state }
    }
}

impl DisplaySession for MockSession {
    fn try_connect(&mut self) -> bool {
        let mut state = self.state.lock().unwrap();
        state.connect_times.push(Instant::now());
        let result = state.connect_results.pop_front().unwrap_or(true);
        state.calls.push(format!("try_connect:{result}"));
        if result {
            state.connected = true;
        }
        result
    }

    fn disconnect(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.calls.push("disconnect".to_string());
        state.disconnect_times.push(Instant::now());
        state.connected = false;
    }

    fn is_connected(&self) -> bool {
        self.state.lock().unwrap().connected
    }

    fn needs_flood(&self) -> bool {
        false
    }

    fn submit_frame(&mut self, frame: Rgb565Frame, critical: bool) {
        let mut state = self.state.lock().unwrap();
        state.calls.push(format!("submit:{critical}"));
        state.frame_submits.push((frame, critical));
    }

    fn invalidate(&mut self) {
        self.state
            .lock()
            .unwrap()
            .calls
            .push("invalidate".to_string());
    }

    fn run_cycle(&mut self, cfg: &TxConfig) -> Result<TxStats, TransmitError> {
        let mut state = self.state.lock().unwrap();
        state.calls.push("run_cycle".to_string());
        state.run_cycles.push(cfg.clone());
        if state.fail_next_cycle {
            state.fail_next_cycle = false;
            return Err(TransmitError::Display(DisplayError::LinkLost(
                "boom".to_string(),
            )));
        }
        Ok(TxStats::default())
    }

    fn set_brightness(&mut self, percent: u8) -> Result<(), DisplayError> {
        self.state
            .lock()
            .unwrap()
            .calls
            .push(format!("set_brightness:{percent}"));
        Ok(())
    }

    fn screen_on(&mut self) -> Result<(), DisplayError> {
        self.state
            .lock()
            .unwrap()
            .calls
            .push("screen_on".to_string());
        Ok(())
    }

    fn screen_off(&mut self) -> Result<(), DisplayError> {
        self.state
            .lock()
            .unwrap()
            .calls
            .push("screen_off".to_string());
        Ok(())
    }

    fn clear(&mut self) -> Result<(), DisplayError> {
        self.state.lock().unwrap().calls.push("clear".to_string());
        Ok(())
    }

    fn reset(&mut self) -> Result<(), DisplayError> {
        self.state.lock().unwrap().calls.push("reset".to_string());
        Ok(())
    }
}

fn tiny_frame(color: u16) -> Rgb565Frame {
    Rgb565Frame {
        width: 4,
        height: 4,
        pixels: vec![color; 16],
    }
}

fn wait_until<F: Fn(&MockState) -> bool>(
    state: &Arc<Mutex<MockState>>,
    predicate: F,
    timeout: Duration,
) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if predicate(&state.lock().unwrap()) {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting; calls={:?}", state.lock().unwrap().calls);
}

fn start_worker(
    state: Arc<Mutex<MockState>>,
    initial_brightness: u8,
) -> (Sender<IoCommand>, LatestSender<FrameJob>, JoinHandle<()>) {
    let session = Box::new(MockSession::new(state));
    let (frames_tx, frames_rx) = latest_channel::<FrameJob>();
    let (control_tx, control_rx) = unbounded::<IoCommand>();
    let worker = IoWorker::new(session, frames_rx, control_rx, initial_brightness);
    let handle = thread::spawn(move || worker.run());
    (control_tx, frames_tx, handle)
}

#[test]
fn io_worker_connects_and_applies_desired_power() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let (control, _frames, handle) = start_worker(Arc::clone(&state), 100);
    wait_until(
        &state,
        |state| {
            state.calls.iter().any(|call| call == "screen_on")
                && state.calls.iter().any(|call| call == "set_brightness:100")
        },
        Duration::from_secs(2),
    );
    control.send(IoCommand::ScreenOff).unwrap();
    wait_until(
        &state,
        |state| state.calls.iter().any(|call| call == "screen_off"),
        Duration::from_secs(2),
    );
    control.send(IoCommand::Reconnect).unwrap();
    wait_until(
        &state,
        |state| {
            state
                .calls
                .iter()
                .filter(|call| call.as_str() == "try_connect:true")
                .count()
                >= 2
                && state
                    .calls
                    .iter()
                    .filter(|call| call.as_str() == "screen_off")
                    .count()
                    >= 2
        },
        Duration::from_secs(2),
    );
    assert!(state.lock().unwrap().connected);
    control.send(IoCommand::Stop).unwrap();
    handle.join().unwrap();
}

#[test]
fn io_worker_submits_latest_frame_and_cycles() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let session = Box::new(MockSession::new(Arc::clone(&state)));
    let (frames_tx, frames_rx) = latest_channel::<FrameJob>();
    let (control_tx, control_rx) = unbounded::<IoCommand>();
    let job1 = FrameJob {
        frame: tiny_frame(1),
        canvas: None,
        critical: false,
        cfg: TxConfig {
            budget_bytes: 111,
            ..TxConfig::default()
        },
    };
    let job2 = FrameJob {
        frame: tiny_frame(2),
        canvas: None,
        critical: true,
        cfg: TxConfig {
            budget_bytes: 222,
            ..TxConfig::default()
        },
    };
    frames_tx.send(job1);
    frames_tx.send(job2);
    let worker = IoWorker::new(session, frames_rx, control_rx, 100);
    let handle = thread::spawn(move || worker.run());
    wait_until(
        &state,
        |state| state.run_cycles.len() == 1,
        Duration::from_secs(2),
    );
    thread::sleep(Duration::from_millis(50));
    let state = state.lock().unwrap();
    assert_eq!(state.run_cycles.len(), 1);
    assert_eq!(state.run_cycles[0].budget_bytes, 222);
    assert_eq!(state.frame_submits.len(), 1);
    assert_eq!(state.frame_submits[0].0, tiny_frame(2));
    assert!(state.frame_submits[0].1);
    drop(state);
    control_tx.send(IoCommand::Stop).unwrap();
    handle.join().unwrap();
}

#[test]
fn io_worker_control_commands_and_link_loss_backoff() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let (control, frames, handle) = start_worker(Arc::clone(&state), 100);
    wait_until(
        &state,
        |state| state.connected && state.calls.iter().any(|call| call == "screen_on"),
        Duration::from_secs(2),
    );
    control.send(IoCommand::Invalidate).unwrap();
    wait_until(
        &state,
        |state| state.calls.iter().any(|call| call == "invalidate"),
        Duration::from_secs(2),
    );
    control.send(IoCommand::SetBrightness(40)).unwrap();
    wait_until(
        &state,
        |state| state.calls.iter().any(|call| call == "set_brightness:40"),
        Duration::from_secs(2),
    );
    control.send(IoCommand::Clear).unwrap();
    wait_until(
        &state,
        |state| state.calls.iter().any(|call| call == "clear"),
        Duration::from_secs(2),
    );
    control.send(IoCommand::Reset).unwrap();
    wait_until(
        &state,
        |state| state.calls.iter().any(|call| call == "reset"),
        Duration::from_secs(2),
    );
    control.send(IoCommand::Reconnect).unwrap();
    wait_until(
        &state,
        |state| {
            state
                .calls
                .iter()
                .filter(|call| call.as_str() == "screen_on")
                .count()
                >= 2
                && state.connected
        },
        Duration::from_secs(2),
    );

    {
        let mut state = state.lock().unwrap();
        state.connect_times.clear();
        state.disconnect_times.clear();
        state.fail_next_cycle = true;
    }
    let cycles_before = state.lock().unwrap().run_cycles.len();
    let submits_before = state.lock().unwrap().frame_submits.len();
    frames.send(FrameJob {
        frame: tiny_frame(3),
        canvas: None,
        critical: false,
        cfg: TxConfig::default(),
    });
    wait_until(
        &state,
        |state| state.disconnect_times.len() == 1,
        Duration::from_secs(2),
    );
    let failure_time = state.lock().unwrap().disconnect_times[0];
    assert_eq!(
        state.lock().unwrap().frame_submits.len(),
        submits_before + 1
    );
    assert_eq!(state.lock().unwrap().run_cycles.len(), cycles_before + 1);

    frames.send(FrameJob {
        frame: tiny_frame(4),
        canvas: None,
        critical: false,
        cfg: TxConfig::default(),
    });
    thread::sleep(Duration::from_millis(150));
    assert_eq!(
        state.lock().unwrap().frame_submits.len(),
        submits_before + 1
    );
    assert_eq!(state.lock().unwrap().run_cycles.len(), cycles_before + 1);

    wait_until(
        &state,
        |state| !state.connect_times.is_empty(),
        Duration::from_secs(3),
    );
    let reconnect_time = state.lock().unwrap().connect_times[0];
    let delay = reconnect_time.duration_since(failure_time);
    assert!(
        delay >= Duration::from_secs(1),
        "reconnected too soon: {delay:?}"
    );
    assert!(
        delay <= Duration::from_millis(1500),
        "reconnect took too long: {delay:?}"
    );
    wait_until(&state, |state| state.connected, Duration::from_secs(2));
    control.send(IoCommand::Stop).unwrap();
    handle.join().unwrap();
}

#[test]
fn io_worker_away_shutdown_acknowledges_and_stops() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let (control, _frames, handle) = start_worker(Arc::clone(&state), 100);
    wait_until(
        &state,
        |state| state.connected && state.calls.iter().any(|call| call == "screen_on"),
        Duration::from_secs(2),
    );
    let frame = tiny_frame(7);
    let cfg = TxConfig {
        budget_bytes: 4096,
        ..TxConfig::default()
    };
    let (ack_tx, ack_rx) = bounded(1);
    control
        .send(IoCommand::AwayShutdown {
            frame: Some(frame.clone()),
            canvas: None,
            cfg: cfg.clone(),
            ack: ack_tx,
        })
        .unwrap();
    ack_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("away shutdown ack");
    {
        let state = state.lock().unwrap();
        assert_eq!(state.frame_submits.last(), Some(&(frame.clone(), true)));
        assert_eq!(state.run_cycles.last(), Some(&cfg));
    }
    control.send(IoCommand::Stop).unwrap();
    let stop_start = Instant::now();
    handle.join().unwrap();
    assert!(stop_start.elapsed() < Duration::from_secs(1));

    let disconnected_state = Arc::new(Mutex::new(MockState::default()));
    disconnected_state
        .lock()
        .unwrap()
        .connect_results
        .push_back(false);
    let (control, _frames, handle) = start_worker(Arc::clone(&disconnected_state), 100);
    wait_until(
        &disconnected_state,
        |state| !state.connect_times.is_empty(),
        Duration::from_secs(2),
    );
    let (ack_tx, ack_rx) = bounded(1);
    control
        .send(IoCommand::AwayShutdown {
            frame: Some(tiny_frame(8)),
            canvas: None,
            cfg: TxConfig::default(),
            ack: ack_tx,
        })
        .unwrap();
    assert_eq!(ack_rx.recv_timeout(Duration::from_secs(2)), Ok(()));
    {
        let state = disconnected_state.lock().unwrap();
        assert!(state.frame_submits.is_empty());
        assert!(state.run_cycles.is_empty());
    }
    control.send(IoCommand::Stop).unwrap();
    handle.join().unwrap();
}
