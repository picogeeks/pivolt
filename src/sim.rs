use std::time::Instant;

use chrono::Utc;

use crate::model::{
    BackendError, Capabilities, CurveStep, FanMode, PlatformKind, PowerRail, Snapshot,
    TelemetryBackend,
};
use crate::parsers::{
    PREFERRED_GOVERNORS, default_pi5_thermal_curve, next_governor, pi5_rail_label,
};

/// Simulated Raspberry Pi 5 telemetry backend for `--demo` / `--demo-warn` previews.
/// Responds dynamically to governor changes, manual PWM duty, and built-in CPU stress.
pub struct DemoBackend {
    demo_warn: bool,
    start: Instant,
    fan_mode: FanMode,
    manual_pwm_pct: u8,
    fan_touched: bool,
    initial_gov: String,
    current_gov: String,
    gov_touched: bool,
    stress_active: bool,
    curve_steps: Vec<CurveStep>,
    rng_state: u64,
}

impl DemoBackend {
    pub fn new(demo_warn: bool) -> Self {
        Self {
            demo_warn,
            start: Instant::now(),
            fan_mode: FanMode::Auto,
            manual_pwm_pct: 45,
            fan_touched: false,
            initial_gov: "schedutil".to_string(),
            current_gov: "schedutil".to_string(),
            gov_touched: false,
            stress_active: false,
            curve_steps: default_pi5_thermal_curve(),
            rng_state: 0x517c_c1b7_2722_0a95,
        }
    }

    fn next_unit_noise(&mut self) -> f64 {
        // Lightweight deterministic-ish xorshift64* noise in [-0.5, 0.5]
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        let v = x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11;
        (v as f64 / ((1u64 << 53) as f64)) - 0.5
    }
}

impl TelemetryBackend for DemoBackend {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            platform: PlatformKind::Demo,
            total_power: true,
            power_rails: true,
            rail_va: true,
            ext5v_usb_pd: true,
            cpu_temp: true,
            pmic_temp: true,
            nvme_temp: true,
            extra_temps: false,
            cpu_freq: true,
            gpu_freq: true,
            cpu_governor: true,
            cpu_governor_write: true,
            fan_rpm: true,
            fan_pwm_read: true,
            fan_pwm_write: true,
            thermal_curve: true,
            health_flags: true,
            thermal_pressure: false,
            pcie_gen: true,
            battery: false,
        }
    }

    fn read(&mut self) -> Result<Snapshot, BackendError> {
        let t = self.start.elapsed().as_secs_f64();
        let mut load =
            0.34 + 0.32 * (t * 0.4).sin() + 0.16 * (t * 1.6).sin() + self.next_unit_noise() * 0.06;
        load = load.clamp(0.05, 1.0);

        let mut arm_freq_hz = ((1.5 + 0.9 * load) * 1e9) as u64;
        match self.current_gov.as_str() {
            "powersave" => {
                arm_freq_hz = 1_500_000_000;
                load *= 0.65;
            }
            "performance" => {
                arm_freq_hz = 2_400_000_000;
                load = (load * 1.15 + 0.15).min(1.0);
            }
            _ => {}
        }

        if self.stress_active {
            load = (0.90 + self.next_unit_noise() * 0.08).clamp(0.85, 1.0);
            arm_freq_hz = 2_400_000_000;
        }

        let cpu_temp = 43.0 + 31.0 * load;
        let fan_pwm = match self.fan_mode {
            FanMode::Auto => {
                let mut duty = 0u8;
                for step in &self.curve_steps {
                    if cpu_temp >= step.min_temp {
                        duty = step.duty_pct;
                    }
                }
                duty
            }
            FanMode::Manual => self.manual_pwm_pct,
            FanMode::Unavailable => 0,
        };

        let fan_rpm = if fan_pwm > 0 {
            let jitter = (self.next_unit_noise() * 40.0) as i32;
            ((fan_pwm as f64 * 44.0) as i32 + jitter).max(0) as u32
        } else {
            0
        };

        let specs: [(&str, f64, f64); 12] = [
            ("VDD_CORE", 0.72 + 0.16 * load, 0.85 + 5.10 * load),
            ("DDR_VDD2", 1.10, 0.36 + 0.62 * load),
            ("3V3_SYS", 3.31, 0.22 + 0.18 * load),
            ("1V1_SYS", 1.10, 0.33 + 0.26 * load),
            ("0V8_SW", 0.80, 0.39 + 0.31 * load),
            ("1V8_SYS", 1.80, 0.17 + 0.09 * load),
            ("3V7_WL_SW", 3.70, 0.05 + 0.14 * (t * 0.85).sin().abs()),
            ("DDR_VDDQ", 0.60, 0.07 + 0.11 * load),
            ("HDMI", 5.01, 0.035),
            ("0V8_AON", 0.80, 0.012),
            ("3V3_ADC", 3.30, 0.002),
            ("3V3_DAC", 3.30, 0.001),
        ];

        let mut rails = Vec::with_capacity(specs.len());
        for (name, v, a) in specs {
            let volts = v + self.next_unit_noise() * 0.004;
            let amps = (a + self.next_unit_noise() * 0.01).max(0.0);
            rails.push(PowerRail::from_va(name, pi5_rail_label(name), volts, amps));
        }
        let total_watts: f64 = rails.iter().map(|r| r.watts).sum();

        let (max_current_ma, throttled_raw, ext5v) = if self.demo_warn {
            (
                3000,
                0x50000u64,
                4.92 - 0.14 * load + self.next_unit_noise() * 0.01,
            )
        } else {
            (
                5000,
                0u64,
                5.12 - 0.14 * load + self.next_unit_noise() * 0.01,
            )
        };

        Ok(Snapshot {
            timestamp: Utc::now(),
            board_model: "Raspberry Pi 5 (Simulated)".to_string(),
            is_demo: true,
            capabilities: self.capabilities(),
            total_watts: Some(total_watts),
            rails,
            ext5v_volts: Some(ext5v),
            max_current_ma: Some(max_current_ma),
            cpu_freq_hz: Some(arm_freq_hz),
            gpu_freq_hz: Some(((500.0 + 410.0 * load) * 1e6) as u64),
            cpu_governor: Some(self.current_gov.clone()),
            cpu_temp_c: Some(cpu_temp),
            pmic_temp_c: Some(40.0 + 15.0 * load),
            nvme_temp_c: Some(41.0 + 18.0 * load),
            extra_temps: Vec::new(),
            pcie_gen: Some("Gen 3".to_string()),
            throttled_raw: Some(throttled_raw),
            thermal_pressure: None,
            fan_rpm: Some(fan_rpm),
            fan_pwm_pct: Some(fan_pwm),
            fan_mode: self.fan_mode,
            curve_steps: self.curve_steps.clone(),
            battery: None,
        })
    }

    fn set_fan(&mut self, mode: FanMode, pwm_pct: u8) -> Result<(), BackendError> {
        let clamped = pwm_pct.min(100);
        self.fan_mode = mode;
        self.manual_pwm_pct = clamped;
        if mode == FanMode::Manual {
            self.fan_touched = true;
        }
        Ok(())
    }

    fn fan_state(&self) -> (FanMode, u8) {
        (self.fan_mode, self.manual_pwm_pct)
    }

    fn fan_touched(&self) -> bool {
        self.fan_touched
    }

    fn available_governors(&self) -> Vec<String> {
        PREFERRED_GOVERNORS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    }

    fn default_governor(&self) -> Option<String> {
        Some(self.initial_gov.clone())
    }

    fn initial_governor(&self) -> Option<String> {
        Some(self.initial_gov.clone())
    }

    fn current_governor(&self) -> Option<String> {
        Some(self.current_gov.clone())
    }

    fn cycle_governor(&mut self) -> Result<String, BackendError> {
        let avail = self.available_governors();
        let next = next_governor(&self.current_gov, &avail)
            .ok_or_else(|| BackendError::Unsupported("no available governors".to_string()))?;
        self.current_gov = next.clone();
        self.gov_touched = self.current_gov != self.initial_gov;
        Ok(next)
    }

    fn set_governor(&mut self, name: &str) -> Result<(), BackendError> {
        if !self.has_governor(name) {
            return Err(BackendError::InvalidInput(format!(
                "unknown governor '{name}'"
            )));
        }
        self.current_gov = name.to_string();
        self.gov_touched = self.current_gov != self.initial_gov;
        Ok(())
    }

    fn governor_modified(&self) -> (bool, Option<String>, Option<String>) {
        let modified = self.gov_touched && self.current_gov != self.initial_gov;
        (
            modified,
            Some(self.initial_gov.clone()),
            Some(self.current_gov.clone()),
        )
    }

    fn curve_steps(&self) -> &[CurveStep] {
        &self.curve_steps
    }

    fn set_stress_active(&mut self, active: bool) {
        self.stress_active = active;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_backend_reads_and_responds_to_stress_and_warn() {
        let mut normal = DemoBackend::new(false);
        let snap1 = normal.read().unwrap();
        assert!(snap1.is_demo);
        assert_eq!(snap1.max_current_ma, Some(5000));
        assert_eq!(snap1.throttled_raw, Some(0));
        assert_eq!(snap1.rails.len(), 12);

        normal.set_stress_active(true);
        let stressed = normal.read().unwrap();
        assert!(stressed.effective_total_watts().unwrap() > 7.5);
        assert_eq!(stressed.cpu_freq_hz, Some(2_400_000_000));

        let mut warn = DemoBackend::new(true);
        let warn_snap = warn.read().unwrap();
        assert_eq!(warn_snap.max_current_ma, Some(3000));
        assert_eq!(warn_snap.throttled_raw, Some(0x50000));
        assert!(warn_snap.has_psu_cap_warning());
    }

    #[test]
    fn demo_backend_fan_and_governor_controls() {
        let mut demo = DemoBackend::new(false);
        demo.set_fan(FanMode::Manual, 80).unwrap();
        assert_eq!(demo.fan_state(), (FanMode::Manual, 80));
        assert!(demo.fan_touched());

        let next = demo.cycle_governor().unwrap();
        assert_eq!(next, "powersave");
        assert!(demo.governor_modified().0);
        demo.restore_governor().unwrap();
        assert!(!demo.governor_modified().0);
    }
}
