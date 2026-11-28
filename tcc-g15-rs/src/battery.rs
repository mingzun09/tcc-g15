//! Battery data from Dell DDV WMI and the standard Windows ACPI battery
//! classes, plus a smoothed remaining-runtime estimator.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wmi::{WMIConnection, WMIResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatteryStatus {
    Charging,
    Discharging,
    Full,
    AcConnected,
    OnBattery,
    Unknown,
}

impl Default for BatteryStatus {
    fn default() -> Self {
        Self::Unknown
    }
}

impl BatteryStatus {
    pub fn key(self) -> &'static str {
        match self {
            Self::Charging => "Charging",
            Self::Discharging => "Discharging",
            Self::Full => "Full",
            Self::AcConnected => "AcConnected",
            Self::OnBattery => "OnBattery",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatterySnapshot {
    pub available: bool,
    pub source: String,
    pub status: BatteryStatus,
    pub percent: Option<f32>,
    pub charge_power_w: Option<f32>,
    pub discharge_power_w: Option<f32>,
    pub temperature_c: Option<f32>,
    pub voltage_v: Option<f32>,
    pub current_a: Option<f32>,
    pub design_wh: Option<f32>,
    pub full_wh: Option<f32>,
    pub remaining_wh: Option<f32>,
    pub health_percent: Option<f32>,
    pub cycle_count: Option<u32>,
    pub chemistry: Option<String>,
    pub manufacture_date: Option<String>,
    pub model: Option<String>,
    pub ac_online: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct StaticInfo {
    design_wh: Option<f32>,
    full_wh: Option<f32>,
    cycle_count: Option<u32>,
    chemistry: Option<String>,
    manufacture_date: Option<String>,
    model: Option<String>,
}

#[derive(Deserialize, Debug)]
#[serde(rename = "BatteryStatus")]
#[serde(rename_all = "PascalCase")]
struct BatteryStatusRow {
    power_online: Option<bool>,
    charging: Option<bool>,
    discharging: Option<bool>,
    charge_rate: Option<u32>,
    discharge_rate: Option<u32>,
    voltage: Option<u32>,
    remaining_capacity: Option<u32>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct BatteryStaticRow {
    designed_capacity: Option<u32>,
    device_name: Option<String>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct BatteryChemistryRow {
    chemistry: Option<u32>,
}

#[derive(Deserialize, Debug)]
#[serde(rename = "BatteryFullChargedCapacity")]
#[serde(rename_all = "PascalCase")]
struct BatteryFullRow {
    full_charged_capacity: Option<u32>,
}

#[derive(Deserialize, Debug)]
#[serde(rename = "BatteryCycleCount")]
#[serde(rename_all = "PascalCase")]
struct BatteryCycleRow {
    cycle_count: Option<u32>,
}

#[derive(Deserialize, Debug)]
#[serde(rename = "BatteryTemperature")]
#[serde(rename_all = "PascalCase")]
struct BatteryTemperatureRow {
    temperature: Option<u32>,
}

#[derive(Serialize)]
struct Arg2 {
    arg2: u32,
}

#[derive(Deserialize)]
struct ArgOut {
    argr: u32,
}

#[derive(Deserialize)]
struct ArgOutStr {
    argr: String,
}

#[derive(Deserialize)]
#[serde(rename = "DDVWmiMethodFunction")]
struct DdvClass;

#[derive(Deserialize)]
#[serde(rename = "DDVWmiMethodFunction")]
struct DdvInstance {
    #[serde(rename = "__Path")]
    path: String,
}

fn ddv_u32(con: &WMIConnection, path: &str, method: &str) -> Option<u32> {
    let out: ArgOut = con
        .exec_instance_method::<DdvClass, _>(path, method, Arg2 { arg2: 1 })
        .ok()?;
    if out.argr == u32::MAX {
        None
    } else {
        Some(out.argr)
    }
}

fn ddv_string(con: &WMIConnection, path: &str, method: &str) -> Option<String> {
    let out: ArgOutStr = con
        .exec_instance_method::<DdvClass, _>(path, method, Arg2 { arg2: 1 })
        .ok()?;
    let value = out.argr.trim_matches('\0').trim().to_string();
    if value.is_empty() { None } else { Some(value) }
}

fn valid_temperature(raw: Option<u32>) -> Option<f32> {
    let raw = raw?;
    if raw == 0 || raw >= 0xFFFF {
        return None;
    }
    let celsius = raw as f32 / 10.0 - 273.15;
    if (-20.0..=90.0).contains(&celsius) {
        Some((celsius * 10.0).round() / 10.0)
    } else {
        None
    }
}

fn signed_16(value: u32) -> i32 {
    let value = (value & 0xFFFF) as i16;
    value as i32
}

fn decode_date(raw: Option<u32>) -> Option<String> {
    let raw = raw?;
    let day = raw & 0x1F;
    let month = (raw >> 5) & 0x0F;
    let year = ((raw >> 9) & 0x7F) + 1980;
    if (1..=31).contains(&day) && (1..=12).contains(&month) && (1980..=2100).contains(&year) {
        Some(format!("{year:04}-{month:02}-{day:02}"))
    } else {
        None
    }
}

fn chemistry_name(code: Option<u32>) -> Option<String> {
    let name = match code? {
        3 => "Lead Acid",
        4 => "NiCd",
        5 => "NiMH",
        6 => "Li-ion",
        7 => "Li-Po",
        8 => "Zinc Air",
        9 => "Li-ion",
        _ => return None,
    };
    Some(name.to_string())
}

pub struct BatteryReader {
    static_info: StaticInfo,
    static_ts: Option<Instant>,
    ddv_path: Option<String>,
}

impl BatteryReader {
    pub fn new() -> Self {
        Self {
            static_info: StaticInfo::default(),
            static_ts: None,
            ddv_path: None,
        }
    }

    fn refresh_static(&mut self, con: &WMIConnection) {
        let due = self
            .static_ts
            .map(|ts| ts.elapsed() > Duration::from_secs(60))
            .unwrap_or(true);
        if !due {
            return;
        }
        self.static_ts = Some(Instant::now());
        if self.ddv_path.is_none() {
            self.ddv_path = con.get::<DdvInstance>().ok().map(|instance| instance.path);
        }
        let ddv_path = self.ddv_path.clone();

        let mut info = StaticInfo::default();
        if let Some(row) = con
            .raw_query::<BatteryStaticRow>(
                "SELECT DesignedCapacity, DeviceName FROM BatteryStaticData",
            )
            .ok()
            .and_then(|rows| rows.into_iter().next())
        {
            if let Some(capacity) = row.designed_capacity {
                if capacity > 0 {
                    info.design_wh = Some(capacity as f32 / 1000.0);
                }
            }
            info.model = row.device_name;
        }
        if let Some(row) = con
            .raw_query::<BatteryChemistryRow>("SELECT Chemistry FROM BatteryStaticData")
            .ok()
            .and_then(|rows| rows.into_iter().next())
        {
            info.chemistry = chemistry_name(row.chemistry);
        }
        if let Ok(row) = con.get::<BatteryFullRow>() {
            if let Some(capacity) = row.full_charged_capacity {
                if capacity > 0 {
                    info.full_wh = Some(capacity as f32 / 1000.0);
                }
            }
        }
        if let Ok(row) = con.get::<BatteryCycleRow>() {
            info.cycle_count = row.cycle_count.filter(|n| *n != 0xFFFF);
        }

        // DDV fills in fields the standard ACPI class may not expose.
        let design_mah = ddv_path
            .as_deref()
            .and_then(|path| ddv_u32(con, path, "BatteryDesignCapacity"))
            .map(|v| v & 0xFFFF);
        let full_mah = ddv_path
            .as_deref()
            .and_then(|path| ddv_u32(con, path, "BatteryFullChargeCapacity"))
            .map(|v| v & 0xFFFF);
        let design_mv = ddv_path
            .as_deref()
            .and_then(|path| ddv_u32(con, path, "BatteryDesignVoltage"))
            .map(|v| v & 0xFFFF);
        if let (Some(design), Some(voltage)) = (design_mah, design_mv) {
            if design > 0 && (5000..=25000).contains(&voltage) {
                if info.design_wh.is_none() {
                    info.design_wh = Some(design as f32 * voltage as f32 / 1_000_000.0);
                }
                if info.full_wh.is_none() {
                    if let Some(full) = full_mah.filter(|v| *v > 0) {
                        info.full_wh = Some(full as f32 * voltage as f32 / 1_000_000.0);
                    }
                }
            }
        }
        if info.cycle_count.is_none() {
            info.cycle_count = ddv_path
                .as_deref()
                .and_then(|path| ddv_u32(con, path, "BatteryCycleCount"))
                .map(|v| v & 0xFFFF)
                .filter(|v| *v != 0xFFFF);
        }
        if info.chemistry.is_none() {
            info.chemistry = ddv_path
                .as_deref()
                .and_then(|path| ddv_string(con, path, "BatteryChemistryValue"))
                .map(|value| match value.as_str() {
                    "Li-I" => "Li-ion".to_string(),
                    "LiP" => "Li-Po".to_string(),
                    _ => value,
                });
        }
        if info.manufacture_date.is_none() {
            info.manufacture_date = ddv_path
                .as_deref()
                .and_then(|path| ddv_u32(con, path, "BatteryManufactureDate"))
                .and_then(|raw| decode_date(Some(raw)));
        }
        if info.model.is_none() {
            info.model = ddv_path
                .as_deref()
                .and_then(|path| ddv_string(con, path, "BatteryManufactureName"));
        }
        self.static_info = info;
    }

    pub fn read(&mut self, con: &WMIConnection) -> BatterySnapshot {
        self.refresh_static(con);
        let mut snapshot = BatterySnapshot {
            source: "Windows WMI".to_string(),
            status: BatteryStatus::Unknown,
            design_wh: self.static_info.design_wh,
            full_wh: self.static_info.full_wh,
            cycle_count: self.static_info.cycle_count,
            chemistry: self.static_info.chemistry.clone(),
            manufacture_date: self.static_info.manufacture_date.clone(),
            model: self.static_info.model.clone(),
            ..Default::default()
        };

        let std = con.get::<BatteryStatusRow>().ok();
        let ddv_path = self.ddv_path.clone();
        if ddv_path.is_some() {
            snapshot.source = "Dell DDV + Windows WMI".to_string();
        }
        let ddv_voltage = ddv_path
            .as_deref()
            .and_then(|path| ddv_u32(con, path, "BatteryVoltage"))
            .map(|v| (v & 0xFFFF) as f32 / 1000.0);
        let ddv_current = ddv_path
            .as_deref()
            .and_then(|path| ddv_u32(con, path, "BatteryCurrent"))
            .map(|v| signed_16(v) as f32 / 1000.0);
        let ddv_temp = valid_temperature(
            ddv_path
                .as_deref()
                .and_then(|path| ddv_u32(con, path, "BatteryTemperature")),
        );
        let ddv_soc = ddv_path
            .as_deref()
            .and_then(|path| ddv_u32(con, path, "BatteryRelativeStateOfCharge"))
            .map(|v| (v & 0xFFFF) as f32)
            .filter(|v| (0.0..=100.0).contains(v));

        let charging = std.as_ref().and_then(|s| s.charging).unwrap_or(false);
        let discharging = std.as_ref().and_then(|s| s.discharging).unwrap_or(false);
        let ac_online = std.as_ref().and_then(|s| s.power_online).unwrap_or(false);
        snapshot.ac_online = ac_online;

        if let Some(row) = &std {
            if let Some(rate) = row.charge_rate.filter(|v| *v > 0) {
                snapshot.charge_power_w = Some(rate as f32 / 1000.0);
            }
            if let Some(rate) = row.discharge_rate.filter(|v| *v > 0) {
                snapshot.discharge_power_w = Some(rate as f32 / 1000.0);
            }
            if let Some(voltage) = row.voltage.filter(|v| (5000..=25000).contains(v)) {
                snapshot.voltage_v = Some(voltage as f32 / 1000.0);
            }
            if let Some(remaining) = row.remaining_capacity.filter(|v| *v > 0) {
                snapshot.remaining_wh = Some(remaining as f32 / 1000.0);
            }
        }

        if let Some(voltage) = ddv_voltage {
            if (5.0..=25.0).contains(&voltage) {
                snapshot.voltage_v = Some(voltage);
            }
        }
        if let Some(current) = ddv_current {
            snapshot.current_a = Some(current);
        }
        if let Some(temp) = ddv_temp {
            snapshot.temperature_c = Some(temp);
        } else if let Ok(row) = con.get::<BatteryTemperatureRow>() {
            snapshot.temperature_c = valid_temperature(row.temperature);
        }

        if let Some(soc) = ddv_soc {
            snapshot.percent = Some(soc);
        }

        if snapshot.percent.is_none() {
            if let (Some(remaining), Some(full)) = (snapshot.remaining_wh, snapshot.full_wh) {
                if full > 0.0 {
                    snapshot.percent = Some((remaining / full * 100.0).clamp(0.0, 100.0));
                }
            }
        }
        if snapshot.remaining_wh.is_none() {
            if let (Some(percent), Some(full)) = (snapshot.percent, snapshot.full_wh) {
                snapshot.remaining_wh = Some(percent / 100.0 * full);
            }
        }

        // Use DDV current when the ACPI charge/discharge rate is not present.
        if snapshot.charge_power_w.is_none()
            && snapshot.discharge_power_w.is_none()
            && snapshot.current_a.is_some()
            && snapshot.voltage_v.is_some()
        {
            let power = snapshot.current_a.unwrap() * snapshot.voltage_v.unwrap();
            if power < 0.0 {
                snapshot.discharge_power_w = Some(-power);
            } else if power > 0.0 {
                snapshot.charge_power_w = Some(power);
            }
        }

        let charging = charging || snapshot.charge_power_w.is_some();
        let discharging = discharging || snapshot.discharge_power_w.is_some();
        if discharging {
            snapshot.charge_power_w = None;
        } else if charging {
            snapshot.discharge_power_w = None;
        }

        snapshot.status = if charging {
            BatteryStatus::Charging
        } else if ac_online {
            if snapshot.percent.unwrap_or(0.0) >= 99.5 {
                BatteryStatus::Full
            } else {
                BatteryStatus::AcConnected
            }
        } else if discharging {
            BatteryStatus::Discharging
        } else if snapshot.percent.is_some() {
            BatteryStatus::OnBattery
        } else {
            BatteryStatus::Unknown
        };

        if let (Some(full), Some(design)) = (snapshot.full_wh, snapshot.design_wh) {
            if design > 0.0 {
                let health = full / design * 100.0;
                if (0.0..=150.0).contains(&health) {
                    snapshot.health_percent = Some((health * 10.0).round() / 10.0);
                }
            }
        }

        snapshot.available = snapshot.percent.is_some()
            || snapshot.charge_power_w.is_some()
            || snapshot.discharge_power_w.is_some()
            || snapshot.temperature_c.is_some()
            || snapshot.health_percent.is_some();
        snapshot
    }
}

/// Exponentially smoothed battery runtime estimate.
pub struct RuntimeEstimator {
    smoothed_power: Option<f64>,
    last_update: Option<Instant>,
}

impl RuntimeEstimator {
    pub fn new() -> Self {
        Self {
            smoothed_power: None,
            last_update: None,
        }
    }

    pub fn update(
        &mut self,
        discharging: bool,
        remaining_wh: Option<f32>,
        discharge_power_w: Option<f32>,
    ) -> Option<f64> {
        let now = Instant::now();
        if !discharging {
            self.smoothed_power = None;
            self.last_update = Some(now);
            return None;
        }
        let power = discharge_power_w? as f64;
        if power < 0.3 {
            return None;
        }
        let dt = self
            .last_update
            .map(|last| last.elapsed().as_secs_f64().clamp(0.1, 10.0))
            .unwrap_or(1.0);
        self.last_update = Some(now);
        let alpha = 1.0 - (-dt / 20.0).exp();
        self.smoothed_power = Some(match self.smoothed_power {
            Some(old) => old + alpha * (power - old),
            None => power,
        });
        let remaining = remaining_wh? as f64;
        if remaining <= 0.0 {
            return None;
        }
        let hours = remaining / self.smoothed_power?;
        if hours.is_finite() && hours > 0.0 {
            Some(hours.min(48.0))
        } else {
            None
        }
    }
}

pub fn connect() -> WMIResult<WMIConnection> {
    WMIConnection::with_namespace_path("ROOT\\WMI")
}

#[cfg(test)]
mod tests {
    use super::RuntimeEstimator;

    #[test]
    fn estimates_runtime_from_remaining_energy_and_power() {
        let mut estimator = RuntimeEstimator::new();
        let hours = estimator.update(true, Some(50.0), Some(10.0)).unwrap();
        assert!((hours - 5.0).abs() < 0.01);
    }

    #[test]
    fn no_estimate_while_charging() {
        let mut estimator = RuntimeEstimator::new();
        assert!(estimator.update(false, Some(50.0), Some(10.0)).is_none());
    }

    #[test]
    fn no_estimate_for_negligible_power() {
        let mut estimator = RuntimeEstimator::new();
        assert!(estimator.update(true, Some(50.0), Some(0.1)).is_none());
    }

    #[test]
    fn no_estimate_without_remaining_energy() {
        let mut estimator = RuntimeEstimator::new();
        assert!(estimator.update(true, None, Some(10.0)).is_none());
    }
}
