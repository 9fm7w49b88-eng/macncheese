//! Bounded present-to-present latency histogram. No per-frame allocation,
//! sorting, logging, or GPU synchronization.
use std::time::Duration;

const BINS: usize = 512;

pub(super) struct FramePacing {
    bins: [u32; BINS],
    samples: u64,
    worst_ns: u64,
    over_33: u64,
    over_50: u64,
    over_100: u64,
}

impl Default for FramePacing {
    fn default() -> Self {
        Self { bins: [0; BINS], samples: 0, worst_ns: 0, over_33: 0, over_50: 0, over_100: 0 }
    }
}

impl FramePacing {
    pub(super) fn record(&mut self, delta: Duration) {
        let ns = delta.as_nanos().min(u64::MAX as u128) as u64;
        let bin = (ns.div_ceil(1_000_000)).min((BINS - 1) as u64) as usize;
        self.bins[bin] = self.bins[bin].saturating_add(1);
        self.samples += 1;
        self.worst_ns = self.worst_ns.max(ns);
        self.over_33 += u64::from(ns > 33_333_333);
        self.over_50 += u64::from(ns > 50_000_000);
        self.over_100 += u64::from(ns > 100_000_000);
    }

    fn percentile_ms(&self, percent: u64) -> u64 {
        let rank = (self.samples * percent).div_ceil(100).max(1);
        let mut seen = 0u64;
        for (ms, &count) in self.bins.iter().enumerate() {
            seen += u64::from(count);
            if seen >= rank {
                // An overflow bin is reported as a lower bound.
                return ms as u64;
            }
        }
        0
    }

    #[cfg(windows)]
    pub(super) fn report(&mut self, frame: u64) {
        if self.samples == 0 { return; }
        tracing::info!(
            frame,
            samples = self.samples,
            p50_ms = self.percentile_ms(50),
            p95_ms = self.percentile_ms(95),
            p99_ms = self.percentile_ms(99),
            worst_ms = format_args!("{:.2}", self.worst_ns as f64 / 1e6),
            over_33_ms = self.over_33,
            over_50_ms = self.over_50,
            over_100_ms = self.over_100,
            "metal frame pacing"
        );
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_stall_counts() {
        let mut pacing = FramePacing::default();
        for _ in 0..95 { pacing.record(Duration::from_millis(20)); }
        for _ in 0..4 { pacing.record(Duration::from_millis(60)); }
        pacing.record(Duration::from_millis(200));
        assert_eq!(pacing.percentile_ms(50), 20);
        assert_eq!(pacing.percentile_ms(95), 20);
        assert_eq!(pacing.percentile_ms(99), 60);
        assert_eq!((pacing.over_33, pacing.over_50, pacing.over_100), (5, 5, 1));
        assert_eq!(pacing.worst_ns, 200_000_000);
    }

    #[test]
    fn overflow_and_rounding() {
        let mut pacing = FramePacing::default();
        pacing.record(Duration::from_micros(16_667));
        pacing.record(Duration::from_secs(2));
        assert_eq!(pacing.percentile_ms(50), 17);
        assert_eq!(pacing.percentile_ms(99), 511);
        assert_eq!(pacing.worst_ns, 2_000_000_000);
    }
}
