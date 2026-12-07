use std::sync::mpsc::{Receiver, Sender};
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
    let mut last_battery_read = Instant::now() - Duration::from_secs(10);
    let mut last_error: Option<String> = None;

    loop {
        match command_rx.recv_timeout(Duration::from_millis(1000)) {
            Ok(Command::SetMode(requested)) => {
                if awcc.set_mode(&con, requested) {
                    mode = Some(requested);
                    last_error = None;
                } else {
                    last_error = Some("切换散热模式失败 / Failed to set thermal mode".to_string());
                }
            }
            Ok(Command::SetFanSpeed { fan_index, percent }) => {
                if !awcc.set_fan_percent(&con, fan_index, percent) {
                    last_error = Some("设置风扇转速失败 / Failed to set fan speed".to_string());
                }
            }
            Ok(Command::SetFans { cpu, gpu }) => {
                let _ = awcc.set_fan_percent(&con, 0, cpu);
                let _ = awcc.set_fan_percent(&con, 1, gpu);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }

        if last_battery_read.elapsed() >= Duration::from_secs(2) {
            battery_snapshot = battery.read(&con);
            last_battery_read = Instant::now();
        }

        let cpu_temp = awcc.temperature(&con, 0);
        let gpu_temp = awcc.temperature(&con, 1);
        let cpu_rpm = awcc.fan_rpm(&con, 0);
        let gpu_rpm = awcc.fan_rpm(&con, 1);
        let runtime_hours = estimator.update(
            !battery_snapshot.ac_online && battery_snapshot.status == BatteryStatus::Discharging,
            battery_snapshot.remaining_wh,
            battery_snapshot.discharge_power_w,
        );

        let state = SystemState {
            connected: true,
            cpu_temp,
            gpu_temp,
            cpu_rpm,
            gpu_rpm,
            battery: battery_snapshot.clone(),
            runtime_hours,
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
