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
        let candidates: Vec<(String, Option<u64>)> = rows
            .into_iter()
            .filter_map(|row| {
                let name = row.name?.trim().to_string();
                if name.is_empty() {
                    None
                } else {
                    Some((name, row.adapter_ram))
                }
            })
            .collect();
        select_primary_gpu(&candidates)
    } else {
        let candidates: Vec<(String, Option<u64>)> = cim
            .raw_query::<VideoControllerName>("SELECT Name FROM Win32_VideoController")
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let name = row.name?.trim().to_string();
                if name.is_empty() {
                    None
                } else {
                    Some((name, None))
                }
            })
            .collect();
        select_primary_gpu(&candidates)
    };

    (cpu, gpu)
}

/// Prefer discrete GPUs over integrated and virtual adapters because WMI's
/// `AdapterRAM` is a 32-bit field that overflows/caps at 4 GB on modern GPUs.
fn select_primary_gpu(candidates: &[(String, Option<u64>)]) -> Option<String> {
    candidates
        .iter()
        .max_by_key(|(name, ram)| (gpu_priority(name), ram.unwrap_or(0)))
        .map(|(name, _)| name.clone())
}

fn gpu_priority(name: &str) -> i32 {
    let lower = name.to_ascii_lowercase();
    const VIRTUAL_MARKERS: &[&str] = &[
        "microsoft basic",
        "parsec",
        "virtual",
        "indirect",
        "citrix",
        "spacedesk",
        "idd",
        "luminon",
        "oray",
    ];
    if VIRTUAL_MARKERS.iter().any(|marker| lower.contains(marker)) {
        return 0;
    }
    const DISCRETE_MARKERS: &[&str] = &[
        "nvidia",
        "geforce",
        "rtx",
        "gtx",
        "quadro",
        "radeon rx",
        "radeon pro",
        "intel(r) arc",
        "intel arc",
    ];
    if DISCRETE_MARKERS.iter().any(|marker| lower.contains(marker)) {
        return 3;
    }
    const INTEGRATED_MARKERS: &[&str] = &[
        "intel",
        "uhd graphics",
        "iris",
        "radeon(tm) graphics",
        "vega",
    ];
    if INTEGRATED_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return 1;
    }
    2
}

#[cfg(test)]
mod tests {
    use super::select_primary_gpu;

    #[test]
    fn prefers_discrete_gpu_even_when_adapter_ram_overflows() {
        let candidates = vec![
            ("Intel(R) Iris(R) Xe Graphics".to_string(), Some(2_147_483_648)),
            (
                "NVIDIA GeForce RTX 3060 Laptop GPU".to_string(),
                Some(0), // 32-bit WMI AdapterRAM overflow
            ),
            ("Parsec Virtual Display Adapter".to_string(), Some(4_293_918_720)),
        ];
        assert_eq!(
            select_primary_gpu(&candidates).as_deref(),
            Some("NVIDIA GeForce RTX 3060 Laptop GPU")
        );
    }

    #[test]
    fn falls_back_to_integrated_over_virtual_adapter() {
        let candidates = vec![
            ("Microsoft Basic Display Adapter".to_string(), Some(0)),
            ("AMD Radeon(TM) Graphics".to_string(), Some(536_870_912)),
        ];
        assert_eq!(
            select_primary_gpu(&candidates).as_deref(),
            Some("AMD Radeon(TM) Graphics")
        );
    }
}
