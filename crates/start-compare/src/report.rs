//! What the measured times say.

use std::fmt;

const ENOUGH: usize = 20;

#[derive(Debug, PartialEq)]
pub struct Report {
    pub median: u32,
    pub p95: u32,
    pub count: usize,
}

impl Report {
    /// Times that were really measured, never something between two of them.
    pub fn of(starts: &[u32]) -> Report {
        let mut sorted = starts.to_vec();
        sorted.sort_unstable();
        let within = |percent: usize| {
            let place = (sorted.len() * percent).div_ceil(100);
            sorted.get(place.saturating_sub(1)).copied().unwrap_or(0)
        };
        Report {
            median: within(50),
            p95: within(95),
            count: sorted.len(),
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.count < ENOUGH {
            return write!(f, "{} starts: too few to compare", self.count);
        }
        write!(
            f,
            "{} starts: median {} ms, 95% within {} ms",
            self.count, self.median, self.p95
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_known_times() {
        // 100, 110, … 390, in another order.
        let starts: Vec<u32> = (0..30).map(|n| 100 + 10 * (n * 7 % 30)).collect();
        let report = Report::of(&starts);
        assert_eq!(
            report,
            Report {
                median: 240,
                p95: 380,
                count: 30
            }
        );
        assert_eq!(
            report.to_string(),
            "30 starts: median 240 ms, 95% within 380 ms"
        );
    }

    #[test]
    fn few_starts_say_nothing() {
        let text = |count: usize| Report::of(&vec![300; count]).to_string();
        assert_eq!(text(0), "0 starts: too few to compare");
        assert_eq!(text(19), "19 starts: too few to compare");
        assert!(text(20).contains("median 300 ms"));
    }
}
