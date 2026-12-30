use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::Path;

use serde::Serialize;

use crate::model::{PowerRail, Snapshot};

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[derive(Debug, Serialize)]
pub struct JsonRail {
    pub name: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amps: Option<f64>,
    pub watts: f64,
}

impl From<&PowerRail> for JsonRail {
    fn from(r: &PowerRail) -> Self {
        Self {
            name: r.name.clone(),
            label: r.label.clone(),
            volts: r.volts.map(round4),
            amps: r.amps.map(round4),
            watts: round4(r.watts),
        }
    }
}

#[derive(Debug, Serialize)]
struct JsonSnapshot<'a> {
    timestamp: String,
    platform: &'static str,
    board_model: &'a str,
    is_demo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ext5v_volts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_current_ma: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_freq_hz: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gpu_freq_hz: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_governor: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pmic_temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nvme_temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    extra_temps: Vec<(&'a str, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pcie_gen: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    throttled_raw: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    throttled_hex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thermal_pressure: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fan_rpm: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fan_pwm_pct: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fan_mode: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    battery: Option<&'a crate::model::BatteryInfo>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rails: Vec<JsonRail>,
}

pub fn snapshot_to_json(snap: &Snapshot) -> Result<String, serde_json::Error> {
    let mut rails: Vec<JsonRail> = snap.rails.iter().map(JsonRail::from).collect();
    rails.sort_by(|a, b| a.name.cmp(&b.name));

    let payload = JsonSnapshot {
        timestamp: snap.timestamp.to_rfc3339(),
        platform: snap.capabilities.platform.display_name(),
        board_model: &snap.board_model,
        is_demo: snap.is_demo,
        total_watts: snap.effective_total_watts().map(round4),
        ext5v_volts: snap.ext5v_volts.map(round4),
        max_current_ma: snap.max_current_ma,
        cpu_freq_hz: snap.cpu_freq_hz,
        gpu_freq_hz: snap.gpu_freq_hz,
        cpu_governor: snap.cpu_governor.as_deref(),
        cpu_temp_c: snap.cpu_temp_c.map(round2),
        pmic_temp_c: snap.pmic_temp_c.map(round2),
        nvme_temp_c: snap.nvme_temp_c.map(round2),
        extra_temps: snap
            .extra_temps
            .iter()
            .map(|t| (t.label.as_str(), round2(t.temp_c)))
            .collect(),
        pcie_gen: snap.pcie_gen.as_deref(),
        throttled_raw: snap.throttled_raw,
        throttled_hex: snap.throttled_raw.map(|v| format!("0x{v:x}")),
        thermal_pressure: snap.thermal_pressure.as_deref(),
        fan_rpm: snap.fan_rpm,
        fan_pwm_pct: snap.fan_pwm_pct,
        fan_mode: snap
            .capabilities
            .has_any_fan()
            .then(|| snap.fan_mode.as_str()),
        battery: snap.battery.as_ref(),
        rails,
    };
    serde_json::to_string_pretty(&payload)
}

pub struct CsvLogger {
    writer: csv::Writer<File>,
    rail_order: Option<Vec<String>>,
}

impl CsvLogger {
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::create(path)?;
        Ok(Self {
            writer: csv::Writer::from_writer(file),
            rail_order: None,
        })
    }

    pub fn write(&mut self, snap: &Snapshot) -> io::Result<()> {
        let rail_map: HashMap<&str, f64> = snap
            .rails
            .iter()
            .map(|r| (r.name.as_str(), r.watts))
            .collect();

        if self.rail_order.is_none() {
            let mut order: Vec<String> = snap.rails.iter().map(|r| r.name.clone()).collect();
            order.sort();

            let mut header: Vec<String> = vec![
                "timestamp",
                "platform",
                "total_watts",
                "ext5v_volts",
                "max_current_ma",
                "cpu_temp_c",
                "pmic_temp_c",
                "nvme_temp_c",
                "cpu_hz",
                "gpu_hz",
                "cpu_governor",
                "fan_rpm",
                "fan_pwm_pct",
                "fan_mode",
                "throttled_hex",
                "battery_pct",
                "battery_watts",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            for name in &order {
                header.push(format!("rail_{name}_w"));
            }
            self.writer
                .write_record(&header)
                .map_err(io::Error::other)?;
            self.rail_order = Some(order);
        }

        let fmt_opt_f = |v: Option<f64>, prec: usize| -> String {
            v.map(|x| format!("{x:.prec$}")).unwrap_or_default()
        };

        let mut row: Vec<String> = vec![
            snap.timestamp.to_rfc3339(),
            snap.capabilities.platform.display_name().to_string(),
            fmt_opt_f(snap.effective_total_watts(), 4),
            fmt_opt_f(snap.ext5v_volts, 3),
            snap.max_current_ma
                .map(|v| v.to_string())
                .unwrap_or_default(),
            fmt_opt_f(snap.cpu_temp_c, 2),
            fmt_opt_f(snap.pmic_temp_c, 2),
            fmt_opt_f(snap.nvme_temp_c, 2),
            snap.cpu_freq_hz.map(|v| v.to_string()).unwrap_or_default(),
            snap.gpu_freq_hz.map(|v| v.to_string()).unwrap_or_default(),
            snap.cpu_governor.clone().unwrap_or_default(),
            snap.fan_rpm.map(|v| v.to_string()).unwrap_or_default(),
            snap.fan_pwm_pct.map(|v| v.to_string()).unwrap_or_default(),
            if snap.capabilities.has_any_fan() {
                snap.fan_mode.as_str().to_string()
            } else {
                String::new()
            },
            snap.throttled_raw
                .map(|v| format!("0x{v:x}"))
                .unwrap_or_default(),
            snap.battery
                .as_ref()
                .and_then(|b| b.percent)
                .map(|v| v.to_string())
                .unwrap_or_default(),
            fmt_opt_f(snap.battery.as_ref().and_then(|b| b.watts), 4),
        ];

        if let Some(order) = &self.rail_order {
            for name in order {
                let w = rail_map.get(name.as_str()).copied().unwrap_or(0.0);
                row.push(format!("{w:.4}"));
            }
        }

        self.writer.write_record(&row).map_err(io::Error::other)?;
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TelemetryBackend;
    use crate::sim::DemoBackend;

    #[test]
    fn snapshot_json_and_csv_export() {
        let mut demo = DemoBackend::new(false);
        let snap = demo.read().unwrap();

        let json_str = snapshot_to_json(&snap).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert!(parsed.get("total_watts").is_some());
        assert!(parsed.get("rails").unwrap().as_array().unwrap().len() == 12);

        let path = std::env::temp_dir().join("pivolt-export-test.csv");
        {
            let mut logger = CsvLogger::create(&path).unwrap();
            logger.write(&snap).unwrap();
        }
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("timestamp,platform,total_watts,"));
        let _ = std::fs::remove_file(&path);
    }
}
