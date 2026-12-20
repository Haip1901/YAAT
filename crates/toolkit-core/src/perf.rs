//! Hardware monitor. One long-lived `adb shell` runs a small loop that prints raw kernel files once a
//! second; this module turns each round into a [`Sample`]. Everything is read-only: only `/proc` and
//! `/sys` files and `top` are read, nothing on the phone is changed.
//!
//! What is available depends on the phone (SELinux and vendors hide some files), so every field that
//! can be missing is an `Option` and the UI simply hides what the phone does not give.

use crate::{
    adb::{is_safe_token, Adb},
    error::{Error, Result},
};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;
use tokio::{io::AsyncBufReadExt, sync::watch};

/// Shell loop. Files are read with shell built-ins (`g` prints `path:value` like `grep -H ''`, `st` and
/// `mem` filter lines like `grep`), so a round forks no process for them. Sections start with `#NAME`;
/// `#END` closes one round.
const SCRIPT: &str = r#"
g() { for f in "$@"; do [ -r "$f" ] || continue; while IFS= read -r l || [ -n "$l" ]; do echo "$f:$l"; done 2>/dev/null < "$f"; done; }
st() { while IFS= read -r l; do case "$l" in cpu*) echo "$l";; esac; done < /proc/stat; }
mem() { while IFS= read -r l; do case "$l" in MemTotal:*|MemAvailable:*|MemFree:*|Cached:*|SwapTotal:*|SwapFree:*|SwapCached:*) echo "$l";; esac; done < /proc/meminfo; }
i=0
while :; do
  echo '#T'; read up _ < /proc/uptime; echo $up
  echo '#STAT'; st
  echo '#MEM'; mem
  echo '#FREQ'; g /sys/devices/system/cpu/cpu[0-9]*/cpufreq/scaling_cur_freq
  echo '#GPU'; g /sys/class/kgsl/kgsl-3d0/gpuclk /sys/class/kgsl/kgsl-3d0/clock_mhz /sys/class/kgsl/kgsl-3d0/gpubusy /sys/class/kgsl/kgsl-3d0/devfreq/gpu_load /sys/class/kgsl/kgsl-3d0/gpu_busy_percentage /sys/class/kgsl/kgsl-3d0/devfreq/cur_freq /sys/kernel/ged/hal/current_freqency /sys/kernel/ged/hal/gpu_utilization /sys/class/devfreq/*mali*/cur_freq /sys/class/devfreq/*gpu*/cur_freq /sys/class/devfreq/*mali*/load /sys/kernel/gpu/gpu_busy /sys/kernel/gpu/gpu_clock /sdcard/Android/data/com.yaat.gpu/files/*
  echo '#BAT'; g /sys/class/power_supply/battery/capacity /sys/class/power_supply/battery/voltage_now /sys/class/power_supply/battery/current_now /sys/class/power_supply/battery/temp /sys/class/power_supply/battery/status
  echo '#THERM'; g /sys/class/thermal/thermal_zone*/type /sys/class/thermal/thermal_zone*/temp
  if [ $((i % @BAT_EVERY@)) -eq 0 ]; then echo '#DUMPBAT'; dumpsys battery 2>/dev/null | grep -E '^ *(level|voltage|temperature|status):'; fi
@TOP@  echo '#END'
  i=$((i+1)); sleep @SLEEP@ 2>/dev/null || sleep 1
done
"#;

/// Allowed sampling periods, in milliseconds (the UI offers fast / normal / slow / very slow).
pub const MIN_INTERVAL_MS: u64 = 250;
pub const MAX_INTERVAL_MS: u64 = 10_000;
pub const DEFAULT_INTERVAL_MS: u64 = 1000;

pub fn clamp_interval(ms: Option<u64>) -> u64 {
    ms.unwrap_or(DEFAULT_INTERVAL_MS).clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS)
}

/// The shell loop for a sampling period. `dumpsys battery` and `top` are expensive, so they run on a
/// fixed wall-clock cadence (about every 5 s and 3 s) however fast the loop spins. Fractional `sleep`
/// is missing on very old toolbox builds: the `|| sleep 1` fallback keeps the loop from spinning.
fn script(interval_ms: u64, with_top: bool) -> String {
    let ms = clamp_interval(Some(interval_ms));
    let every = |wall_ms: u64| (wall_ms / ms).max(1);
    SCRIPT
        .replace("@SLEEP@", &format!("{}.{:03}", ms / 1000, ms % 1000))
        .replace("@BAT_EVERY@", &every(5000).to_string())
        .replace(
            "@TOP@",
            &if with_top {
                format!("  if [ $((i % {})) -eq 0 ]; then echo '#TOP'; top -b -n 1 -m 40 2>/dev/null; fi\n", every(3000))
            } else {
                String::new()
            },
        )
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Core {
    /// 0..=100, 0 for an offline core.
    pub load: f32,
    pub khz: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub khz: Option<u64>,
    pub load: Option<f32>,
    /// kgsl `gpubusy` counters (busy, total) of the window just read. They are cleared by every read, so
    /// another monitor app reading at the same time leaves us a tiny or empty window: see `parse_round`.
    #[serde(skip)]
    window: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub level: Option<u32>,
    pub mv: Option<u32>,
    /// Watts; negative while discharging, positive while charging.
    pub power_w: Option<f32>,
    pub temp_c: Option<f32>,
    pub status: Option<String>,
    /// The user has set fixes (sign, x10, dual cell) for this phone.
    pub calibrated: bool,
    /// The fixes in force, so the UI can show them.
    pub fix: Option<BatteryFix>,
    /// Current in mA after the fixes: negative while discharging, positive while charging.
    pub current_ma: Option<f32>,
    /// Raw current from the helper (µA, vendor sign). Not sent to the UI; power is derived from it
    /// once voltage and charging status are known from whichever source provided them.
    #[serde(skip)]
    pub ua: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Temp {
    pub name: String,
    pub c: f32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TopProc {
    pub name: String,
    pub cpu: f32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    /// Phone uptime in seconds.
    pub up: f64,
    /// Whole-CPU load, 0..=100 (None on the very first round: needs two readings).
    pub cpu: Option<f32>,
    pub cores: Vec<Core>,
    pub mem_total_kb: u64,
    pub mem_avail_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
    pub swap_cached_kb: u64,
    pub gpu: Option<Gpu>,
    pub battery: Option<Battery>,
    pub temps: Vec<Temp>,
    /// Best guess of the SoC temperature out of `temps`.
    pub soc_c: Option<f32>,
    /// Present on every third round only.
    pub top: Option<Vec<TopProc>>,
}

/// Remembers the previous `/proc/stat` readings, load is the difference between two rounds.
#[derive(Default)]
pub struct State {
    prev: HashMap<String, (u64, u64)>,
    dumpbat: Option<Battery>,
    /// Latest block from the helper's BatteryManager loop (works where sysfs is blocked).
    helper_bat: Option<Battery>,
    /// Biggest `gpubusy` window seen and the last trustworthy GPU load.
    gpu_ref: f64,
    gpu_last: Option<f32>,
    /// The user's fixes for this phone's battery current.
    fix: BatteryFix,
    calibrated: bool,
}

fn kv_lines(sec: &[String]) -> Vec<(&str, &str)> {
    sec.iter().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim(), v.trim())).collect()
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `cpu` + `cpuN` lines: (name, total, idle).
fn parse_stat(sec: &[String]) -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for l in sec {
        let mut it = l.split_whitespace();
        let Some(name) = it.next() else { continue };
        if !name.starts_with("cpu") {
            continue;
        }
        let v: Vec<u64> = it.take(8).filter_map(|x| x.parse().ok()).collect();
        if v.len() < 4 {
            continue;
        }
        let idle = v[3] + v.get(4).copied().unwrap_or(0);
        out.push((name.to_string(), v.iter().sum(), idle));
    }
    out
}

fn parse_meminfo(sec: &[String]) -> HashMap<&str, u64> {
    let mut m = HashMap::new();
    for l in sec {
        if let Some((k, v)) = l.split_once(':') {
            if let Some(n) = v.split_whitespace().next().and_then(|n| n.parse().ok()) {
                m.insert(k.trim(), n);
            }
        }
    }
    m
}

fn parse_freqs(sec: &[String]) -> HashMap<usize, u64> {
    let mut m = HashMap::new();
    for (k, v) in kv_lines(sec) {
        // /sys/devices/system/cpu/cpu3/cpufreq/scaling_cur_freq
        let id = k.split('/').find_map(|p| p.strip_prefix("cpu").and_then(|n| n.parse::<usize>().ok()));
        if let (Some(id), Ok(f)) = (id, v.parse::<u64>()) {
            m.insert(id, f);
        }
    }
    m
}

fn parse_gpu(sec: &[String]) -> Option<Gpu> {
    let mut g = Gpu::default();
    for (k, v) in kv_lines(sec) {
        let first = v.split_whitespace().next().unwrap_or("");
        match base(k) {
            // Mali devfreq load looks like "45@600000000Hz", kgsl prints "12 %": the leading number is the percentage
            "gpu_busy_percentage" | "gpu_busy" | "gpu_load" | "load" => {
                let pct = first.split('@').next().and_then(|x| x.trim_end_matches('%').parse::<f32>().ok());
                g.load = g.load.or(pct.map(|p| p.clamp(0.0, 100.0)));
            }
            // gpuclk and devfreq cur_freq are in Hz, gpu_clock in kHz (or MHz on a few kernels)
            // kgsl `gpubusy` prints "<busy> <total>" counters for the last sampling window
            "gpubusy" => {
                let mut nums = v.split_whitespace().filter_map(|x| x.parse::<f64>().ok());
                if let (Some(busy), Some(total)) = (nums.next(), nums.next()) {
                    // "0 0" is not "idle": the counters reset on every read, so it means somebody read them
                    // an instant ago. `parse_round` decides whether the window is usable.
                    if g.load.is_none() {
                        g.window = Some((busy, total));
                        if total > 0.0 {
                            g.load = Some(((busy * 100.0 / total) as f32).clamp(0.0, 100.0));
                        }
                    }
                }
            }
            "clock_mhz" => {
                if let Ok(n) = first.parse::<f64>() {
                    g.khz = g.khz.or(Some((n * 1000.0) as u64));
                }
            }
            "gpuclk" | "cur_freq" => {
                if let Ok(n) = first.parse::<f64>() {
                    // MediaTek's Mali devfreq node (governor "dummy") always prints the 26 MHz crystal, not the
                    // GPU clock. No GPU runs at exactly 26 MHz, so treat it as "no reading".
                    if n != 26_000_000.0 {
                        g.khz = g.khz.or(Some((n / 1000.0) as u64));
                    }
                }
            }
            // MediaTek GED (root only): "<opp index> <kHz>", the index counts down from the fastest step
            "current_freqency" => {
                let mut nums = v.split_whitespace().filter_map(|x| x.parse::<u64>().ok());
                if let (Some(_opp), Some(khz)) = (nums.next(), nums.next()) {
                    g.khz = g.khz.or(Some(khz));
                }
            }
            // MediaTek GED (root only): "<busy %> <?> <idle %>"
            "gpu_utilization" => {
                if let Ok(p) = first.parse::<f32>() {
                    g.load = g.load.or(Some(p.clamp(0.0, 100.0)));
                }
            }
            "gpu_clock" => {
                if let Ok(n) = first.parse::<f64>() {
                    g.khz = g.khz.or(Some(if n < 10_000.0 { (n * 1000.0) as u64 } else { n as u64 }));
                }
            }
            _ => {}
        }
    }
    (g.khz.is_some() || g.load.is_some() || g.window.is_some()).then_some(g)
}

fn parse_battery(sec: &[String]) -> Option<Battery> {
    let mut b = Battery::default();
    let (mut ua, mut mv_raw): (Option<f64>, Option<f64>) = (None, None);
    for (k, v) in kv_lines(sec) {
        match base(k) {
            "capacity" => b.level = v.parse().ok(),
            "voltage_now" => mv_raw = v.parse().ok(),
            "current_now" => ua = v.parse().ok(),
            "temp" => b.temp_c = v.parse::<f32>().ok().map(|t| t / 10.0),
            "status" => b.status = Some(v.to_string()),
            _ => {}
        }
    }
    // voltage_now is in microvolts on practically every phone; guard against millivolts
    let volts = mv_raw.map(|v| if v > 100_000.0 { v / 1e6 } else { v / 1000.0 });
    b.mv = volts.map(|v| (v * 1000.0).round() as u32);
    b.ua = ua;
    if let Some(mv) = b.mv {
        b.power_w = power_w(mv, ua, &BatteryFix::default());
    }
    (b != Battery::default()).then_some(b)
}

/// How to read this phone's battery current. Vendors disagree on the sign, a few report the current
/// ten times too big or small, and dual-cell phones report one cell. The user sets these once per
/// phone; the charging status plays no part in the sign of the power.
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BatteryFix {
    /// Swap + and -.
    pub flip: bool,
    /// Multiplier on the current: 0.1 (divide by 10), 1 or 10.
    pub scale: f64,
    /// Two cells in series report one cell's current: double it.
    pub dual: bool,
}

impl Default for BatteryFix {
    fn default() -> Self {
        BatteryFix { flip: false, scale: 1.0, dual: false }
    }
}

impl BatteryFix {
    pub fn factor(&self) -> f64 {
        let scale = if self.scale.is_finite() && self.scale > 0.0 { self.scale } else { 1.0 };
        (if self.flip { -1.0 } else { 1.0 }) * scale * if self.dual { 2.0 } else { 1.0 }
    }
}

/// Current in amps from the raw reading: microamps on practically every phone, a few report milliamps.
fn amps(raw: f64) -> f64 {
    if raw.abs() < 20_000.0 { raw / 1000.0 } else { raw / 1e6 }
}

/// Current in mA after the user's fixes (negative while discharging once the sign is right).
fn current_ma(raw: f64, fix: &BatteryFix) -> f64 {
    amps(raw) * 1000.0 * fix.factor()
}

/// Watts = volts x corrected current. The sign is only the sign of the current.
fn power_w(mv: u32, ua: Option<f64>, fix: &BatteryFix) -> Option<f32> {
    let i = ua?;
    Some((mv as f64 / 1000.0 * amps(i) * fix.factor()) as f32)
}

/// One block of `key=value` lines printed by `Helper --battery` (BatteryManager API).
/// The raw current keeps the phone's own sign; the user's fixes are applied in `parse_round`.
pub fn parse_helper_battery(lines: &[String]) -> Option<Battery> {
    let mut b = Battery::default();
    let (mut ua, mut status, mut plugged) = (None::<f64>, None::<i32>, 0);
    for l in lines {
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = v.trim();
        match k {
            "level" => b.level = v.parse().ok(),
            "mv" => b.mv = v.parse().ok().filter(|m| *m > 0),
            "ua" => ua = v.parse().ok(),
            "temp" => b.temp_c = v.parse::<f32>().ok().filter(|t| *t > -1000.0).map(|t| t / 10.0),
            "status" => status = v.parse().ok(),
            "plugged" => plugged = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    let _ = plugged;
    // BatteryManager constants: 2 charging, 3 discharging, 4 not charging, 5 full
    b.status = status.map(|s| match s {
        2 => "Charging",
        5 => "Full",
        _ => "Discharging",
    }
    .to_string());
    b.ua = ua;
    if let (Some(mv), Some(_)) = (b.mv, ua) {
        b.power_w = power_w(mv, ua, &BatteryFix::default());
    }
    (b != Battery::default()).then_some(b)
}

/// `dumpsys battery` (level / voltage / temperature / status). No current, so no power; used to fill
/// whatever the sysfs files did not provide.
fn parse_dumpbat(sec: &[String]) -> Option<Battery> {
    let mut b = Battery::default();
    for l in sec {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.trim();
        match k.trim() {
            "level" => b.level = v.parse().ok(),
            "voltage" => b.mv = v.parse().ok(),
            "temperature" => b.temp_c = v.parse::<f32>().ok().map(|t| t / 10.0),
            // BatteryManager constants: 2 charging, 3 discharging, 4 not charging, 5 full
            "status" => {
                b.status = match v {
                    "2" => Some("Charging".to_string()),
                    "3" | "4" => Some("Discharging".to_string()),
                    "5" => Some("Full".to_string()),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    (b != Battery::default()).then_some(b)
}

fn norm_temp(raw: f32) -> f32 {
    if raw.abs() >= 1000.0 {
        raw / 1000.0
    } else if raw.abs() >= 200.0 {
        raw / 10.0
    } else {
        raw
    }
}

/// Pairs `thermal_zoneN/type` with `thermal_zoneN/temp`, dropping absurd values.
fn parse_thermal(sec: &[String]) -> Vec<Temp> {
    let mut types: HashMap<String, String> = HashMap::new();
    let mut temps: Vec<(String, f32)> = Vec::new();
    for (k, v) in kv_lines(sec) {
        let zone = k.split('/').find(|p| p.starts_with("thermal_zone")).unwrap_or("").to_string();
        match base(k) {
            "type" => {
                types.insert(zone, v.to_string());
            }
            "temp" => {
                if let Ok(t) = v.parse::<f32>() {
                    temps.push((zone, norm_temp(t)));
                }
            }
            _ => {}
        }
    }
    temps
        .into_iter()
        .filter(|(_, c)| (-20.0..=150.0).contains(c) && *c != 0.0)
        .map(|(z, c)| Temp { name: types.get(&z).cloned().unwrap_or(z), c })
        .collect()
}

/// Picks the zone that best describes the processor.
pub fn soc_temp(temps: &[Temp]) -> Option<f32> {
    const KEYS: [&str; 7] = ["cpu-0-0", "cpuss", "soc", "mtktscpu", "cpu", "tsens", "apc"];
    for k in KEYS {
        let hot = temps.iter().filter(|t| t.name.to_ascii_lowercase().contains(k)).map(|t| t.c).fold(f32::MIN, f32::max);
        if hot > f32::MIN {
            return Some(hot);
        }
    }
    None
}

/// toybox `top -b` output → processes sorted by CPU, busiest first.
pub fn parse_top(sec: &[String]) -> Vec<TopProc> {
    let Some(h) = sec.iter().position(|l| l.trim_start().starts_with("PID")) else { return Vec::new() };
    let header: Vec<&str> = sec[h].split_whitespace().collect();
    // Newer toybox prints "S[%CPU]" in one header cell but "S" and the value as two cells in the rows.
    let (cpu_i, shift) = if let Some(i) = header.iter().position(|c| c.contains("[%CPU]")) {
        (i + 1, 1)
    } else if let Some(i) = header.iter().position(|c| *c == "%CPU") {
        (i, 0)
    } else {
        return Vec::new();
    };
    let args_i = header.iter().position(|c| matches!(*c, "ARGS" | "NAME" | "COMMAND" | "CMD")).map(|i| i + shift);
    let Some(args_i) = args_i else { return Vec::new() };
    let mut out: Vec<TopProc> = Vec::new();
    for l in &sec[h + 1..] {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() <= args_i || t[0].parse::<u32>().is_err() {
            continue;
        }
        let Ok(cpu) = t[cpu_i].trim_end_matches('%').parse::<f32>() else { continue };
        let name = t[args_i].rsplit('/').next().unwrap_or(t[args_i]).to_string();
        // the `top` process itself and the adb shell are noise
        if name == "top" || name == "sh" {
            continue;
        }
        out.push(TopProc { name, cpu });
    }
    out.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(6);
    out
}

/// Splits the stream of one round into sections.
fn sections(lines: &[String]) -> HashMap<&str, Vec<String>> {
    let mut m: HashMap<&str, Vec<String>> = HashMap::new();
    let mut cur: Option<&str> = None;
    for l in lines {
        if let Some(name) = l.strip_prefix('#') {
            cur = Some(name.trim());
            m.entry(name.trim()).or_default();
        } else if let Some(c) = cur {
            m.get_mut(c).unwrap().push(l.clone());
        }
    }
    m
}

/// Turns the lines of one round into a [`Sample`]; `None` when the round is unusable.
pub fn parse_round(lines: &[String], st: &mut State) -> Option<Sample> {
    let sec = sections(lines);
    let up = sec.get("T")?.first()?.trim().parse::<f64>().ok()?;
    let mut s = Sample { up, ..Default::default() };

    // CPU load from the difference to the previous round
    let stat = parse_stat(sec.get("STAT").map(|v| v.as_slice()).unwrap_or(&[]));
    let freqs = parse_freqs(sec.get("FREQ").map(|v| v.as_slice()).unwrap_or(&[]));
    let mut loads: HashMap<String, f32> = HashMap::new();
    for (name, total, idle) in &stat {
        if let Some((pt, pi)) = st.prev.get(name) {
            let dt = total.saturating_sub(*pt);
            let di = idle.saturating_sub(*pi);
            if dt > 0 {
                loads.insert(name.clone(), (100.0 * (1.0 - di as f32 / dt as f32)).clamp(0.0, 100.0));
            }
        }
        st.prev.insert(name.clone(), (*total, *idle));
    }
    s.cpu = loads.get("cpu").copied();
    let n_cores = stat.iter().filter(|(n, _, _)| n != "cpu").count();
    s.cores = (0..n_cores)
        .map(|i| Core { load: loads.get(&format!("cpu{i}")).copied().unwrap_or(0.0), khz: freqs.get(&i).copied().unwrap_or(0) })
        .collect();

    let mem = parse_meminfo(sec.get("MEM").map(|v| v.as_slice()).unwrap_or(&[]));
    s.mem_total_kb = mem.get("MemTotal").copied().unwrap_or(0);
    s.mem_avail_kb = mem.get("MemAvailable").copied().or_else(|| mem.get("MemFree").copied()).unwrap_or(0);
    s.swap_total_kb = mem.get("SwapTotal").copied().unwrap_or(0);
    s.swap_free_kb = mem.get("SwapFree").copied().unwrap_or(0);
    s.swap_cached_kb = mem.get("SwapCached").copied().unwrap_or(0);

    s.gpu = parse_gpu(sec.get("GPU").map(|v| v.as_slice()).unwrap_or(&[]));
    if let Some(g) = s.gpu.as_mut() {
        // gpubusy is cleared by every read. A window far shorter than the usual one (or empty) was
        // chewed by another reader, so keep the previous load instead of showing 0% or a spike.
        let valid = match g.window {
            Some((_, total)) => {
                let ok = total > 0.0 && total >= 0.1 * st.gpu_ref;
                st.gpu_ref = st.gpu_ref.max(total);
                ok
            }
            None => true,
        };
        if valid {
            if g.load.is_some() {
                st.gpu_last = g.load;
            }
        } else {
            g.load = st.gpu_last;
        }
    }
    if let Some(d) = sec.get("DUMPBAT") {
        st.dumpbat = parse_dumpbat(d);
    }
    s.battery = parse_battery(sec.get("BAT").map(|v| v.as_slice()).unwrap_or(&[]));
    for d in [&st.helper_bat, &st.dumpbat].into_iter().flatten() {
        let b = s.battery.get_or_insert_with(Battery::default);
        b.power_w = b.power_w.or(d.power_w);
        b.ua = b.ua.or(d.ua);
        b.level = b.level.or(d.level);
        b.mv = b.mv.or(d.mv);
        b.temp_c = b.temp_c.or(d.temp_c);
        b.status = b.status.clone().or(d.status.clone());
    }
    // the helper's current can arrive without its own voltage/status (the broadcast is not always
    // readable there): combine it with the ones found by the other sources
    if let Some(b) = s.battery.as_mut() {
        b.calibrated = st.calibrated;
        b.fix = Some(st.fix);
        if let Some(ua) = b.ua {
            b.current_ma = Some(current_ma(ua, &st.fix) as f32);
            if let Some(w) = b.mv.and_then(|mv| power_w(mv, b.ua, &st.fix)) {
                b.power_w = Some(w);
            }
        }
    }
    s.temps = parse_thermal(sec.get("THERM").map(|v| v.as_slice()).unwrap_or(&[]));
    s.soc_c = soc_temp(&s.temps);
    if let Some(top) = sec.get("TOP") {
        s.top = Some(parse_top(top));
    }
    Some(s)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Calibration {
    /// 1: a positive raw current means charging; -1: the phone reports it the other way round.
    pub sign: i8,
    /// Median raw current seen, in mA (vendor sign).
    pub median_ma: f64,
    pub samples: usize,
}

/// Raw current in mA (vendor sign) whatever the unit the phone reports.
fn to_ma(raw: f64) -> f64 {
    if raw.abs() < 20_000.0 { raw } else { raw / 1000.0 }
}

/// Decides the sign convention from raw currents seen while the phone was in a known state.
/// Needs a real current: a near-zero one says nothing about direction.
pub fn calibrate_from(raw: &[f64], charging: bool) -> Result<Calibration> {
    let mut ma: Vec<f64> = raw.iter().copied().map(to_ma).collect();
    if ma.len() < 3 {
        return Err(Error::other("Không đọc được dòng điện của pin từ máy này (cần helper hoặc sysfs current_now)"));
    }
    ma.sort_by(|a, b| a.total_cmp(b));
    let median = ma[ma.len() / 2];
    if median.abs() < 50.0 {
        return Err(Error::other(format!(
            "Dòng điện quá nhỏ ({median:.0} mA) để biết chiều. Thử lại khi máy {}",
            if charging { "đang sạc bằng củ sạc thật, pin dưới 80%" } else { "đang xả: rút cáp, mở màn hình, chạy một app" }
        )));
    }
    // charging: a positive reading is Android's rule; discharging: a negative one is
    let normal = if charging { median > 0.0 } else { median < 0.0 };
    Ok(Calibration { sign: if normal { 1 } else { -1 }, median_ma: median, samples: ma.len() })
}

/// Measures about four seconds of battery current and works out the phone's sign convention.
/// `charging` is what the user says the phone is doing right now.
pub async fn calibrate(adb: &Adb, serial: &str, charging: bool) -> Result<Calibration> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let mut raw: Vec<f64> = Vec::new();
    if let Some((mut child, shared)) = spawn_helper_battery(adb, serial, 250).await {
        for _ in 0..14 {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Some(ua) = shared.lock().ok().and_then(|g| g.as_ref().and_then(|b| b.ua)) {
                raw.push(ua);
            }
        }
        let _ = child.kill().await;
    }
    if raw.len() < 3 {
        for _ in 0..5 {
            if let Ok(t) = adb.shell(serial, "cat /sys/class/power_supply/battery/current_now 2>/dev/null").await {
                if let Ok(x) = t.trim().parse::<f64>() {
                    raw.push(x);
                }
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    calibrate_from(&raw, charging)
}

/// Starts the helper's battery loop next to the shell loop. Best effort: without the helper (or when
/// it cannot start) the sysfs / `dumpsys` numbers are used and nothing else changes.
async fn spawn_helper_battery(adb: &Adb, serial: &str, interval_ms: u64) -> Option<(tokio::process::Child, std::sync::Arc<std::sync::Mutex<Option<Battery>>>)> {
    let remote = crate::helper::ensure_pushed(adb, serial).await.ok()?;
    let cmd = format!("CLASSPATH={remote} exec app_process /system/bin tk.Helper --battery {interval_ms} 2>/dev/null");
    let mut child = adb.spawn_piped(&["-s", serial, "exec-out", &cmd]).ok()?;
    let stdout = child.stdout.take()?;
    let shared = std::sync::Arc::new(std::sync::Mutex::new(None));
    let sink = shared.clone();
    tokio::spawn(async move {
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        let mut block: Vec<String> = Vec::new();
        while let Ok(Some(l)) = lines.next_line().await {
            let l = l.trim_end_matches('\r').to_string();
            if l == "#B" {
                if let Ok(mut g) = sink.lock() {
                    *g = parse_helper_battery(&block);
                }
                block.clear();
            } else {
                block.push(l);
            }
        }
    });
    Some((child, shared))
}

/// Streams samples until `cancel` flips. Ends with an error when the shell dies on its own.
pub async fn stream(adb: &Adb, serial: &str, interval_ms: u64, with_top: bool, fix: Option<BatteryFix>, mut on_sample: impl FnMut(Sample), mut cancel: watch::Receiver<bool>) -> Result<()> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let interval_ms = clamp_interval(Some(interval_ms));
    let mut child = adb.spawn_piped(&["-s", serial, "shell", &script(interval_ms, with_top)])?;
    let stdout = child.stdout.take().ok_or_else(|| Error::other("no stdout"))?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut st = State { fix: fix.unwrap_or_default(), calibrated: fix.is_some(), ..State::default() };
    let helper_bat = spawn_helper_battery(adb, serial, interval_ms).await;
    // optional GPU clock app (only when the user installed it from the GPU card)
    let gpu_app = crate::gpuapk::is_installed(adb, serial).await;
    if gpu_app {
        let _ = crate::gpuapk::start(adb, serial, interval_ms).await;
    }
    let mut last_ping = std::time::Instant::now();
    let mut round: Vec<String> = Vec::new();
    let mut cancelled = false;
    loop {
        tokio::select! {
            _ = cancel.changed() => { cancelled = true; break },
            line = lines.next_line() => match line {
                Ok(Some(l)) => {
                    let l = l.trim_end_matches('\r').to_string();
                    if l == "#END" {
                        if let Some((_, shared)) = &helper_bat {
                            st.helper_bat = shared.lock().ok().and_then(|g| g.clone());
                        }
                        if let Some(s) = parse_round(&round, &mut st) {
                            on_sample(s);
                        }
                        round.clear();
                        // the app's service ends ten minutes after the last start: renew it now and then
                        if gpu_app && last_ping.elapsed() > Duration::from_secs(240) {
                            let _ = crate::gpuapk::start(adb, serial, interval_ms).await;
                            last_ping = std::time::Instant::now();
                        }
                    } else if l == "#T" {
                        round.clear();
                        round.push(l);
                    } else if !round.is_empty() {
                        round.push(l);
                    }
                }
                _ => break,
            },
        }
    }
    let _ = child.kill().await;
    if let Some((mut hc, _)) = helper_bat {
        let _ = hc.kill().await;
    }
    if gpu_app {
        let _ = crate::gpuapk::stop(adb, serial).await;
    }
    if cancelled {
        Ok(())
    } else {
        Err(Error::other("Luồng đọc phần cứng đã dừng (máy ngắt kết nối hoặc chặn đọc)."))
    }
}

// ---------- static info (read once) ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cluster {
    pub cores: Vec<usize>,
    pub max_khz: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PerfInfo {
    pub soc: String,
    pub gpu_name: Option<String>,
    pub android: String,
    pub clusters: Vec<Cluster>,
}

/// Groups cores by their maximum frequency, little cores first: `2+3+2+1`.
pub fn clusters_from_max(max: &HashMap<usize, u64>) -> Vec<Cluster> {
    let mut by: std::collections::BTreeMap<u64, Vec<usize>> = Default::default();
    for (c, f) in max {
        by.entry(*f).or_default().push(*c);
    }
    by.into_iter()
        .map(|(max_khz, mut cores)| {
            cores.sort_unstable();
            Cluster { cores, max_khz }
        })
        .collect()
}

pub fn parse_info(text: &str) -> PerfInfo {
    let mut soc = String::new();
    let mut android = String::new();
    let mut gpu = None;
    let mut max: HashMap<usize, u64> = HashMap::new();
    let mut maxsec: Vec<String> = Vec::new();
    for l in text.lines() {
        let l = l.trim_end_matches('\r');
        if let Some(v) = l.strip_prefix("soc=") {
            if soc.is_empty() {
                soc = v.trim().to_string();
            }
        } else if let Some(v) = l.strip_prefix("android=") {
            android = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("gpu=") {
            let v = v.trim();
            // never a section header such as "-----------RE GLES (Ganesh)-----------"
            if !v.is_empty() && !v.starts_with('-') {
                gpu = Some(v.to_string());
            }
        } else if l.contains("cpuinfo_max_freq:") {
            maxsec.push(l.to_string());
        }
    }
    for (k, v) in kv_lines(&maxsec) {
        let id = k.split('/').find_map(|p| p.strip_prefix("cpu").and_then(|n| n.parse::<usize>().ok()));
        if let (Some(id), Ok(f)) = (id, v.parse::<u64>()) {
            max.insert(id, f);
        }
    }
    PerfInfo { soc, gpu_name: gpu, android, clusters: clusters_from_max(&max) }
}

const INFO_CMD: &str = "echo soc=$(getprop ro.soc.model); echo soc=$(getprop ro.board.platform); echo soc=$(getprop ro.hardware); \
echo android=$(getprop ro.build.version.release); \
echo gpu=$(dumpsys SurfaceFlinger 2>/dev/null | grep -m1 -E '^ *GLES: ' | sed 's/^[^:]*: *//' | cut -d, -f2); \
grep -H '' /sys/devices/system/cpu/cpu[0-9]*/cpufreq/cpuinfo_max_freq 2>/dev/null";

pub async fn info(adb: &Adb, serial: &str) -> Result<PerfInfo> {
    if !is_safe_token(serial) {
        return Err(Error::other("Serial thiết bị không hợp lệ"));
    }
    let text = adb.shell(serial, INFO_CMD).await?;
    Ok(parse_info(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.lines().map(|l| l.to_string()).collect()
    }

    const ROUND1: &str = "#T
1234.50
#STAT
cpu  1000 0 500 8000 100 0 0 0 0 0
cpu0 500 0 250 4000 50 0 0 0 0 0
cpu1 500 0 250 4000 50 0 0 0 0 0
#MEM
MemTotal:       15000000 kB
MemFree:         1000000 kB
MemAvailable:    4000000 kB
Cached:          3000000 kB
SwapCached:        17000 kB
SwapTotal:       8000000 kB
SwapFree:        4500000 kB
#FREQ
/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq:2035200
/sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq:2707200
#GPU
/sys/class/kgsl/kgsl-3d0/gpuclk:305000000
/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage:12 %
#BAT
/sys/class/power_supply/battery/capacity:89
/sys/class/power_supply/battery/voltage_now:4190000
/sys/class/power_supply/battery/current_now:-358000
/sys/class/power_supply/battery/temp:304
/sys/class/power_supply/battery/status:Discharging
#THERM
/sys/class/thermal/thermal_zone0/type:cpu-0-0-0
/sys/class/thermal/thermal_zone1/type:battery
/sys/class/thermal/thermal_zone0/temp:35600
/sys/class/thermal/thermal_zone1/temp:30400
#TOP
Tasks: 805 total,   1 running
  Mem:  14G total
 800%cpu  50%user
  PID USER         PR  NI VIRT  RES  SHR S[%CPU] %MEM     TIME+ ARGS
 1234 system       18  -2 1.1G 200M 100M S  31.4 2.3   1:02.33 system_server
 4321 u0_a120      10 -10 2.0G 300M 100M S  30.0 1.0   0:10.00 com.android.screenshot
 5555 root         20   0 9.0M 3.0M 2.0M R   2.0 0.1   0:00.01 top
 6000 root         20   0 9.0M 3.0M 2.0M S  27.0 0.1   0:00.01 /system/bin/surfaceflinger
#END";

    #[test]
    fn first_round_has_no_load_but_everything_else() {
        let mut st = State::default();
        let s = parse_round(&v(ROUND1), &mut st).unwrap();
        assert_eq!(s.up, 1234.5);
        assert_eq!(s.cpu, None);
        assert_eq!(s.cores.len(), 2);
        assert_eq!(s.cores[0].khz, 2035200);
        assert_eq!(s.mem_total_kb, 15_000_000);
        assert_eq!(s.mem_avail_kb, 4_000_000);
        assert_eq!(s.swap_cached_kb, 17_000);
        let g = s.gpu.unwrap();
        assert_eq!(g.khz, Some(305_000));
        assert_eq!(g.load, Some(12.0));
        let b = s.battery.unwrap();
        assert_eq!((b.level, b.mv, b.temp_c), (Some(89), Some(4190), Some(30.4)));
        // 4.19 V * 0.358 A, negative because it is discharging
        assert!((b.power_w.unwrap() + 1.50).abs() < 0.01);
        assert_eq!(s.soc_c, Some(35.6));
        assert_eq!(s.temps.len(), 2);
        let top = s.top.unwrap();
        assert_eq!(top[0], TopProc { name: "system_server".into(), cpu: 31.4 });
        assert_eq!(top[1].name, "com.android.screenshot");
        assert_eq!(top[2].name, "surfaceflinger");
        assert!(top.iter().all(|t| t.name != "top"));
    }

    #[test]
    fn load_is_computed_from_two_rounds() {
        let mut st = State::default();
        parse_round(&v(ROUND1), &mut st).unwrap();
        let round2 = ROUND1
            .replace("cpu  1000 0 500 8000 100", "cpu  1400 0 700 8400 100")
            .replace("cpu0 500 0 250 4000 50", "cpu0 700 0 350 4100 50")
            .replace("cpu1 500 0 250 4000 50", "cpu1 700 0 350 4300 50");
        let s = parse_round(&v(&round2), &mut st).unwrap();
        // cpu: total +1000, idle +400 -> 60 %
        assert!((s.cpu.unwrap() - 60.0).abs() < 0.01);
        // cpu0: total +450 (200+100+100 ... ) idle +100
        assert!((s.cores[0].load - 75.0).abs() < 0.01 && (s.cores[1].load - 50.0).abs() < 0.01);
    }

    #[test]
    fn old_toybox_top_header_and_garbage() {
        let t = v("Tasks: 1
  PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+ ARGS
  10 root 20 0 1M 1M 1M S 55.5 0.1 0:01.00 /system/bin/foo --bar
  xx not a row
  11 root 20 0 1M 1M 1M R 10.0 0.1 0:01.00 bar");
        let top = parse_top(&t);
        assert_eq!(top.len(), 2);
        assert_eq!(top[0], TopProc { name: "foo".into(), cpu: 55.5 });
        assert!(parse_top(&v("nothing here")).is_empty());
    }

    #[test]
    fn battery_variants() {
        // milliamp kernels, charging
        let b = parse_battery(&v("/sys/class/power_supply/battery/voltage_now:4000000\n/sys/class/power_supply/battery/current_now:2500\n/sys/class/power_supply/battery/status:Charging")).unwrap();
        assert!((b.power_w.unwrap() - 10.0).abs() < 0.01);
        // nothing readable -> None
        assert!(parse_battery(&[]).is_none());
    }

    #[test]
    fn gpu_kgsl_counters_and_battery_fallback() {
        let g = parse_gpu(&v("/sys/class/kgsl/kgsl-3d0/gpubusy:  250 1000\n/sys/class/kgsl/kgsl-3d0/clock_mhz:680")).unwrap();
        assert_eq!(g.load, Some(25.0));
        assert_eq!(g.khz, Some(680_000));
        let g = parse_gpu(&v("/sys/class/kgsl/kgsl-3d0/devfreq/gpu_load:7")).unwrap();
        assert_eq!(g.load, Some(7.0));

        // no readable sysfs battery files: the dumpsys values fill in
        let round = "#T\n10.0\n#BAT\n#DUMPBAT\n  status: 3\n  level: 76\n  voltage: 4100\n  temperature: 312\n#END";
        let mut st = State::default();
        let s = parse_round(&v(round), &mut st).unwrap();
        let b = s.battery.unwrap();
        assert_eq!((b.level, b.mv, b.temp_c, b.power_w), (Some(76), Some(4100), Some(31.2), None));
        assert_eq!(b.status.as_deref(), Some("Discharging"));
        // the next round has no DUMPBAT section but keeps the last values
        let s2 = parse_round(&v("#T\n11.0\n#BAT\n#END"), &mut st).unwrap();
        assert_eq!(s2.battery.unwrap().level, Some(76));
    }

    fn gpu_round(window: &str, st: &mut State) -> Option<f32> {
        let r = v(&format!("#T\n10.0\n#STAT\ncpu  1 0 1 8 0 0 0 0\n#GPU\n/sys/class/kgsl/kgsl-3d0/gpubusy:{window}\n#END"));
        parse_round(&r, st).unwrap().gpu.and_then(|g| g.load)
    }

    #[test]
    fn gpubusy_cleared_by_another_reader_keeps_previous_load() {
        let mut st = State::default();
        let first = gpu_round("  17300 1000242", &mut st).unwrap();
        assert!((first - 1.73).abs() < 0.01);
        let first = Some(first);
        // "0 0": somebody else read the counters an instant ago, so keep the last good value
        assert_eq!(gpu_round("      0       0", &mut st), first);
        // a sliver of a window (a few ms) would give a wild percentage
        assert_eq!(gpu_round("    3000    3000", &mut st), first);
        // a normal window is used again
        assert!((gpu_round(" 656012 1007921", &mut st).unwrap() - 65.09).abs() < 0.01);
        // nothing good seen yet: the card exists but has no number
        let mut fresh = State::default();
        assert_eq!(gpu_round("0 0", &mut fresh), None);
    }

    #[test]
    fn script_interval_and_clamp() {
        let sc = script(500, true);
        assert!(sc.contains("sleep 0.500 2>/dev/null || sleep 1"));
        assert!(sc.contains("% 10)") && sc.contains("% 6)")); // dumpsys every 5 s, top every 3 s
        assert!(script(2000, true).contains("sleep 2.000"));
        let open = |t: &str| t.contains("@SLEEP@") || t.contains("@BAT_EVERY@") || t.contains("@TOP@");
        assert!(!open(&script(1000, true)));
        // the recording does not show the process list, so it asks for the loop without `top`
        assert!(script(1000, true).contains("#TOP"));
        let no_top = script(1000, false);
        assert!(!no_top.contains("#TOP") && !no_top.contains("top -b") && !open(&no_top));
        assert!(no_top.contains("echo '#END'"));
        assert_eq!(clamp_interval(Some(5)), MIN_INTERVAL_MS);
        assert_eq!(clamp_interval(Some(10_000_000)), MAX_INTERVAL_MS);
        assert_eq!(clamp_interval(None), DEFAULT_INTERVAL_MS);
    }

    #[test]
    fn power_sign_is_the_current_sign_only() {
        let plain = BatteryFix::default();
        // the status is not an input any more: negative raw is negative, positive raw is positive
        assert!((power_w(4000, Some(-500_000.0), &plain).unwrap() + 2.0).abs() < 0.001);
        assert!((power_w(4000, Some(500_000.0), &plain).unwrap() - 2.0).abs() < 0.001);
        // flip: a phone that reports positive while discharging
        let flip = BatteryFix { flip: true, ..plain };
        assert!((power_w(4000, Some(500_000.0), &flip).unwrap() + 2.0).abs() < 0.001);
        // /10 and x10 on the current, dual cell x2, all together
        assert!((power_w(4000, Some(500_000.0), &BatteryFix { scale: 10.0, ..plain }).unwrap() - 20.0).abs() < 0.001);
        assert!((power_w(4000, Some(500_000.0), &BatteryFix { scale: 0.1, ..plain }).unwrap() - 0.2).abs() < 0.001);
        assert!((power_w(4000, Some(500_000.0), &BatteryFix { dual: true, ..plain }).unwrap() - 4.0).abs() < 0.001);
        let all = BatteryFix { flip: true, scale: 10.0, dual: true };
        assert!((power_w(4000, Some(500_000.0), &all).unwrap() + 40.0).abs() < 0.001);
        // a broken scale falls back to 1
        assert!((BatteryFix { scale: 0.0, ..plain }.factor() - 1.0).abs() < 1e-9);
        // the mA shown to the user follows the same factor
        assert!((current_ma(-1_324_000.0, &plain) + 1324.0).abs() < 0.01);
        assert!((current_ma(-132_400.0, &BatteryFix { scale: 10.0, ..plain }) + 1324.0).abs() < 0.01);
        // milliamps instead of microamps
        assert!((current_ma(-417.0, &plain) + 417.0).abs() < 0.01);
    }

    #[test]
    fn calibration_from_known_state() {
        // Android's convention: negative while discharging
        let c = calibrate_from(&[-410_000.0, -420_000.0, -405_000.0, -430_000.0], false).unwrap();
        assert_eq!((c.sign, c.samples), (1, 4));
        // inverted phone: positive while discharging
        assert_eq!(calibrate_from(&[410_000.0, 420_000.0, 400_000.0], false).unwrap().sign, -1);
        // charging with a real charger
        assert_eq!(calibrate_from(&[1_900_000.0, 2_000_000.0, 2_100_000.0], true).unwrap().sign, 1);
        assert_eq!(calibrate_from(&[-1_900_000.0, -2_000_000.0, -2_100_000.0], true).unwrap().sign, -1);
        // milliamps instead of microamps
        assert_eq!(calibrate_from(&[-410.0, -420.0, -400.0], false).unwrap().sign, 1);
        // an outlier does not decide: the median does
        assert_eq!(calibrate_from(&[-400_000.0, -410_000.0, 900_000.0, -405_000.0, -415_000.0], false).unwrap().sign, 1);
        // too small to say anything / too few samples
        assert!(calibrate_from(&[-10.0, 12.0, -8.0], false).is_err()); // a few mA: no direction to speak of
        assert!(calibrate_from(&[-400_000.0], false).is_err());
    }

    #[test]
    fn fixes_reach_the_samples() {
        let r = v("#T\n10.0\n#STAT\ncpu  1 0 1 8 0 0 0 0\n#DUMPBAT\nlevel: 54\nvoltage: 4000\nstatus: 3\n#END");
        let mut inverted = State { fix: BatteryFix { flip: true, ..BatteryFix::default() }, calibrated: true, helper_bat: parse_helper_battery(&v("ua=500000\nstatus=3")), ..State::default() };
        let b = parse_round(&r, &mut inverted).unwrap().battery.unwrap();
        assert!(b.calibrated);
        assert!((b.power_w.unwrap() + 2.0).abs() < 0.01, "{:?}", b.power_w);
        assert!((b.current_ma.unwrap() + 500.0).abs() < 0.01);
        // the status is a separate fact: still reported as sent by the phone
        assert_eq!(b.status.as_deref(), Some("Discharging"));
    }

    #[test]
    fn helper_current_without_voltage_uses_other_sources() {
        // what a Xiaomi 14 Ultra printed: only ua + level, no voltage/status
        let h = parse_helper_battery(&v("ua=-417000\nlevel=54")).unwrap();
        assert_eq!(h.power_w, None);
        let mut st = State::default();
        st.helper_bat = Some(h);
        let r = v("#T\n10.0\n#STAT\ncpu  1 0 1 8 0 0 0 0\n#DUMPBAT\nlevel: 54\nvoltage: 3950\nstatus: 2\n#END");
        let s = parse_round(&r, &mut st).unwrap();
        let w = s.battery.unwrap().power_w.unwrap();
        assert!((w + 1.647).abs() < 0.01, "{w}"); // the phone reports -417 mA: shown as reported
    }

    #[test]
    fn helper_battery_block() {
        let d = v("level=83\nmv=4012\nua=-1250000\ntemp=312\nstatus=3\nplugged=0");
        let b = parse_helper_battery(&d).unwrap();
        assert_eq!((b.level, b.mv, b.temp_c), (Some(83), Some(4012), Some(31.2)));
        assert_eq!(b.status.as_deref(), Some("Discharging"));
        assert!((b.power_w.unwrap() + 5.015).abs() < 0.01, "{:?}", b.power_w);
        // some phones report a positive current while discharging: direction comes from the status
        let b = parse_helper_battery(&v("mv=4000\nua=2000000\nstatus=2\nplugged=1")).unwrap();
        assert!((b.power_w.unwrap() - 8.0).abs() < 0.01);
        // helper numbers fill what sysfs lacks
        let mut st = State::default();
        st.helper_bat = Some(b);
        let s = parse_round(&v("#T\n10.0\n#STAT\ncpu  1 0 1 8 0 0 0 0\n#END"), &mut st).unwrap();
        assert_eq!(s.battery.unwrap().mv, Some(4000));
    }

    #[test]
    fn gpu_variants() {
        let g = parse_gpu(&v("/sys/class/devfreq/13000000.mali/cur_freq:700000000\n/sys/class/devfreq/13000000.mali/load:45@700000000Hz")).unwrap();
        assert_eq!(g.khz, Some(700_000));
        assert_eq!(g.load, Some(45.0));
        assert!(parse_gpu(&[]).is_none());
    }

    #[test]
    fn thermal_units_and_soc_choice() {
        let t = parse_thermal(&v("/sys/class/thermal/thermal_zone0/type:mtktscpu\n/sys/class/thermal/thermal_zone0/temp:41500\n/sys/class/thermal/thermal_zone1/type:bogus\n/sys/class/thermal/thermal_zone1/temp:-274000\n/sys/class/thermal/thermal_zone2/type:cpuss-1\n/sys/class/thermal/thermal_zone2/temp:38"));
        assert_eq!(t.len(), 2, "absurd value dropped");
        // `cpuss` comes before `mtktscpu` in the preference list
        assert_eq!(soc_temp(&t), Some(38.0));
    }

    #[test]
    fn static_info_and_clusters() {
        let i = parse_info(
            "soc=SM8650\nsoc=pineapple\nsoc=qcom\nandroid=15\ngpu= Adreno (TM) 750\n\
             /sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq:2265600\n\
             /sys/devices/system/cpu/cpu1/cpufreq/cpuinfo_max_freq:2265600\n\
             /sys/devices/system/cpu/cpu2/cpufreq/cpuinfo_max_freq:2707200\n\
             /sys/devices/system/cpu/cpu7/cpufreq/cpuinfo_max_freq:3300000\n",
        );
        assert_eq!(i.soc, "SM8650");
        assert_eq!(i.gpu_name.as_deref(), Some("Adreno (TM) 750"));
        assert_eq!(i.clusters.len(), 3);
        assert_eq!(i.clusters[0].cores, vec![0, 1]);
        assert_eq!(i.clusters[2].max_khz, 3_300_000);
    }

    // Real values read on a Dimensity 8300 (mt6897) while a game was running
    #[test]
    fn mediatek_ged_clock_and_load() {
        let g = parse_gpu(&v(
            "/sys/kernel/ged/hal/current_freqency:64 265000\n\
             /sys/kernel/ged/hal/gpu_utilization:98 0 2\n\
             /sys/class/devfreq/13000000.mali/cur_freq:26000000",
        ))
        .unwrap();
        assert_eq!(g.khz, Some(265_000));
        assert_eq!(g.load, Some(98.0));
    }

    #[test]
    fn mali_devfreq_crystal_value_is_not_a_clock() {
        // Without root the GED files are unreadable and only the fake 26 MHz remains: no reading at all
        assert!(parse_gpu(&v("/sys/class/devfreq/13000000.mali/cur_freq:26000000")).is_none());
    }

    #[test]
    fn gpu_name_skips_section_header() {
        assert_eq!(parse_info("gpu=-----------RE GLES (Ganesh)-----------\n").gpu_name, None);
        assert_eq!(parse_info("gpu= Mali-G615 MC6\n").gpu_name.as_deref(), Some("Mali-G615 MC6"));
    }

    #[test]
    fn zero_current_is_zero_watts() {
        // the helper now prints ua=0 (idle, or full on the charger) instead of dropping it
        let b = parse_helper_battery(&v("mv=4000\nua=0\nstatus=3")).unwrap();
        assert_eq!(b.ua, Some(0.0));
        assert_eq!(b.power_w, Some(0.0));
        // a phone that reports nothing keeps "no power"
        assert_eq!(parse_helper_battery(&v("mv=4000\nstatus=3")).unwrap().power_w, None);
    }
}
