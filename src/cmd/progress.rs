use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

/// A progress bar for the iterative-deepening search, drawn in place on
/// stderr.
///
/// The estimate comes from the position's own measurements: the cost of each
/// completed depth, and the growth ratio between the last two. The predicted
/// total is the work required to exhaust `max_ply`, which is the user's
/// declared budget and, where no mate exists, literally what the search does.
/// The fraction is clamped to 99% until the search returns, so the bar never
/// shows completion while still working.
///
/// Drawing happens only when stderr is a terminal, to keep piped and logged
/// output clean, and is throttled to about ten redraws per second so a fast
/// search does not spend its time writing escape sequences.
pub struct Progress {
    label: String,
    max_ply: usize,
    completed: Vec<(usize, Duration)>,
    current_depth: Option<usize>,
    started: Instant,
    last_draw: Option<Instant>,
    enabled: bool,
}

/// A prediction for the search: the estimated total duration, the fraction of
/// it already elapsed, clamped below completion, and the estimated time
/// remaining, floored at zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prediction {
    pub predicted_total: Duration,
    pub fraction: f64,
    pub remaining: Duration,
}

/// An estimated total with no fraction or remaining time, offered only after
/// two depths have completed and the growth ratio is known.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub predicted_total: Duration,
}

impl Progress {
    /// Creates a progress bar for a search bounded by `max_ply`, starting its
    /// clock at `started`. Drawing is enabled only when stderr is a terminal.
    pub fn new(label: impl Into<String>, max_ply: usize, started: Instant) -> Self {
        Self {
            label: label.into(),
            max_ply,
            completed: Vec::new(),
            current_depth: None,
            started,
            last_draw: None,
            enabled: std::io::stderr().is_terminal(),
        }
    }

    /// Disables all drawing. The bar becomes a no-op.
    pub fn disable(&mut self) {
        self.enabled = false;
    }

    /// Reports that the search at `depth` has begun.
    pub fn depth_started(&mut self, depth: usize) {
        self.current_depth = Some(depth);
        self.draw(true);
    }

    /// Reports that the search at `depth` completed in `elapsed`.
    pub fn depth_finished(&mut self, depth: usize, elapsed: Duration) {
        self.completed.push((depth, elapsed));
        self.draw(false);
    }

    /// Clears the bar and prints a final summary with the real measured
    /// elapsed time, leaving no half-drawn line behind.
    pub fn finish(&mut self) {
        if !self.enabled {
            return;
        }
        let elapsed = self.started.elapsed();
        let _ = write!(std::io::stderr(), "\r\x1b[K");
        let _ = std::io::stderr().flush();
        eprintln!("{} finished in {}", self.label, format_duration(elapsed));
    }

    /// The growth ratio between the last two completed depths, or `None` until
    /// two depths have completed.
    pub fn ratio(&self) -> Option<f64> {
        let (last, rest) = self.completed.split_last()?;
        let prev = rest.last()?;
        let prev_secs = prev.1.as_secs_f64();
        if prev_secs <= 0.0 {
            return None;
        }
        Some(last.1.as_secs_f64() / prev_secs)
    }

    /// The predicted total work to exhaust `max_ply`, or `None` until two
    /// depths have completed.
    pub fn estimate(&self) -> Option<Estimate> {
        let ratio = self.ratio()?;
        let last = *self.completed.last()?;
        let mut total: f64 = self.completed.iter().map(|(_, d)| d.as_secs_f64()).sum();
        let mut next = last.1.as_secs_f64();
        let remaining_depths = self.max_ply.saturating_sub(last.0) / 2;
        for _ in 0..remaining_depths {
            next *= ratio;
            total += next;
        }
        Some(Estimate {
            predicted_total: Duration::from_secs_f64(total),
        })
    }

    /// The current prediction, or `None` until two depths have completed.
    pub fn prediction(&self) -> Option<Prediction> {
        let estimate = self.estimate()?;
        let elapsed = self.started.elapsed().as_secs_f64();
        let total_secs = estimate.predicted_total.as_secs_f64();
        let fraction = if total_secs <= 0.0 {
            0.0
        } else {
            (elapsed / total_secs).min(0.99)
        };
        let remaining_secs = (total_secs - elapsed).max(0.0);
        Some(Prediction {
            predicted_total: estimate.predicted_total,
            fraction,
            remaining: Duration::from_secs_f64(remaining_secs),
        })
    }

    fn draw(&mut self, force: bool) {
        if !self.enabled {
            return;
        }
        if !force {
            if let Some(last) = self.last_draw {
                if Instant::now().duration_since(last) < Duration::from_millis(100) {
                    return;
                }
            }
        }
        self.last_draw = Some(Instant::now());

        let line = format_line(
            &self.label,
            self.max_ply,
            self.prediction(),
            self.current_depth,
            self.completed.len(),
        );

        let _ = write!(std::io::stderr(), "\r\x1b[K{}", line);
        let _ = std::io::stderr().flush();
    }
}

fn spinner(completed_depths: usize) -> String {
    const FRAMES: [char; 4] = ['|', '/', '-', '\\'];
    let frame = FRAMES[completed_depths % 4];
    format!("[{frame}]")
}

fn format_duration(d: Duration) -> String {
    let secs = d.as_secs_f64();
    if secs < 60.0 {
        format!("{:.1} s", secs)
    } else {
        let mins = (secs / 60.0) as u64;
        let rem = secs - mins as f64 * 60.0;
        format!("{} m {:.0} s", mins, rem)
    }
}

fn format_line(
    label: &str,
    max_ply: usize,
    prediction: Option<Prediction>,
    current_depth: Option<usize>,
    completed_depths: usize,
) -> String {
    match (prediction, current_depth) {
        (Some(p), Some(depth)) => {
            let filled = (p.fraction * 30.0).round() as usize;
            let filled = filled.min(30);
            let bar = if (1..30).contains(&filled) {
                format!("{}╸{}", "━".repeat(filled), "─".repeat(30 - filled - 1))
            } else {
                format!("{}{}", "━".repeat(filled), "─".repeat(30 - filled))
            };
            format!(
                "{}  {}  {:>3}%  depth {}/{}  Remaining {}",
                label,
                bar,
                (p.fraction * 100.0).floor() as u64,
                depth,
                max_ply,
                format_duration(p.remaining)
            )
        }
        (None, Some(depth)) => format!(
            "{}  {}  depth {}/{}",
            label,
            spinner(completed_depths),
            depth,
            max_ply
        ),
        _ => format!("{}  {}", label, spinner(completed_depths)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(started: Instant) -> Progress {
        Progress::new("Finding mate positions", 15, started)
    }

    fn feed(p: &mut Progress, timings: &[(usize, u64)]) {
        for (depth, secs) in timings {
            p.depth_started(*depth);
            p.depth_finished(*depth, Duration::from_secs(*secs));
        }
    }

    #[test]
    fn no_prediction_before_two_depths() {
        let mut p = bar(Instant::now());
        assert_eq!(p.ratio(), None);
        assert_eq!(p.estimate(), None);
        assert_eq!(p.prediction(), None);
        p.depth_started(1);
        p.depth_finished(1, Duration::from_secs(1));
        assert_eq!(p.ratio(), None);
        assert_eq!(p.estimate(), None);
        assert_eq!(p.prediction(), None);
    }

    #[test]
    fn zero_elapsed_gives_zero_fraction() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2)]);
        p.started = Instant::now();
        let pred = p.prediction().expect("two depths completed");
        assert!(pred.fraction < 1e-6);
        assert!(pred.remaining >= pred.predicted_total - Duration::from_micros(1));
    }

    #[test]
    fn ratio_of_one_sums_uniform_costs() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 2), (3, 2)]);
        assert_eq!(p.ratio(), Some(1.0));
        let est = p.estimate().expect("two depths completed");
        let total = est.predicted_total.as_secs_f64();
        let expected: f64 = (1..=15).step_by(2).map(|_| 2.0).sum();
        assert!((total - expected).abs() < 1e-9);
        p.started = Instant::now();
        let pred = p.prediction().expect("prediction");
        assert!(pred.fraction < 1e-6);
        assert!(pred.remaining >= pred.predicted_total - Duration::from_micros(1));
    }

    #[test]
    fn steep_ratio_is_dominated_by_unfinished_depths() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 50)]);
        assert_eq!(p.ratio(), Some(50.0));
        let est = p.estimate().expect("two depths completed");
        let total = est.predicted_total.as_secs_f64();
        assert!(total > 1_000_000.0);
        let completed: f64 = 51.0;
        assert!(completed / total < 0.001);
    }

    #[test]
    fn fraction_is_clamped_below_one() {
        let started = Instant::now() - Duration::from_secs(1000);
        let mut p = bar(started);
        feed(&mut p, &[(1, 1), (3, 1)]);
        let pred = p.prediction().expect("prediction");
        assert_eq!(pred.fraction, 0.99);
        assert_eq!(pred.remaining, Duration::ZERO);
    }

    #[test]
    fn bar_layout_is_selected_after_two_completed_depths() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2)]);
        assert!(p.prediction().is_some());
        assert_eq!(p.current_depth, Some(3));
        let line = format_line(
            "Finding mate positions",
            15,
            p.prediction(),
            p.current_depth,
            p.completed.len(),
        );
        assert!(
            line.contains("%"),
            "bar layout must show a percentage: {line}"
        );
        assert!(
            line.contains("depth 3/15"),
            "bar layout must show the depth: {line}"
        );
        assert!(
            line.contains("Remaining"),
            "bar layout must show remaining time: {line}"
        );
        assert!(
            !line.contains("["),
            "bar layout must not show a spinner: {line}"
        );
    }

    #[test]
    fn spinner_layout_is_selected_before_two_completed_depths() {
        let mut p = bar(Instant::now());
        p.depth_started(1);
        p.depth_finished(1, Duration::from_secs(1));
        assert!(p.prediction().is_none());
        assert_eq!(p.current_depth, Some(1));
        let line = format_line(
            "Finding mate positions",
            15,
            p.prediction(),
            p.current_depth,
            p.completed.len(),
        );
        assert!(
            line.contains("depth 1/15"),
            "spinner layout must show the depth: {line}"
        );
        assert!(
            line.contains("["),
            "spinner layout must show a spinner: {line}"
        );
        assert!(
            !line.contains("%"),
            "spinner layout must not show a percentage: {line}"
        );
    }
}
