pub mod linux;
pub mod macos;
pub mod pi5;
pub mod sysfs;
pub mod vcio;

use crate::model::{BackendError, TelemetryBackend};
use crate::sim::DemoBackend;

/// Opens the best native telemetry backend for the current host, or `DemoBackend` when requested.
///
/// Resolution order:
/// 1. `--demo` -> `DemoBackend`
/// 2. Raspberry Pi 5 / Pi 500 / CM5 -> `Pi5Backend` (direct `/dev/vcio` mailbox + sysfs)
/// 3. Generic Linux -> `LinuxBackend` (RAPL, hwmon, power_supply, cpufreq, PCIe)
/// 4. macOS -> `MacOsBackend` (`sysctl` + `AppleSmartBattery` + thermal state)
pub fn open_backend(
    force_demo: bool,
    demo_warn: bool,
) -> Result<Box<dyn TelemetryBackend>, BackendError> {
    if force_demo {
        return Ok(Box::new(DemoBackend::new(demo_warn)));
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(model) = pi5::detect_pi5() {
            match pi5::Pi5Backend::open(model) {
                Ok(pi) => return Ok(Box::new(pi)),
                Err(err) if err.is_permission_denied() => return Err(err),
                Err(_) => {
                    // Fallback to generic Linux sysfs/hwmon if /dev/vcio is absent (e.g. mainline kernel).
                    return Ok(Box::new(linux::LinuxBackend::open()));
                }
            }
        }
        Ok(Box::new(linux::LinuxBackend::open()))
    }

    #[cfg(target_os = "macos")]
    {
        Ok(Box::new(macos::MacOsBackend::open()))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Ok(Box::new(DemoBackend::new(demo_warn)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PlatformKind;

    #[test]
    fn open_backend_supports_demo_and_native_host() {
        let mut demo = open_backend(true, false).unwrap();
        let snap = demo.read().unwrap();
        assert_eq!(snap.capabilities.platform, PlatformKind::Demo);

        let mut native = open_backend(false, false).unwrap();
        let native_snap = native.read().unwrap();
        assert!(!native_snap.board_model.is_empty());
        assert!(!native_snap.is_demo);
    }
}
