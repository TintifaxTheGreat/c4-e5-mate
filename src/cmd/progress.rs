use std::io::{IsTerminal, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How often the repainter thread wakes to redraw the bar.
const REPAINT_INTERVAL: Duration = Duration::from_millis(200);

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
/// The calling thread blocks inside the search for the whole of the final
/// depth, so event callbacks alone would freeze the display exactly when it
/// matters. Instead the event methods only update shared state, and a
/// repainter thread wakes every `REPAINT_INTERVAL` to read that state and
/// redraw. The thread is the sole writer to stderr during the search;
/// [`Progress::finish`] stops and joins it before clearing the line and
/// printing the summary, so no frame can arrive after the summary.
///
/// Drawing is enabled only when stderr is a terminal, to keep piped and
/// logged output clean. The thread is started lazily on the first event, so a
/// bar that is disabled, or never receives an event, never creates one.
pub struct Progress {
    label: String,
    max_ply: usize,
    completed: Vec<(usize, Duration)>,
    current_depth: Option<usize>,
    started: Instant,
    enabled: bool,
    painter: Option<Painter>,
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

/// The state a repainter thread renders from, copied out of [`Progress`] on
/// every event so the thread can compute an up-to-date elapsed fraction while
/// the search thread is blocked.
struct Snapshot {
    label: String,
    max_ply: usize,
    completed: Vec<(usize, Duration)>,
    current_depth: Option<usize>,
    started: Instant,
    stop: bool,
}

/// Owns the repainter thread and the state it reads. Dropping or stopping it
/// signals the thread and joins it, guaranteeing that no repaint outlives the
/// owner.
struct Painter {
    shared: Arc<(Mutex<Snapshot>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl Painter {
    /// Starts a repainter thread that redraws `snapshot` every
    /// `REPAINT_INTERVAL` and whenever an update arrives.
    fn start(snapshot: Snapshot) -> Self {
        let shared = Arc::new((Mutex::new(snapshot), Condvar::new()));
        let worker = Arc::clone(&shared);
        let handle = thread::spawn(move || {
            let (lock, wake) = &*worker;
            loop {
                let guard = match lock.lock() {
                    Ok(guard) => guard,
                    Err(_) => break,
                };
                let (guard, _) = match wake.wait_timeout(guard, REPAINT_INTERVAL) {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                if guard.stop {
                    break;
                }
                let line = render_line(&guard);
                drop(guard);
                let mut stderr = std::io::stderr();
                let _ = write!(stderr, "\r\x1b[K{}", line);
                let _ = stderr.flush();
            }
        });
        Self {
            shared,
            handle: Some(handle),
        }
    }

    /// Replaces the shared snapshot and wakes the thread to redraw it.
    fn update(&self, snapshot: Snapshot) {
        let (lock, wake) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            let stop = guard.stop;
            *guard = snapshot;
            guard.stop = stop;
            wake.notify_all();
        }
    }

    /// Signals the thread to stop and joins it, waiting for any in-flight
    /// repaint to complete.
    fn stop(&mut self) {
        let (lock, wake) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.stop = true;
            wake.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Progress {
    /// Creates a progress bar for a search bounded by `max_ply`, starting its
    /// clock at `started`. Drawing is enabled only when stderr is a terminal;
    /// the repainter thread is not started until the first event.
    pub fn new(label: impl Into<String>, max_ply: usize, started: Instant) -> Self {
        Self {
            label: label.into(),
            max_ply,
            completed: Vec::new(),
            current_depth: None,
            started,
            enabled: std::io::stderr().is_terminal(),
            painter: None,
        }
    }

    /// Disables all drawing. The bar becomes a no-op and any repainter thread
    /// is stopped; because the thread starts lazily, calling this before the
    /// first event means none is ever created.
    pub fn disable(&mut self) {
        self.enabled = false;
        self.stop_painter();
    }

    /// Reports that the search at `depth` has begun.
    pub fn depth_started(&mut self, depth: usize) {
        self.current_depth = Some(depth);
        self.sync();
    }

    /// Reports that the search at `depth` completed in `elapsed`.
    pub fn depth_finished(&mut self, depth: usize, elapsed: Duration) {
        self.completed.push((depth, elapsed));
        self.sync();
    }

    /// Stops the repainter, clears the bar and prints a final summary with the
    /// real measured elapsed time, leaving no half-drawn line behind.
    pub fn finish(&mut self) {
        if !self.enabled {
            return;
        }
        self.stop_painter();
        let elapsed = self.started.elapsed();
        let _ = write!(std::io::stderr(), "\r\x1b[K");
        let _ = std::io::stderr().flush();
        eprintln!("{} finished in {}", self.label, format_duration(elapsed));
    }

    /// The growth ratio between the last two completed depths, or `None` until
    /// two depths have completed.
    #[cfg(test)]
    pub fn ratio(&self) -> Option<f64> {
        ratio_of(&self.completed)
    }

    /// The predicted total work to exhaust `max_ply`, or `None` until two
    /// depths have completed.
    #[cfg(test)]
    pub fn estimate(&self) -> Option<Estimate> {
        estimate_of(&self.completed, self.max_ply)
    }

    /// The current prediction, or `None` until two depths have completed.
    #[cfg(test)]
    pub fn prediction(&self) -> Option<Prediction> {
        prediction_of(&self.completed, self.max_ply, self.started)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            label: self.label.clone(),
            max_ply: self.max_ply,
            completed: self.completed.clone(),
            current_depth: self.current_depth,
            started: self.started,
            stop: false,
        }
    }

    fn sync(&mut self) {
        if !self.enabled {
            return;
        }
        match &self.painter {
            Some(painter) => painter.update(self.snapshot()),
            None => {
                let snapshot = self.snapshot();
                self.painter = Some(Painter::start(snapshot));
            }
        }
    }

    fn stop_painter(&mut self) {
        if let Some(mut painter) = self.painter.take() {
            painter.stop();
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.stop_painter();
    }
}

fn ratio_of(completed: &[(usize, Duration)]) -> Option<f64> {
    let (last, rest) = completed.split_last()?;
    let prev = rest.last()?;
    let prev_secs = prev.1.as_secs_f64();
    if prev_secs <= 0.0 {
        return None;
    }
    Some(last.1.as_secs_f64() / prev_secs)
}

fn estimate_of(completed: &[(usize, Duration)], max_ply: usize) -> Option<Estimate> {
    let ratio = ratio_of(completed)?;
    let last = *completed.last()?;
    let mut total: f64 = completed.iter().map(|(_, d)| d.as_secs_f64()).sum();
    let mut next = last.1.as_secs_f64();
    let remaining_depths = max_ply.saturating_sub(last.0) / 2;
    for _ in 0..remaining_depths {
        next *= ratio;
        total += next;
    }
    Some(Estimate {
        predicted_total: Duration::from_secs_f64(total),
    })
}

fn prediction_of(
    completed: &[(usize, Duration)],
    max_ply: usize,
    started: Instant,
) -> Option<Prediction> {
    let estimate = estimate_of(completed, max_ply)?;
    let elapsed = started.elapsed().as_secs_f64();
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

fn render_line(snapshot: &Snapshot) -> String {
    format_line(
        &snapshot.label,
        snapshot.max_ply,
        prediction_of(&snapshot.completed, snapshot.max_ply, snapshot.started),
        snapshot.current_depth,
        snapshot.completed.len(),
    )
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
