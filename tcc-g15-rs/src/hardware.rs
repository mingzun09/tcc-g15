//! CPU / GPU model names for the two fan cards.

use serde::Deserialize;
use wmi::WMIConnection;

#[derive(Deserialize)]
#[serde(rename = "Win32_Processor")]
struct Processor {
    #[serde(rename = "Name")]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename = "Win32_VideoController")]
struct VideoController {
    #[serde(rename = "Name")]
    name: Option<String>,
    #[serde(rename = "AdapterRAM")]
    adapter_ram: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename = "Win32_VideoController")]
struct VideoControllerName {
    #[serde(rename = "Name")]
    name: Option<String>,
}

pub fn detect() -> (Option<String>, Option<String>) {
    let Ok(cim) = WMIConnection::new() else {
        return (None, None);
    };

    let cpu = cim
        .raw_query::<Processor>("SELECT Name FROM Win32_Processor")
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .and_then(|row| row.name)
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());

    let gpu = if let Ok(rows) =
        cim.raw_query::<VideoController>("SELECT Name, AdapterRAM FROM Win32_VideoController")
    {
        rows.into_iter()
            .max_by_key(|row| row.adapter_ram.unwrap_or(0))
            .and_then(|row| row.name)
    } else {
        cim.raw_query::<VideoControllerName>("SELECT Name FROM Win32_VideoController")
            .ok()
            .and_then(|rows| rows.into_iter().last())
            .and_then(|row| row.name)
    }
    .map(|name| name.trim().to_string())
    .filter(|name| !name.is_empty());

    (cpu, gpu)
}
