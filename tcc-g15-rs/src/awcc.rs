//! Dell AWCC thermal WMI interface (`root\wmi:AWCCWmiMethodFunction`).

use serde::{Deserialize, Serialize};
use wmi::{WMIConnection, WMIResult};

pub const SENSOR_ID_FIRST: u32 = 0x01;
pub const SENSOR_ID_LAST: u32 = 0x30;
pub const FAN_ID_FIRST: u32 = 0x31;
pub const FAN_ID_LAST: u32 = 0x63;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThermalMode {
    Custom,
    Balanced,
    GMode,
}

impl ThermalMode {
    pub fn value(self) -> u32 {
        match self {
            ThermalMode::Custom => 0x00,
            ThermalMode::Balanced => 0x97,
            ThermalMode::GMode => 0xAB,
        }
    }

    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "Balanced" => Some(Self::Balanced),
            "G_Mode" | "GMode" => Some(Self::GMode),
            "Custom" => Some(Self::Custom),
            _ => None,
        }
    }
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
#[serde(rename = "AWCCWmiMethodFunction")]
struct AwccClass;

#[derive(Deserialize)]
#[serde(rename = "AWCCWmiMethodFunction")]
struct AwccInstance {
    #[serde(rename = "__Path")]
    path: String,
}

fn thermal_information(con: &WMIConnection, path: &str, arg: u32) -> Option<u32> {
    let out: ArgOut = con
        .exec_instance_method::<AwccClass, _>(path, "Thermal_Information", Arg2 { arg2: arg })
        .ok()?;
    if out.argr == u32::MAX {
        None
    } else {
        Some(out.argr)
    }
}

fn thermal_control(con: &WMIConnection, path: &str, arg: u32) -> Option<u32> {
    let out: ArgOut = con
        .exec_instance_method::<AwccClass, _>(path, "Thermal_Control", Arg2 { arg2: arg })
        .ok()?;
    Some(out.argr)
}

fn fan_sensors(con: &WMIConnection, path: &str, arg: u32) -> Option<u32> {
    let out: ArgOut = con
        .exec_instance_method::<AwccClass, _>(path, "GetFanSensors", Arg2 { arg2: arg })
        .ok()?;
    if out.argr == u32::MAX {
        None
    } else {
        Some(out.argr)
    }
}

#[derive(Debug, Clone)]
pub struct FanInfo {
    pub id: u32,
    pub sensors: Vec<u32>,
}

pub struct Awcc {
    pub fans: Vec<FanInfo>,
    instance_path: Option<String>,
    balanced_patch_checked: bool,
    balanced_patch: Option<u32>,
}

impl Awcc {
    pub fn discover(con: &WMIConnection) -> Self {
        let instance_path = con.get::<AwccInstance>().ok().map(|instance| instance.path);
        let Some(path) = instance_path.clone() else {
            return Self {
                fans: Vec::new(),
                instance_path: None,
                balanced_patch_checked: false,
                balanced_patch: None,
            };
        };

        let mut fans = Vec::new();
        // Known fan ids on G15 / Alienware machines are 50, 59, 51 and 60.
        for id in [0x32u32, 0x33, 0x3B, 0x3C] {
            if let Some(count) = fan_sensors(con, &path, (id << 8) | 1) {
                if count > 0 {
                    let sensors = Self::read_sensors(con, &path, id, count);
                    fans.push(FanInfo { id, sensors });
                }
            }
        }
        if fans.is_empty() {
            for id in FAN_ID_FIRST..=FAN_ID_LAST {
                if let Some(count) = fan_sensors(con, &path, (id << 8) | 1) {
                    if count > 0 {
                        let sensors = Self::read_sensors(con, &path, id, count);
                        fans.push(FanInfo { id, sensors });
                    }
                }
            }
        }
        fans.sort_by_key(|fan| fan.id);
        Self {
            fans,
            instance_path,
            balanced_patch_checked: false,
            balanced_patch: None,
        }
    }

    fn read_sensors(con: &WMIConnection, path: &str, fan_id: u32, count: u32) -> Vec<u32> {
        (0..count.min(16))
            .filter_map(|index| fan_sensors(con, path, (index << 16) | (fan_id << 8) | 2))
            .filter(|sensor| *sensor <= SENSOR_ID_LAST)
            .collect()
    }

    pub fn fan_count(&self) -> usize {
        self.fans.len()
    }

    pub fn is_available(&self) -> bool {
        self.instance_path.is_some() && !self.fans.is_empty()
    }

    pub fn temperature(&self, con: &WMIConnection, fan_index: usize) -> Option<i32> {
        let path = self.instance_path.as_deref()?;
        let sensor = self.fans.get(fan_index)?.sensors.first()?;
        let value = thermal_information(con, path, (sensor << 8) | 4)?;
        valid_temperature(value)
    }

    pub fn fan_rpm(&self, con: &WMIConnection, fan_index: usize) -> Option<u32> {
        let path = self.instance_path.as_deref()?;
        let fan = self.fans.get(fan_index)?;
        let value = thermal_information(con, path, (fan.id << 8) | 5)?;
        valid_fan_rpm(value)
    }

    pub fn set_fan_percent(&self, con: &WMIConnection, fan_index: usize, percent: u8) -> bool {
        let Some(path) = self.instance_path.as_deref() else {
            return false;
        };
        let Some(fan) = self.fans.get(fan_index) else {
            return false;
        };
        let clamped = percent.min(120);
        let arg = ((clamped as u32) << 16) | (fan.id << 8) | 2;
        thermal_control(con, path, arg) == Some(0)
    }

    pub fn set_mode(&mut self, con: &WMIConnection, mode: ThermalMode) -> bool {
        let Some(path) = self.instance_path.clone() else {
            return false;
        };
        if mode == ThermalMode::Balanced {
            if !self.balanced_patch_checked {
                self.balanced_patch_checked = true;
                if thermal_control(con, &path, (0xA0u32 << 8) | 1) == Some(0) {
                    self.balanced_patch = Some(0xA0);
                    return true;
                }
                self.balanced_patch = None;
            } else if let Some(patch) = self.balanced_patch {
                return thermal_control(con, &path, (patch << 8) | 1) == Some(0);
            }
        }
        thermal_control(con, &path, (mode.value() << 8) | 1) == Some(0)
    }
}

/// Filter out sleeping-sensor zeros and known bogus Dell driver spikes (e.g. 255 °C).
pub(crate) fn valid_temperature(raw: u32) -> Option<i32> {
    if (1..=130).contains(&raw) {
        Some(raw as i32)
    } else {
        None
    }
}

/// Filter out sentinel RPM error values while keeping valid 0 RPM fan-stop readings.
pub(crate) fn valid_fan_rpm(raw: u32) -> Option<u32> {
    if raw <= 15_000 {
        Some(raw)
    } else {
        None
    }
}

pub fn connect() -> WMIResult<WMIConnection> {
    WMIConnection::with_namespace_path("ROOT\\WMI")
}

#[cfg(test)]
mod tests {
    use super::{valid_fan_rpm, valid_temperature};

    #[test]
    fn filters_bogus_sensor_temperatures() {
        assert_eq!(valid_temperature(0), None);
        assert_eq!(valid_temperature(255), None);
        assert_eq!(valid_temperature(0xFFFF), None);
        assert_eq!(valid_temperature(65), Some(65));
        assert_eq!(valid_temperature(130), Some(130));
    }

    #[test]
    fn filters_bogus_fan_rpm_but_allows_zero_stop() {
        assert_eq!(valid_fan_rpm(0), Some(0));
        assert_eq!(valid_fan_rpm(3200), Some(3200));
        assert_eq!(valid_fan_rpm(0xFFFF), None);
    }
}
