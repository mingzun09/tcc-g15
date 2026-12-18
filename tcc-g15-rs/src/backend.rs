use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use crate::awcc::{self, Awcc, ThermalMode};
use crate::battery::{BatteryReader, BatterySnapshot, BatteryStatus, RuntimeEstimator};

#[derive(Debug, Clone)]
pub enum Command {
    SetMode(ThermalMode),
    SetFanSpeed { fan_index: usize, percent: u8 },
    SetFans { cpu: u8, gpu: u8 },
}

#[derive(Debug, Clone, Default)]
pub struct SystemState {
    pub connected: bool,
    pub sample_seq: u64,
    pub cpu_temp: Option<i32>,
    pub gpu_temp: Option<i32>,
    pub cpu_rpm: Option<u32>,
    pub gpu_rpm: Option<u32>,
    pub battery: BatterySnapshot,
    pub runtime_hours: Option<f64>,
    pub mode: Option<ThermalMode>,
    pub fan_count: usize,
    pub cpu_model: Option<String>,
    pub gpu_model: Option<String>,
    pub error: Option<String>,
}

pub fn spawn(
    command_rx: Receiver<Command>,
    state_tx: Sender<SystemState>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || run(command_rx, state_tx))
}

fn execute_command(
    command: Command,
    con: &wmi::WMIConnection,
    awcc: &mut Awcc,
    mode: &mut Option<ThermalMode>,
    last_error: &mut Option<String>,
) {
    match command {
        Command::SetMode(requested) => {
            if awcc.set_mode(con, requested) {
                *mode = Some(requested);
                *last_error = None;
            } else {
                *last_error = Some("切换散热模式失败 / Failed to set thermal mode".to_string());
            }
        }
        Command::SetFanSpeed { fan_index, percent } => {
            if awcc.set_fan_percent(con, fan_index, percent) {
                *last_error = None;
            } else {
                *last_error = Some("设置风扇转速失败 / Failed to set fan speed".to_string());
            }
        }
        Command::SetFans { cpu, gpu } => {
            let cpu_ok = awcc.fan_count() == 0 || awcc.set_fan_percent(con, 0, cpu);
            let gpu_ok = awcc.fan_count() < 2 || awcc.set_fan_percent(con, 1, gpu);
            if cpu_ok && gpu_ok && awcc.is_available() {
                *last_error = None;
            } else {
                *last_error = Some("设置风扇转速失败 / Failed to set fan speed".to_string());
            }
        }
    }
}

fn run(command_rx: Receiver<Command>, state_tx: Sender<SystemState>) {
    let con = match awcc::connect() {
        Ok(con) => con,
        Err(err) => {
            let _ = state_tx.send(SystemState {
                error: Some(format!("WMI 连接失败 / WMI connection failed: {err:?}")),
                ..Default::default()
            });
            return;
        }
    };

    let mut awcc = Awcc::discover(&con);
    let mut battery = BatteryReader::new();
    let mut estimator = RuntimeEstimator::new();
    let (cpu_model, gpu_model) = crate::hardware::detect();
    let mut mode: Option<ThermalMode> = None;
    let mut battery_snapshot = BatterySnapshot::default();
    let mut last_battery_read: Option<Instant> = None;
    let mut last_runtime_hours: Option<f64> = None;
    let mut last_error: Option<String> = if awcc.is_available() {
        None
    } else {
        Some("未检测到 Dell AWCC 热控接口 / AWCC thermal WMI interface not found".to_string())
    };
    let mut sample_seq: u64 = 0;
    let poll_interval = Duration::from_millis(1000);
    let mut next_poll = Instant::now();

    loop {
        let wait = next_poll.saturating_duration_since(Instant::now());
        let mut received_command = false;

        match command_rx.recv_timeout(wait) {
            Ok(first) => {
                received_command = true;
                let mut batch = vec![first];
                loop {
                    match command_rx.try_recv() {
                        Ok(cmd) => batch.push(cmd),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                for cmd in batch {
                    execute_command(cmd, &con, &mut awcc, &mut mode, &mut last_error);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        let now = Instant::now();
        let should_poll_thermal = now >= next_poll;
        if !should_poll_thermal && !received_command {
            continue;
        }

        if should_poll_thermal {
            next_poll = now + poll_interval;
            sample_seq = sample_seq.wrapping_add(1);
        }

        let battery_due = last_battery_read
            .map(|ts| ts.elapsed() >= Duration::from_secs(2))
            .unwrap_or(true);
        if battery_due {
            battery_snapshot = battery.read(&con);
            last_battery_read = Some(Instant::now());
            last_runtime_hours = estimator.update(
                !battery_snapshot.ac_online && battery_snapshot.status == BatteryStatus::Discharging,
                battery_snapshot.remaining_wh,
                battery_snapshot.discharge_power_w,
            );
        }

        let cpu_temp = awcc.temperature(&con, 0);
        let gpu_temp = awcc.temperature(&con, 1);
        let cpu_rpm = awcc.fan_rpm(&con, 0);
        let gpu_rpm = awcc.fan_rpm(&con, 1);

        let state = SystemState {
            connected: awcc.is_available(),
            sample_seq,
            cpu_temp,
            gpu_temp,
            cpu_rpm,
            gpu_rpm,
            battery: battery_snapshot.clone(),
            runtime_hours: last_runtime_hours,
            mode,
            fan_count: awcc.fan_count(),
            cpu_model: cpu_model.clone(),
            gpu_model: gpu_model.clone(),
            error: last_error.clone(),
        };
        if state_tx.send(state).is_err() {
            break;
        }
    }
}
