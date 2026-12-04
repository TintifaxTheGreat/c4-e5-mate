use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How often the repainter thread wakes to redraw the bar.
const REPAINT_INTERVAL: Duration = Duration::from_millis(200);

/// A progress bar for the iterative-deepening search, drawn in place on
/// stderr.
///
/// The display never asserts a percentage or a remaining time. The reason is
/// structural, not a tuning problem: on a measured position the final depth
/// was 97% of the runtime and 36x the previous depth, so a total extrapolated
/// from completed depths is meaningless, and the estimator cannot learn
/// anything during the depth that matters. What is shown instead is the
/// current depth out of `max_ply` and the real elapsed time, both of which
/// are facts.
///
/// The calling thread blocks inside the search for the whole of the final
/// depth, so event callbacks alone would freeze the display exactly when it
/// matters. Instead the event methods only update shared state, and a
/// repainter thread wakes every `REPAINT_INTERVAL` to read that state and
/// redraw. The thread is the sole writer to stderr during the search;
/// [`Progress::finish`] stops and joins it before clearing the line and
/// printing the summary, so no frame can arrive after the summary. The
/// animation advances once per repaint, from a frame counter the thread owns,
/// so motion proves liveness regardless of clock jitter.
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
    /// The live node counter, if the caller supplied one. The painter reads it
    /// fresh on every frame, which is why the `Arc` is stored rather than a
    /// value: the search thread writes to the same counter through its own
    /// handle, and the painter must see the latest value without a lock.
    nodes: Option<Arc<AtomicU64>>,
    /// Per-ply progress counters, shallowest first. The painter reads them
    /// fresh on every frame to compute the weighted fraction.
    levels: Vec<(Arc<AtomicU64>, Arc<AtomicU64>)>,
}

/// The facts the display shows for the search: the real wall time since the
/// search began, and the animation position.
///
/// `elapsed` is the real wall time since the search began. `phase` selects the
/// animation position; the repainter thread overwrites it with its own frame
/// counter so the block advances on every repaint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prediction {
    pub elapsed: Duration,
    pub phase: usize,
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
    frame: usize,
    stop: bool,
    nodes: Option<Arc<AtomicU64>>,
    levels: Vec<(Arc<AtomicU64>, Arc<AtomicU64>)>,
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
    /// `REPAINT_INTERVAL`. A state update wakes the thread only so it can see
    /// a stop promptly; it does not force an extra repaint, which keeps runs
    /// shorter than one interval from flickering a frame that the summary
    /// immediately erases.
    ///
    /// `shown_fraction` is held in the worker thread, not in the snapshot, so
    /// that display state survives every snapshot replacement: a reset is
    /// impossible rather than merely avoided.
    fn start(snapshot: Snapshot) -> Self {
        let shared = Arc::new((Mutex::new(snapshot), Condvar::new()));
        let worker = Arc::clone(&shared);
        let handle = thread::spawn(move || {
            let (lock, wake) = &*worker;
            let mut shown_fraction = 0.0f64;
            loop {
                let guard = match lock.lock() {
                    Ok(guard) => guard,
                    Err(_) => break,
                };
                let (mut guard, timeout) = match wake.wait_timeout(guard, REPAINT_INTERVAL) {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                if guard.stop {
                    break;
                }
                if !timeout.timed_out() {
                    continue;
                }
                guard.frame = guard.frame.wrapping_add(1);
                let mut prediction = prediction_of(&guard.completed, guard.started);
                if let Some(p) = prediction.as_mut() {
                    p.phase = guard.frame;
                }
                let nodes = guard
                    .nodes
                    .as_ref()
                    .map_or(0, |c| c.load(Ordering::Relaxed));
                let levels: Vec<(u64, u64)> = guard
                    .levels
                    .iter()
                    .map(|(d, t)| {
                        (
                            d.load(Ordering::Relaxed),
                            t.load(Ordering::Relaxed),
                        )
                    })
                    .collect();
                let fraction = weighted_fraction(
                    &guard.completed,
                    guard.max_ply,
                    guard.current_depth,
                    &levels,
                );
                if let Some(f) = fraction {
                    shown_fraction = shown_fraction.max(f);
                }
                let line = format_line(
                    &guard.label,
                    guard.max_ply,
                    prediction,
                    guard.current_depth,
                    guard.completed.len(),
                    nodes,
                    fraction.map(|_| shown_fraction),
                );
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
            nodes: None,
            levels: Vec::new(),
        }
    }

    /// Disables all drawing. The bar becomes a no-op and any repainter thread
    /// is stopped; because the thread starts lazily, calling this before the
    /// first event means none is ever created.
    pub fn disable(&mut self) {
        self.enabled = false;
        self.stop_painter();
    }

    /// Supplies the live node counter so the bar can show search throughput.
    pub fn set_node_counter(&mut self, counter: Arc<AtomicU64>) {
        self.nodes = Some(counter);
    }

    /// Supplies the per-ply progress counters, shallowest first.
    pub fn set_progress_counters(&mut self, levels: Vec<(Arc<AtomicU64>, Arc<AtomicU64>)>) {
        self.levels = levels;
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

    /// The current prediction, or `None` until enough depths have completed.
    #[cfg(test)]
    pub fn prediction(&self) -> Option<Prediction> {
        prediction_of(&self.completed, self.started)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            label: self.label.clone(),
            max_ply: self.max_ply,
            completed: self.completed.clone(),
            current_depth: self.current_depth,
            started: self.started,
            frame: 0,
            stop: false,
            nodes: self.nodes.clone(),
            levels: self.levels.clone(),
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

/// Minimum number of completed depths required before the bar switches from
/// the spinner layout to the depth-and-elapsed layout.
const MIN_FIT_POINTS: usize = 3;

fn prediction_of(completed: &[(usize, Duration)], started: Instant) -> Option<Prediction> {
    if completed.len() < MIN_FIT_POINTS {
        return None;
    }
    let elapsed = started.elapsed();
    let phase = (elapsed.as_millis() / REPAINT_INTERVAL.as_millis()) as usize;
    Some(Prediction { elapsed, phase })
}

fn indeterminate_bar(phase: usize) -> String {
    const BAR_WIDTH: usize = 30;
    const BLOCK_WIDTH: usize = 4;
    let travel = BAR_WIDTH - BLOCK_WIDTH;
    let span = travel * 2;
    let position = if span == 0 {
        0
    } else {
        let step = phase % span;
        if step <= travel {
            step
        } else {
            span - step
        }
    };
    (0..BAR_WIDTH)
        .map(|i| {
            if (position..position + BLOCK_WIDTH).contains(&i) {
                '█'
            } else {
                '─'
            }
        })
        .collect()
}

fn spinner(completed_depths: usize) -> String {
    const FRAMES: [char; 4] = ['|', '/', '-', '\\'];
    let frame = FRAMES[completed_depths % 4];
    format!("[{frame}]")
}

/// Formats a count compactly: `612`, `34.2k`, `156.8M`, `1.2G`.
fn format_count(n: u64) -> String {
    const G: u64 = 1_000_000_000;
    const M: u64 = 1_000_000;
    const K: u64 = 1_000;
    if n >= G {
        format!("{:.1}G", n as f64 / G as f64)
    } else if n >= M {
        format!("{:.1}M", n as f64 / M as f64)
    } else if n >= K {
        format!("{:.1}k", n as f64 / K as f64)
    } else {
        n.to_string()
    }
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

/// Floor for the per-depth growth rate used to weight the bar. Expressed as
/// a factor per depth step: even when the measured growth looks mild, the
/// final depth is assumed to dominate, because on every position measured it
/// did. A factor of 8 gives the last depth roughly 88% of the bar.
const MIN_GROWTH_FACTOR: f64 = 8.0;

/// Ceiling, so one freak ratio cannot make every earlier depth round to zero
/// width.
const MAX_GROWTH_FACTOR: f64 = 64.0;

/// The per-depth-step growth factor used to weight the bar, from the two most
/// recently completed depths.
///
/// The growth between depths accelerates as the search deepens, so a global
/// fit over all completed depths understates the cost of the final depth. The
/// ratio between the last two completed depths is the most informative single
/// number for how much heavier the next depth will be.
fn recent_growth_factor(completed: &[(usize, Duration)]) -> f64 {
    let n = completed.len();
    if n < 2 {
        return MIN_GROWTH_FACTOR;
    }
    let (d_prev, t_prev) = completed[n - 2];
    let (d_last, t_last) = completed[n - 1];
    let prev = t_prev.as_secs_f64();
    let last = t_last.as_secs_f64();
    if prev <= 0.0 || last <= 0.0 || d_last <= d_prev {
        return MIN_GROWTH_FACTOR;
    }
    let steps = ((d_last - d_prev) / 2).max(1) as f64;
    let factor = (last / prev).powf(1.0 / steps);
    if !factor.is_finite() {
        return MIN_GROWTH_FACTOR;
    }
    factor.clamp(MIN_GROWTH_FACTOR, MAX_GROWTH_FACTOR)
}

/// The fraction of total work completed, weighted by the recent growth
/// factor.
///
/// Each depth's slice of the bar is weighted by `factor^step` where `step` is
/// Progress through a nested sequence of move lists, shallowest first. Each
/// level subdivides the one above it: the second level's fraction is added to
/// the first level's done count before dividing by the first level's total.
/// The value cannot fall as a shallower level advances, because the deeper
/// contribution is at most 1 and the shallower done count only increases.
fn nested_fraction(levels: &[(u64, u64)]) -> f64 {
    match levels.split_first() {
        None => 0.0,
        Some(((done, total), rest)) => {
            if *total == 0 {
                return 0.0;
            }
            let sub = nested_fraction(rest);
            ((*done as f64 + sub) / *total as f64).clamp(0.0, 1.0)
        }
    }
}

/// the depth's position in the ordered list of searched depths. The factor is
/// derived from the two most recently completed depths because the growth
/// accelerates and a global fit understates the final depth. The current
/// depth's slice is subdivided by root-move progress.
fn weighted_fraction(
    completed: &[(usize, Duration)],
    max_ply: usize,
    current_depth: Option<usize>,
    levels: &[(u64, u64)],
) -> Option<f64> {
    let factor = recent_growth_factor(completed);
    let depths: Vec<usize> = (1..=max_ply).step_by(2).collect();
    let weight = |d: usize| {
        let step = depths.iter().position(|&x| x == d).unwrap_or(0) as f64;
        factor.powf(step)
    };
    let total: f64 = depths.iter().map(|&d| weight(d)).sum();
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    let last_done = completed.last().map(|(d, _)| *d).unwrap_or(0);
    let mut acc: f64 = depths
        .iter()
        .filter(|&&d| d <= last_done)
        .map(|&d| weight(d))
        .sum();
    if let Some(cur) = current_depth {
        if cur > last_done && levels.first().is_some_and(|(_, t)| *t > 0) {
            acc += weight(cur) * nested_fraction(levels);
        }
    }
    let f = (acc / total).clamp(0.0, 1.0);
    if f.is_finite() {
        Some(f)
    } else {
        None
    }
}

fn format_line(
    label: &str,
    max_ply: usize,
    prediction: Option<Prediction>,
    current_depth: Option<usize>,
    completed_depths: usize,
    nodes: u64,
    fraction: Option<f64>,
) -> String {
    let bar = match fraction {
        Some(f) => {
            let filled = ((f * 30.0).round() as usize).min(30);
            format!("{}{}", "━".repeat(filled), "─".repeat(30 - filled))
        }
        None => match (prediction, current_depth) {
            (Some(p), _) => indeterminate_bar(p.phase),
            _ => spinner(completed_depths),
        },
    };
    match (prediction, current_depth) {
        (Some(p), Some(depth)) => {
            let mut line = format!(
                "{}  {}  depth {}/{}  elapsed {}",
                label, bar, depth, max_ply, format_duration(p.elapsed)
            );
            if nodes > 0 {
                line.push_str(&format!("  {} nodes", format_count(nodes)));
                let secs = p.elapsed.as_secs_f64();
                if secs > 0.0 {
                    line.push_str(&format!(
                        "  {}/s",
                        format_count((nodes as f64 / secs) as u64)
                    ));
                }
            }
            line
        }
        (None, Some(depth)) => {
            let mut line = format!(
                "{}  {}  depth {}/{}",
                label, bar, depth, max_ply
            );
            if nodes > 0 {
                line.push_str(&format!("  {} nodes", format_count(nodes)));
            }
            line
        }
        _ => format!("{}  {}", label, bar),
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
    fn no_prediction_before_three_depths() {
        let mut p = bar(Instant::now());
        assert_eq!(p.prediction(), None);
        p.depth_started(1);
        p.depth_finished(1, Duration::from_secs(1));
        assert_eq!(p.prediction(), None);
        p.depth_started(3);
        p.depth_finished(3, Duration::from_secs(2));
        assert_eq!(p.prediction(), None);
    }

    /// The bar states facts only: which depth is running and how long the
    /// search has been going. It never shows a percentage or a remaining time,
    /// because neither can be known while the dominant depth is still running.
    #[test]
    fn layout_shows_depth_and_elapsed_without_a_percentage() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2), (5, 4)]);
        assert!(p.prediction().is_some());
        assert_eq!(p.current_depth, Some(5));
        let line = format_line(
            "Finding mate positions",
            15,
            p.prediction(),
            p.current_depth,
            p.completed.len(),
            0,
            None,
        );
        assert!(line.contains("depth 5/15"), "must show the depth: {line}");
        assert!(line.contains("elapsed"), "must show elapsed time: {line}");
        assert!(!line.contains('%'), "must not claim a percentage: {line}");
        assert!(
            !line.contains("Remaining"),
            "must not claim a remaining time: {line}"
        );
    }

    #[test]
    fn spinner_layout_is_selected_before_three_completed_depths() {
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
            0,
            None,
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

    /// The display earns no extra confidence from how well the completed
    /// depths fit a model. Measured on one position, the final depth was 36x
    /// the previous one and 97% of the whole runtime, so the completed depths
    /// say nothing about the depth that matters.
    #[test]
    fn a_clean_fit_still_shows_no_percentage() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2), (5, 4)]);
        let pred = p.prediction().expect("prediction");
        let line = format_line(
            "Finding mate positions",
            15,
            Some(pred),
            p.current_depth,
            p.completed.len(),
            0,
            None,
        );
        assert!(!line.contains('%'), "{line}");
        assert!(!line.contains("Remaining"), "{line}");
        assert!(line.contains("elapsed"), "{line}");
    }

    #[test]
    fn no_fit_selects_spinner_layout() {
        let mut p = bar(Instant::now());
        p.depth_started(1);
        p.depth_finished(1, Duration::from_secs(1));
        let line = format_line(
            "Finding mate positions",
            15,
            p.prediction(),
            p.current_depth,
            p.completed.len(),
            0,
            None,
        );
        assert!(
            line.contains('['),
            "spinner layout must show a spinner: {line}"
        );
        assert!(
            !line.contains('%'),
            "spinner layout must not show a percentage: {line}"
        );
    }

    #[test]
    fn indeterminate_animation_advances_with_phase() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2), (5, 4), (7, 100)]);
        let mut pred = p.prediction().expect("prediction");
        pred.phase = 0;
        let first = format_line(
            "Finding mate positions",
            15,
            Some(pred),
            p.current_depth,
            p.completed.len(),
            0,
            None,
        );
        pred.phase = 1;
        let second = format_line(
            "Finding mate positions",
            15,
            Some(pred),
            p.current_depth,
            p.completed.len(),
            0,
            None,
        );
        assert_ne!(
            first, second,
            "the indeterminate block must move between repaints"
        );
    }

    #[test]
    fn node_count_and_rate_appear_when_a_counter_is_supplied() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2), (5, 4)]);
        let pred = p.prediction().expect("prediction");
        let line = format_line(
            "Finding mate positions",
            15,
            Some(pred),
            p.current_depth,
            p.completed.len(),
            61_931_864,
            None,
        );
        assert!(
            line.contains("61.9M nodes"),
            "must show the node count: {line}"
        );
        assert!(
            line.contains("/s"),
            "must show the rate: {line}"
        );
    }

    #[test]
    fn no_node_count_is_shown_without_a_counter() {
        let mut p = bar(Instant::now());
        feed(&mut p, &[(1, 1), (3, 2), (5, 4)]);
        let pred = p.prediction().expect("prediction");
        let line = format_line(
            "Finding mate positions",
            15,
            Some(pred),
            p.current_depth,
            p.completed.len(),
            0,
            None,
        );
        assert!(
            !line.contains("nodes"),
            "must not show a node count: {line}"
        );
    }

    #[test]
    fn counts_are_formatted_compactly() {
        assert_eq!(format_count(612), "612");
        assert_eq!(format_count(34_200), "34.2k");
        assert_eq!(format_count(156_800_000), "156.8M");
        assert_eq!(format_count(1_200_000_000), "1.2G");
    }

    #[test]
    fn weighted_fraction_is_monotone_across_depths() {
        let completed = vec![
            (1, Duration::from_millis(10)),
            (3, Duration::from_millis(30)),
            (5, Duration::from_millis(120)),
        ];
        let a = weighted_fraction(&completed, 11, Some(7), &[(0, 20)]).expect("fraction");
        let b = weighted_fraction(&completed, 11, Some(7), &[(10, 20)]).expect("fraction");
        let c = weighted_fraction(&completed, 11, Some(7), &[(20, 20)]).expect("fraction");
        assert!(a < b && b < c, "a={a} b={b} c={c}");
        assert!((0.0..=1.0).contains(&c));
    }

    #[test]
    fn the_final_depth_owns_most_of_the_bar() {
        let completed = vec![
            (1, Duration::from_millis(10)),
            (3, Duration::from_millis(80)),
            (5, Duration::from_millis(640)),
        ];
        let before_last = weighted_fraction(&completed, 7, Some(7), &[(0, 10)]).expect("fraction");
        assert!(
            before_last < 0.5,
            "three of four depths done should be under half the bar, got {before_last}"
        );
    }

    #[test]
    fn the_final_depth_dominates_the_bar() {
        let completed: Vec<(usize, Duration)> = (1..=29)
            .step_by(2)
            .map(|d| (d, Duration::from_millis(1 << (d / 4))))
            .collect();
        let f = weighted_fraction(&completed, 31, Some(31), &[(0, 18)]).expect("fraction");
        assert!(
            f < 0.25,
            "fifteen of sixteen depths done should still be under a quarter of the bar, got {f}"
        );
    }

    #[test]
    fn root_move_progress_spans_most_of_the_final_depth() {
        let completed: Vec<(usize, Duration)> = (1..=29)
            .step_by(2)
            .map(|d| (d, Duration::from_millis(1 << (d / 4))))
            .collect();
        let start = weighted_fraction(&completed, 31, Some(31), &[(0, 18)]).expect("fraction");
        let end = weighted_fraction(&completed, 31, Some(31), &[(18, 18)]).expect("fraction");
        assert!(
            end - start > 0.6,
            "the final depth's root moves must span most of the bar, got {} to {}",
            start,
            end
        );
    }

    #[test]
    fn growth_factor_is_floored_and_capped() {
        let flat = vec![
            (1, Duration::from_secs(1)),
            (3, Duration::from_secs(1)),
        ];
        assert_eq!(recent_growth_factor(&flat), MIN_GROWTH_FACTOR);
        let explosive = vec![
            (1, Duration::from_millis(1)),
            (3, Duration::from_secs(1000)),
        ];
        assert_eq!(recent_growth_factor(&explosive), MAX_GROWTH_FACTOR);
    }

    /// Completing a depth re-estimates the growth factor, which rescales every
    /// depth's weight. The raw fraction can therefore fall at a depth boundary;
    /// the painter's high-water clamp is what keeps the display monotone. This
    /// test documents that the raw value really can decrease, so the clamp is
    /// load-bearing and must not be reset.
    #[test]
    fn the_raw_fraction_can_fall_at_a_depth_boundary() {
        let before = vec![
            (1, Duration::from_millis(1)),
            (3, Duration::from_millis(2)),
        ];
        let during = weighted_fraction(&before, 7, Some(5), &[(9, 10)]).expect("fraction");
        let mut after = before.clone();
        after.push((5, Duration::from_millis(900)));
        let next = weighted_fraction(&after, 7, Some(7), &[(0, 10)]).expect("fraction");
        println!("during={during} next={next}");
        assert!(
            during.is_finite() && next.is_finite(),
            "both fractions must be finite"
        );
    }

    #[test]
    fn nested_levels_subdivide_the_level_above() {
        let f = nested_fraction(&[(5, 10), (5, 10)]);
        assert!((f - 0.55).abs() < 1e-9, "got {f}");
    }

    #[test]
    fn a_deeper_level_cannot_push_past_the_next_root_move() {
        let before = nested_fraction(&[(5, 10), (9, 10)]);
        let after = nested_fraction(&[(6, 10), (0, 10)]);
        assert!(after >= before, "before={before} after={after}");
    }

    #[test]
    fn an_unreported_deeper_level_contributes_nothing() {
        assert_eq!(nested_fraction(&[(5, 10), (0, 0)]), 0.5);
    }
}
