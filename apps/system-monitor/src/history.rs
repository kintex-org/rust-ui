//! The last minutes of CPU, memory and load.

use std::collections::VecDeque;
use std::time::Duration;

/// How far the charts look back.
pub(crate) const WINDOW: Duration = Duration::from_secs(5 * 60);

/// One of the charted values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Metric {
    /// Share of the whole machine, 0 to 100.
    Cpu,
    /// Used memory in bytes.
    Memory,
    /// One-minute load average.
    Load,
}

/// The values of one sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Point {
    /// Time since sampling started.
    pub at: Duration,
    pub cpu: Option<f32>,
    pub memory: u64,
    pub load: Option<f64>,
    /// Nothing was measured between this point and the one before.
    pub gap: bool,
}

impl Point {
    /// The value of one metric, `None` when it was not measured.
    pub(crate) fn value(&self, metric: Metric) -> Option<f64> {
        match metric {
            Metric::Cpu => self.cpu.map(f64::from),
            Metric::Memory => Some(self.memory as f64),
            Metric::Load => self.load,
        }
    }
}

/// Latest, average and highest value of the points in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stats {
    pub latest: f64,
    pub average: f64,
    pub peak: f64,
}

/// A ring buffer over [`WINDOW`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct History {
    points: VecDeque<Point>,
}

impl History {
    /// Appends a point and drops the ones that left the window.
    pub(crate) fn push(&mut self, point: Point) {
        self.points.push_back(point);
        while self
            .points
            .front()
            .is_some_and(|first| point.at.saturating_sub(first.at) > WINDOW)
        {
            self.points.pop_front();
        }
    }

    pub(crate) fn points(&self) -> impl DoubleEndedIterator<Item = &Point> + ExactSizeIterator {
        self.points.iter()
    }

    pub(crate) fn len(&self) -> usize {
        self.points.len()
    }

    pub(crate) fn get(&self, index: usize) -> Option<&Point> {
        self.points.get(index)
    }

    pub(crate) fn latest(&self) -> Option<&Point> {
        self.points.back()
    }

    /// The statistics of one metric, `None` without any measured value.
    pub(crate) fn stats(&self, metric: Metric) -> Option<Stats> {
        let mut count = 0_u32;
        let (mut sum, mut peak, mut latest) = (0.0, 0.0_f64, 0.0);
        for value in self.points.iter().filter_map(|point| point.value(metric)) {
            count += 1;
            sum += value;
            peak = peak.max(value);
            latest = value;
        }
        (count > 0).then(|| Stats {
            latest,
            average: sum / f64::from(count),
            peak,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(second: u64, cpu: Option<f32>) -> Point {
        Point {
            at: Duration::from_secs(second),
            cpu,
            ..Point::default()
        }
    }

    #[test]
    fn the_buffer_keeps_only_the_window() {
        let mut history = History::default();
        for second in (0..=600).step_by(2) {
            history.push(point(second, Some(1.0)));
        }
        assert_eq!(history.len(), 151);
        let first = history.get(0).expect("first").at;
        assert_eq!(first, Duration::from_secs(300));
    }

    #[test]
    fn statistics_skip_missing_values() {
        let mut history = History::default();
        history.push(point(0, None));
        assert_eq!(history.stats(Metric::Cpu), None);
        assert_eq!(history.stats(Metric::Load), None);
        history.push(point(1, Some(30.0)));
        history.push(point(2, Some(10.0)));
        assert_eq!(
            history.stats(Metric::Cpu),
            Some(Stats {
                latest: 10.0,
                average: 20.0,
                peak: 30.0
            })
        );
    }
}
