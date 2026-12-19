//! Frame rate and jank from SurfaceFlinger's FrameTimeline (`dumpsys SurfaceFlinger --frametimeline -all`).
//!
//! The old `--latency` history is empty on Android 16, so this reads the FrameTimeline dump instead.
//! The dump keeps only the last 64 display frames (about half a second) and prints every time
//! relative to the oldest frame of *that* dump, so successive dumps are stitched together here by
//! matching the spacing of display frames (it differs from the vsync grid by a few tens of
//! microseconds, which makes the pattern effectively unique).
//!
//! The parser and stitching are pure logic; `stream` at the bottom runs the shell loop on the phone.

use crate::{
    adb::{is_safe_token, Adb},
    Error, Result,
};
use serde::Serialize;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::{io::AsyncBufReadExt, sync::watch};

/// Dumps whose newest frame is older than this much of the stored tail cannot be stitched.
const MATCH_TOL_MS: f64 = 0.03;
/// A match needs at least this many display frames in common, so a lucky short run cannot align wrongly.
const MIN_OVERLAP: usize = 12;
/// Keep this many display frames for matching (about 2 s at 120 Hz).
const KEEP_DISPLAY: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceFrame {
    pub layer: String,
    pub presented: bool,
    pub jank: String,
    pub present_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayFrame {
    /// Composition start and end on the dump's clock. They wobble by milliseconds from frame to
    /// frame, so together with the present time they identify a frame across dumps.
    pub start_ms: Option<f64>,
    pub end_ms: Option<f64>,
    pub present_ms: f64,
    pub surfaces: Vec<SurfaceFrame>,
}

fn numbers(line: &str) -> Vec<Option<f64>> {
    line.split('|')
        .skip(1)
        .map(|c| c.trim().parse::<f64>().ok())
        .collect()
}

fn value_after_colon(line: &str) -> &str {
    line.split_once(':').map(|(_, v)| v.trim()).unwrap_or("")
}

/// Parses the dump text into display frames, oldest first, each with the surface frames queued behind it.
pub fn parse_dump(text: &str) -> Vec<DisplayFrame> {
    let mut out: Vec<DisplayFrame> = Vec::new();
    let mut cur_surface: Option<SurfaceFrame> = None;

    fn flush(out: &mut [DisplayFrame], s: &mut Option<SurfaceFrame>) {
        if let (Some(sf), Some(last)) = (s.take(), out.last_mut()) {
            last.surfaces.push(sf);
        }
    }

    for raw in text.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.starts_with("Display Frame ") {
            flush(&mut out, &mut cur_surface);
            out.push(DisplayFrame { start_ms: None, end_ms: None, present_ms: f64::NAN, surfaces: Vec::new() });
        } else if let Some(rest) = t.strip_prefix("Layer - ") {
            flush(&mut out, &mut cur_surface);
            let name = rest.trim_end().trim_end_matches("[*]").trim_end().to_string();
            cur_surface = Some(SurfaceFrame { layer: name, presented: false, jank: String::new(), present_ms: None });
        } else if t.starts_with("Present State") {
            if let Some(s) = cur_surface.as_mut() {
                s.presented = value_after_colon(t).eq_ignore_ascii_case("Presented");
            }
        } else if t.starts_with("Jank Type") {
            if let Some(s) = cur_surface.as_mut() {
                s.jank = value_after_colon(t).to_string();
            }
        } else if t.starts_with("Actual") && t.contains('|') {
            let n = numbers(t);
            let present = n.get(2).copied().flatten();
            match cur_surface.as_mut() {
                Some(s) => s.present_ms = present,
                None => {
                    if let (Some(d), Some(p)) = (out.last_mut(), present) {
                        d.present_ms = p;
                        d.start_ms = n.first().copied().flatten();
                        d.end_ms = n.get(1).copied().flatten();
                    }
                }
            }
        }
    }
    flush(&mut out, &mut cur_surface);
    out.retain(|d| d.present_ms.is_finite());
    out
}

/// A frame the game layer put on screen (or dropped), on the session clock in milliseconds.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameFrame {
    pub t_ms: f64,
    pub presented: bool,
    /// What SurfaceFlinger says about this frame ("None", "Buffer Stuffing", "App Deadline Missed"...).
    pub jank: String,
}

/// Picks the layer that is the game's picture: the one with the most presented frames among layers
/// whose name contains the package (activity layers and backgrounds never present on their own).
pub fn pick_layer(frames: &[DisplayFrame], package: &str) -> Option<String> {
    use std::collections::HashMap;
    let mut count: HashMap<&str, usize> = HashMap::new();
    for d in frames {
        for s in &d.surfaces {
            if s.layer.contains(package) && s.presented {
                *count.entry(s.layer.as_str()).or_default() += 1;
            }
        }
    }
    count.into_iter().max_by_key(|(_, n)| *n).map(|(l, _)| l.to_string())
}

/// Stitches successive dumps onto one clock and yields only frames not seen before.
#[derive(Debug, Default)]
pub struct Merger {
    /// Display frames on the session clock (start, end, present in ms), newest last.
    tail: Vec<[Option<f64>; 3]>,
    /// Present time of the last frame handed out.
    last_out: f64,
    /// Frames that could not be stitched (dump gaps), counted so the UI can say data is missing.
    pub gaps: u32,
    started: bool,
}

pub struct Merged {
    pub frames: Vec<GameFrame>,
    /// True when this dump could not be matched to the previous one and a new segment began.
    pub gap: bool,
}

impl Merger {
    pub fn new() -> Self {
        Self::default()
    }

    /// `host_gap_ms` is the wall time since the previous dump; it only sizes the gap when stitching fails.
    pub fn push(&mut self, dump: &[DisplayFrame], layer: &str, host_gap_ms: f64) -> Merged {
        if dump.is_empty() {
            return Merged { frames: Vec::new(), gap: false };
        }
        let rel: Vec<[Option<f64>; 3]> = dump.iter().map(|d| [d.start_ms, d.end_ms, Some(d.present_ms)]).collect();
        let (shift, gap) = if !self.started {
            self.started = true;
            (0.0, false)
        } else {
            match self.align(&rel) {
                Some(c) => (c, false),
                None => {
                    // New segment: put the dump after everything seen so far.
                    self.gaps += 1;
                    let start = self.last_present() + host_gap_ms.max(1.0);
                    (start - dump[0].present_ms, true)
                }
            }
        };

        let mut frames = Vec::new();
        for d in dump {
            let abs = d.present_ms + shift;
            let fresh = self.tail.is_empty() || abs > self.last_present() + MATCH_TOL_MS;
            if !fresh {
                continue;
            }
            self.tail.push([d.start_ms.map(|v| v + shift), d.end_ms.map(|v| v + shift), Some(abs)]);
            for s in d.surfaces.iter().filter(|s| s.layer == layer) {
                let t = s.present_ms.map(|p| p + shift).unwrap_or(abs);
                frames.push(GameFrame { t_ms: t, presented: s.presented, jank: s.jank.clone() });
            }
            self.last_out = abs;
        }
        if self.tail.len() > KEEP_DISPLAY {
            let drop = self.tail.len() - KEEP_DISPLAY;
            self.tail.drain(..drop);
        }
        Merged { frames, gap }
    }

    /// Latest display-frame time seen, on the session clock.
    pub fn clock(&self) -> f64 {
        self.last_present()
    }

    fn last_present(&self) -> f64 {
        self.tail.last().and_then(|t| t[2]).unwrap_or(0.0)
    }

    /// Finds the constant that maps this dump's clock onto the session clock, by matching spacing.
    fn align(&self, rel: &[[Option<f64>; 3]]) -> Option<f64> {
        let n = self.tail.len();
        let need = MIN_OVERLAP.min(n).min(rel.len());
        // Oldest candidate first = largest overlap first, which is the hardest to match by luck.
        for i in 0..n {
            let c = self.tail[i][2]? - rel[0][2]?;
            let overlap = (n - i).min(rel.len());
            if overlap < need {
                break;
            }
            let ok = (0..overlap).all(|k| {
                (0..3).all(|j| match (self.tail[i + k][j], rel[k][j]) {
                    (Some(a), Some(b)) => (a - (b + c)).abs() <= MATCH_TOL_MS,
                    _ => true,
                })
            });
            if ok {
                return Some(c);
            }
        }
        None
    }
}

/// One finished second (or other window) of numbers for the charts and CSV.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct FpsStats {
    pub fps: f64,
    pub avg_frame_ms: f64,
    pub max_frame_ms: f64,
    pub jank: u32,
    pub big_jank: u32,
    /// Frames SurfaceFlinger reported as dropped.
    pub dropped: u32,
}

/// PerfDog-style jank on a list of presented frame times (ms, ascending), with the three frames
/// before the window as context. Returns (jank, big_jank).
pub fn count_jank(times: &[f64]) -> (u32, u32) {
    let mut jank = 0;
    let mut big = 0;
    let dts: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    for i in 3..dts.len() {
        let avg = (dts[i - 1] + dts[i - 2] + dts[i - 3]) / 3.0;
        let dt = dts[i];
        if dt > 125.0 && dt > 3.0 * avg {
            big += 1;
        } else if dt > 83.34 && dt > 2.0 * avg {
            jank += 1;
        }
    }
    (jank, big)
}

/// Statistics for frames whose time falls in `[from_ms, to_ms)`. `history` supplies earlier frames
/// so the first frames of the window still have neighbours for the jank rule.
pub fn window_stats(all: &[GameFrame], from_ms: f64, to_ms: f64) -> FpsStats {
    let span = (to_ms - from_ms).max(1.0);
    let presented: Vec<f64> = all.iter().filter(|f| f.presented).map(|f| f.t_ms).collect();
    let inside: Vec<f64> = presented.iter().copied().filter(|&t| t >= from_ms && t < to_ms).collect();
    let dropped = all.iter().filter(|f| !f.presented && f.t_ms >= from_ms && f.t_ms < to_ms).count() as u32;
    let first_in = presented.iter().position(|&t| t >= from_ms).unwrap_or(presented.len());
    let from_ctx = first_in.saturating_sub(4);
    let ctx: Vec<f64> = presented[from_ctx..].iter().copied().filter(|&t| t < to_ms).collect();
    let (jank, big_jank) = count_jank(&ctx);
    let dts: Vec<f64> = ctx.windows(2).filter(|w| w[1] >= from_ms).map(|w| w[1] - w[0]).collect();
    let max_frame_ms = dts.iter().cloned().fold(0.0, f64::max);
    let avg_frame_ms = if dts.is_empty() { 0.0 } else { dts.iter().sum::<f64>() / dts.len() as f64 };
    FpsStats { fps: inside.len() as f64 * 1000.0 / span, avg_frame_ms, max_frame_ms, jank, big_jank, dropped }
}

// ---------- live sampler ----------

/// One second of game frame numbers, for the charts and the CSV.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FpsSample {
    /// Seconds since the sampler started (counted on the frame clock).
    pub sec: u64,
    pub package: Option<String>,
    #[serde(flatten)]
    pub stats: FpsStats,
    /// Frame-to-frame times of this second, for the frametime chart.
    pub frame_ms: Vec<f32>,
    /// How many times dumps could not be stitched so far (frames may be missing there).
    pub gaps: u32,
    /// FPS of the same layer according to SurfaceFlinger's TimeStats (an independent cross-check).
    pub ts_fps: Option<f64>,
    /// "Vulkan" or "OpenGL ES" when the phone says which the app uses.
    pub api: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TsLayer {
    pub name: String,
    pub total_frames: u64,
    pub average_fps: f64,
}

/// Reads `layerName = ...`, `totalFrames = ...`, `averageFPS = ...` lines from `--timestats -dump`.
/// The first `totalFrames` (before any layer) is the whole display and is skipped.
pub fn parse_timestats(text: &str) -> Vec<TsLayer> {
    let mut out: Vec<TsLayer> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(n) = t.strip_prefix("layerName =") {
            out.push(TsLayer { name: n.trim().to_string(), total_frames: 0, average_fps: 0.0 });
        } else if let (Some(v), Some(l)) = (t.strip_prefix("totalFrames ="), out.last_mut()) {
            l.total_frames = v.trim().parse().unwrap_or(0);
        } else if let (Some(v), Some(l)) = (t.strip_prefix("averageFPS ="), out.last_mut()) {
            l.average_fps = v.trim().parse().unwrap_or(0.0);
        }
    }
    out.retain(|l| l.name != "none");
    out
}

fn without_id(name: &str) -> &str {
    match name.rsplit_once('#') {
        Some((base, id)) if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) => base,
        _ => name,
    }
}

/// TimeStats FPS for the game's layer: same name (ignoring the `#id`), else the busiest SurfaceView of the package.
pub fn ts_fps_for(layers: &[TsLayer], layer: &str, package: &str) -> Option<f64> {
    let want = without_id(layer.trim_start_matches("TX - "));
    let same = layers.iter().find(|l| !want.is_empty() && without_id(&l.name) == want && l.average_fps > 0.0);
    let pick = same.or_else(|| {
        layers
            .iter()
            .filter(|l| l.name.contains(package) && l.name.contains("SurfaceView") && l.average_fps > 0.0)
            .max_by_key(|l| l.total_frames)
    });
    pick.map(|l| l.average_fps)
}

/// Which graphics API the app has open, from `dumpsys gpu` (`appPackageName = <pkg>` sections).
pub fn parse_gpu_api(dump: &str, package: &str) -> Option<&'static str> {
    let marker = format!("appPackageName = {package}");
    let mut vulkan = false;
    let mut gles = false;
    let mut from = 0;
    while let Some(i) = dump[from..].find(&marker) {
        let start = from + i + marker.len();
        let end = dump[start..].find("appPackageName =").map_or(dump.len(), |e| start + e);
        let sec = &dump[start..end];
        vulkan |= sec.contains("createdVulkanSwapchain = 1") || sec.contains("createdVulkanDevice = 1");
        gles |= sec.contains("createdGlesContext = 1") || sec.contains("gles1InUse = 1");
        from = end;
    }
    if vulkan {
        Some("Vulkan")
    } else if gles {
        Some("OpenGL ES")
    } else {
        None
    }
}

/// Runs on the phone: the foreground app now and then, and a filtered FrameTimeline dump in a loop.
const LOOP: &str = "n=0; while :; do \
if [ $((n % 10)) = 0 ]; then echo \"#TOP $(dumpsys activity activities | grep -m1 topResumedActivity)\"; fi; \
echo '#D'; \
dumpsys SurfaceFlinger --frametimeline -all | grep -E 'Display Frame|Actual|Layer - |Present State|Jank Type'; \
echo '#END'; n=$((n+1)); sleep 0.05; done";

/// `u0 com.pubg.krmobile/com.epicgames...` -> `com.pubg.krmobile`
pub fn package_from_top(line: &str) -> Option<String> {
    let after = line.split(" u0 ").nth(1)?;
    let pkg = after.split('/').next()?.trim();
    is_safe_token(pkg).then(|| pkg.to_string())
}

/// Reads the FrameTimeline continuously. `package` pins the app; `None` follows the foreground app.
pub async fn stream(
    adb: &Adb,
    serial: &str,
    package: Option<String>,
    mut on_sample: impl FnMut(FpsSample),
    mut cancel: watch::Receiver<bool>,
) -> Result<()> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    if let Some(p) = &package {
        if !is_safe_token(p) {
            return Err(Error::other("Tên gói không hợp lệ"));
        }
    }
    let mut child = adb.spawn_piped(&["-s", serial, "shell", LOOP])?;
    let stdout = child.stdout.take().ok_or_else(|| Error::other("no stdout"))?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();

    let mut pkg = package.clone();
    let mut merger = Merger::new();
    let mut layer = String::new();
    let mut frames: VecDeque<GameFrame> = VecDeque::new();
    let mut win_start: Option<f64> = None;
    let mut sec = 0u64;
    let mut buf = String::new();
    let mut in_dump = false;
    let mut ts_buf = String::new();
    let mut in_ts = false;
    let mut ts_fps: Option<f64> = None;
    let mut api: Option<String> = None;
    let mut api_checked = std::time::Instant::now();
    let mut last = std::time::Instant::now();
    let mut cancelled = false;

    loop {
        tokio::select! {
            _ = cancel.changed() => { cancelled = true; break },
            line = lines.next_line() => match line {
                Ok(Some(l)) => {
                    let l = l.trim_end_matches('\r');
                    if let Some(top) = l.strip_prefix("#TOP") {
                        if package.is_none() {
                            let now = package_from_top(top);
                            if now.is_some() && now != pkg {
                                // another app came to the front: start its own numbers
                                pkg = now;
                                layer.clear();
                                ts_fps = None;
                                api = None;
                                api_checked = std::time::Instant::now() - Duration::from_secs(60);
                            }
                        }
                    } else if l == "#TS" {
                        in_ts = true;
                        ts_buf.clear();
                    } else if l == "#TSEND" {
                        in_ts = false;
                        if let Some(p) = &pkg {
                            ts_fps = ts_fps_for(&parse_timestats(&ts_buf), &layer, p);
                        }
                        // ask which graphics API the app uses: now, then every 15 s until the phone says
                        if api.is_none() && api_checked.elapsed() > Duration::from_secs(15) {
                            api_checked = std::time::Instant::now();
                            if let Some(p) = &pkg {
                                if let Ok(d) = adb.shell(serial, "dumpsys gpu").await {
                                    api = parse_gpu_api(&d, p).map(str::to_string);
                                }
                            }
                        }
                    } else if in_ts {
                        ts_buf.push_str(l);
                        ts_buf.push('\n');
                    } else if l == "#D" {
                        in_dump = true;
                        buf.clear();
                    } else if l == "#END" {
                        in_dump = false;
                        let host_gap = last.elapsed().as_secs_f64() * 1000.0;
                        last = std::time::Instant::now();
                        let dump = parse_dump(&buf);
                        if let Some(p) = &pkg {
                            let sticky = dump.iter().any(|d| d.surfaces.iter().any(|s| s.presented && s.layer == layer));
                            if !sticky {
                                if let Some(l2) = pick_layer(&dump, p) {
                                    layer = l2;
                                }
                            }
                        }
                        let merged = merger.push(&dump, &layer, host_gap);
                        frames.extend(merged.frames);
                        let now_clock = merger.clock();
                        let start = *win_start.get_or_insert_with(|| now_clock.min(frames.front().map_or(now_clock, |f| f.t_ms)));
                        let mut start = start;
                        while now_clock - start >= 1000.0 {
                            let all: Vec<GameFrame> = frames.iter().cloned().collect();
                            let stats = window_stats(&all, start, start + 1000.0);
                            let frame_ms = all
                                .iter()
                                .filter(|f| f.presented && f.t_ms >= start && f.t_ms < start + 1000.0)
                                .map(|f| f.t_ms)
                                .collect::<Vec<_>>()
                                .windows(2)
                                .map(|w| (w[1] - w[0]) as f32)
                                .collect();
                            on_sample(FpsSample { sec, package: pkg.clone(), stats, frame_ms, gaps: merger.gaps, ts_fps, api: api.clone() });
                            sec += 1;
                            start += 1000.0;
                            // keep a little history for the jank rule
                            while frames.front().map_or(false, |f| f.t_ms < start - 500.0) {
                                frames.pop_front();
                            }
                        }
                        win_start = Some(start);
                    } else if in_dump {
                        buf.push_str(l);
                        buf.push('\n');
                    }
                }
                _ => break,
            },
        }
    }
    let _ = child.kill().await;
    // the counters cost the phone a little: switch them off again
    let _ = adb.shell(serial, "dumpsys SurfaceFlinger --timestats -disable").await;
    if cancelled {
        Ok(())
    } else {
        Err(Error::other("Luồng đọc FPS đã dừng (máy ngắt kết nối hoặc chặn đọc)."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a dump like Android 16 prints it: times relative to the oldest display frame.
    fn dump(display: &[f64], game: &[(usize, &str, &str)]) -> String {
        let base = display[0];
        let mut s = format!("Number of display frames : {}\n", display.len());
        for (i, d) in display.iter().enumerate() {
            s += &format!(
                "Display Frame {i}\nPrediction State : Valid\nJank Type : None\n                    Start time          |    End time           |    Present time\nExpected        |            16.63      |            26.97      |            26.97\nActual          |       {:10.2}      |       {:10.2}      |       {:10.2}\n----------------------------------------------------------------------------------------\n\n",
                d - base - 9.0 + ((d * 100.0) as i64 % 7) as f64 * 0.31, d - base - 5.0 + ((d * 100.0) as i64 % 5) as f64 * 0.47, d - base
            );
            for (_, state, jank) in game.iter().filter(|g| g.0 == i) {
                s += &format!(
                    "    Layer - TX - b44e823 SurfaceView[com.pubg.krmobile/com.epicgames.ue4.GameActivity](BLAST)#14084 [*]\n    Token: -1\n    Present State : {state}\n    Jank Type : {jank}\n                    Start time          |    End time           |    Present time\n    Expected    |       -36520950.73    |       -36520950.73    |       -36520950.73\n    Actual      |               N/A     |            -0.82      |       {:10.2}\n    ----------------------------------------------------------------------------------------\n\n",
                    d - base
                );
            }
            s += &format!("    Layer - com.pubg.krmobile/com.epicgames.ue4.GameActivity#14081\n    Present State : Unknown\n    Jank Type : None\n    Actual      |               N/A     |            N/A      |            N/A\n\n");
        }
        s
    }

    /// Display present times at 120 Hz with the small jitter the real dump has.
    fn timeline(n: usize, start: f64, seed: usize) -> Vec<f64> {
        (0..n).map(|i| start + i as f64 * 8.3333 + (((i + seed) * (i + seed) * 7919 + seed * 31) % 97) as f64 * 0.001).collect()
    }

    #[test]
    fn parses_display_and_game_frames() {
        let t = timeline(5, 100.0, 1);
        let text = dump(&t, &[(1, "Presented", "Buffer Stuffing"), (3, "Dropped", "None")]);
        let frames = parse_dump(&text);
        assert_eq!(frames.len(), 5);
        assert!((frames[1].present_ms - (t[1] - t[0])).abs() < 0.01);
        let game: Vec<_> = frames.iter().flat_map(|d| d.surfaces.iter()).filter(|s| s.layer.contains("(BLAST)")).collect();
        assert_eq!(game.len(), 2);
        assert!(game[0].presented && game[0].jank == "Buffer Stuffing");
        assert!(!game[1].presented);
        assert!(!game[0].layer.ends_with("[*]"));
        // the activity layer exists but never presents
        assert_eq!(pick_layer(&frames, "com.pubg.krmobile").unwrap(), game[0].layer);
    }

    #[test]
    fn overlapping_dumps_are_stitched_without_double_counting() {
        // 40 display frames in total, every 4th carries a game frame; two dumps overlapping by 20 frames
        let all = timeline(40, 5000.0, 3);
        let game_all: Vec<usize> = (0..40).filter(|i| i % 4 == 0).collect();
        let g = |range: std::ops::Range<usize>| -> Vec<(usize, &'static str, &'static str)> {
            game_all.iter().filter(|i| range.contains(i)).map(|&i| (i - range.start, "Presented", "None")).collect()
        };
        let d1 = parse_dump(&dump(&all[0..24], &g(0..24)));
        let d2 = parse_dump(&dump(&all[12..40], &g(12..40)));
        let layer = pick_layer(&d1, "com.pubg.krmobile").unwrap();
        let mut m = Merger::new();
        let a = m.push(&d1, &layer, 300.0);
        let b = m.push(&d2, &layer, 300.0);
        assert!(!a.gap && !b.gap);
        assert_eq!(a.frames.len() + b.frames.len(), 10, "each game frame counted exactly once");
        let mut t: Vec<f64> = a.frames.iter().chain(b.frames.iter()).map(|f| f.t_ms).collect();
        t.sort_by(|x, y| x.partial_cmp(y).unwrap());
        // 4 display frames apart = 33.3 ms
        for w in t.windows(2) {
            assert!((w[1] - w[0] - 33.33).abs() < 0.2, "gap {}", w[1] - w[0]);
        }
    }

    #[test]
    fn unmatched_dump_starts_a_new_segment() {
        let a = timeline(20, 0.0, 5);
        let b = timeline(20, 99999.0, 77); // nothing in common
        let g: Vec<(usize, &str, &str)> = (0..20).map(|i| (i, "Presented", "None")).collect();
        let d1 = parse_dump(&dump(&a, &g));
        let d2 = parse_dump(&dump(&b, &g));
        let layer = pick_layer(&d1, "com.pubg.krmobile").unwrap();
        let mut m = Merger::new();
        m.push(&d1, &layer, 300.0);
        let r = m.push(&d2, &layer, 700.0);
        assert!(r.gap);
        assert_eq!(m.gaps, 1);
        assert_eq!(r.frames.len(), 20);
        assert!(r.frames[0].t_ms > 100.0 && r.frames[0].t_ms < 1200.0);
    }

    fn frames_at(times: &[f64]) -> Vec<GameFrame> {
        times.iter().map(|&t| GameFrame { t_ms: t, presented: true, jank: "None".into() }).collect()
    }

    #[test]
    fn steady_ninety_fps() {
        let times: Vec<f64> = (0..180).map(|i| i as f64 * 1000.0 / 90.0).collect();
        let s = window_stats(&frames_at(&times), 0.0, 2000.0);
        assert!((s.fps - 90.0).abs() < 1.0, "{}", s.fps);
        assert!((s.avg_frame_ms - 11.11).abs() < 0.3, "{}", s.avg_frame_ms);
        assert_eq!((s.jank, s.big_jank), (0, 0));
    }

    #[test]
    fn one_long_frame_is_a_jank() {
        let mut times: Vec<f64> = (0..30).map(|i| i as f64 * 16.67).collect();
        let last = *times.last().unwrap();
        times.push(last + 100.0); // 100 ms: > 83.3 and > 2x the average
        times.push(last + 116.67);
        let (j, b) = count_jank(&times);
        assert_eq!((j, b), (1, 0));
        let mut times2: Vec<f64> = (0..30).map(|i| i as f64 * 16.67).collect();
        let l = *times2.last().unwrap();
        times2.push(l + 200.0);
        assert_eq!(count_jank(&times2), (0, 1));
    }

    #[test]
    fn dropped_frames_are_counted_not_timed() {
        let mut f = frames_at(&[0.0, 11.0, 22.0, 33.0]);
        f.push(GameFrame { t_ms: 40.0, presented: false, jank: "Dropped Frame".into() });
        let s = window_stats(&f, 0.0, 1000.0);
        assert_eq!(s.dropped, 1);
        assert!((s.fps - 4.0).abs() < 0.01);
    }

    #[test]
    fn foreground_package_is_read_from_the_activity_line() {
        let l = " topResumedActivity=ActivityRecord{109195335 u0 com.pubg.krmobile/com.epicgames.ue4.GameActivity t15498}";
        assert_eq!(package_from_top(l).as_deref(), Some("com.pubg.krmobile"));
        assert_eq!(package_from_top("nothing here"), None);
        assert_eq!(package_from_top(" x u0 bad pkg;rm/a"), None);
    }

    #[test]
    fn timestats_reads_the_layer_fps_and_skips_the_display_total() {
        let t = "totalFrames = 1273\nlayerName = b44e823 SurfaceView[com.pubg.krmobile/com.epicgames.ue4.GameActivity](BLAST)#15315\ntotalFrames = 1187\naverageFPS = 58.456\nlayerName = StatusBar#118\ntotalFrames = 7\naverageFPS = 1.740\nlayerName = none\ntotalFrames = 0\nlayerName = none\ntotalFrames = 0\n";
        let l = parse_timestats(t);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].total_frames, 1187);
        // the dump above carries a different #id than the FrameTimeline layer: the name without the id still matches
        let fps = ts_fps_for(&l, "TX - b44e823 SurfaceView[com.pubg.krmobile/com.epicgames.ue4.GameActivity](BLAST)#14084", "com.pubg.krmobile");
        assert!((fps.unwrap() - 58.456).abs() < 1e-9);
        assert_eq!(ts_fps_for(&l, "", "com.other.app"), None);
    }

    #[test]
    fn gpu_api_comes_from_the_package_section() {
        let d = "appPackageName = com.a\n createdGlesContext = 1\nappPackageName = com.b\n createdVulkanSwapchain = 1\n";
        assert_eq!(parse_gpu_api(d, "com.a"), Some("OpenGL ES"));
        assert_eq!(parse_gpu_api(d, "com.b"), Some("Vulkan"));
        assert_eq!(parse_gpu_api(d, "com.c"), None);
    }
}
