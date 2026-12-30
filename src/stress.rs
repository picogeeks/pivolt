use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

/// Built-in multi-core CPU load generator for testing cooling curves and power limits.
#[derive(Default)]
pub struct StressRunner {
    stop_flag: Option<Arc<AtomicBool>>,
    handles: Vec<JoinHandle<()>>,
    active: bool,
    simulated_only: bool,
}

impl StressRunner {
    pub fn new(simulated_only: bool) -> Self {
        Self {
            stop_flag: None,
            handles: Vec::new(),
            active: false,
            simulated_only,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn toggle(&mut self) -> bool {
        if self.active {
            self.stop();
            false
        } else {
            self.start();
            true
        }
    }

    pub fn start(&mut self) {
        if self.active {
            return;
        }
        self.active = true;
        if self.simulated_only {
            return;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let workers = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .max(1);
        for _ in 0..workers {
            let flag = Arc::clone(&stop);
            let handle = thread::spawn(move || {
                let mut x = 1.000_001_f64;
                while !flag.load(Ordering::Relaxed) {
                    for _ in 0..2048 {
                        x = (x * 1.000_001 + 1.0).sqrt();
                        if x > 1e12 {
                            x = 1.000_001;
                        }
                    }
                    std::hint::black_box(x);
                }
            });
            self.handles.push(handle);
        }
        self.stop_flag = Some(stop);
    }

    pub fn stop(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
        self.active = false;
    }
}

impl Drop for StressRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_runner_toggles_cleanly() {
        let mut runner = StressRunner::new(true);
        assert!(!runner.is_active());
        assert!(runner.toggle());
        assert!(runner.is_active());
        assert!(!runner.toggle());
        assert!(!runner.is_active());
    }
}
