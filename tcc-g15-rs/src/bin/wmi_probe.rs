use tcc_g15_rs::awcc::Awcc;
use tcc_g15_rs::battery::BatteryReader;

fn main() {
    let con = match tcc_g15_rs::battery::connect() {
        Ok(con) => con,
        Err(err) => {
            eprintln!("WMI connect failed: {err:?}");
            std::process::exit(1);
        }
    };
    let mut reader = BatteryReader::new();
    let snapshot = reader.read(&con);
    println!(
        "battery: {}",
        serde_json::to_string_pretty(&snapshot).unwrap_or_default()
    );
    println!("hardware: {:?}", tcc_g15_rs::hardware::detect());

    let mut awcc = Awcc::discover(&con);
    println!("fans: {:?}", awcc.fans);
    println!(
        "set Balanced: {}",
        awcc.set_mode(&con, tcc_g15_rs::awcc::ThermalMode::Balanced)
    );
    for (index, fan) in awcc.fans.iter().enumerate() {
        println!(
            "fan {index} id={} temp={:?} rpm={:?}",
            fan.id,
            awcc.temperature(&con, index),
            awcc.fan_rpm(&con, index)
        );
    }
}
