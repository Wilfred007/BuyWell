use log::info;
use std::time::{Duration, Instant};

/// A simple performance timer for monitoring operation durations
pub struct PerformanceTimer {
    start: Instant,
    operation: String,
}

impl PerformanceTimer {
    pub fn new(operation: &str) -> Self {
        info!("Starting operation: {}", operation);
        Self {
            start: Instant::now(),
            operation: operation.to_string(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    pub fn log_elapsed(&self) {
        let elapsed = self.elapsed();
        info!(
            "Operation '{}' completed in {:.2}ms",
            self.operation,
            elapsed.as_millis()
        );
    }

    pub fn checkpoint(&self, checkpoint_name: &str) {
        let elapsed = self.elapsed();
        info!(
            "Operation '{}' checkpoint '{}': {:.2}ms",
            self.operation,
            checkpoint_name,
            elapsed.as_millis()
        );
    }
}

impl Drop for PerformanceTimer {
    fn drop(&mut self) {
        self.log_elapsed();
    }
}

/// Macro for easy performance timing
#[macro_export]
macro_rules! time_operation {
    ($operation:expr, $code:block) => {{
        let _timer = $crate::utils::performance::PerformanceTimer::new($operation);
        $code
    }};
}
