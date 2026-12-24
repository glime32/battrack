use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

use crate::procs::Apps;
use crate::state::Acc;
use crate::util::*;

const DAY_MIN_S: f64 = 1800.0;
const WEEK_MIN_S: f64 = 3600.0;
pub const FACTOR: f64 = 2.0;
/// % of one core above the average: below that, doubling costs next to nothing.
pub const EXCESS: f64 = 8.0;

/// Cumulative battery counters at one moment.
struct Snap {
    t: f64,
    busy: HashMap<String, f64>,
}

struct Alert {
    app: String,
    now: f64,
    usual: f64,
}

fn snap(acc: &Acc, apps: &Apps, hz: f64) -> Snap {
    let busy = apps.list.iter().map(|a| (a.name.clone(), a.cpu[0] as f64 / hz + a.gpu[0] + a.vid[0])).collect();
    Snap { t: acc.c[0].t, busy }
}

fn load(path: &str, hz: f64) -> Option<Snap> {
    let mut acc = Acc::default();
    let mut apps = Apps::default();
    acc.load(&mut apps, path, false);
    (acc.since != 0).then(|| snap(&acc, &apps, hz))
}

/// What ran between `morning` and `now`, against what ran between `week` and `morning`.
fn compare(week: &Snap, morning: &Snap, now: &Snap, factor: f64, excess: f64) -> Vec<Alert> {
    let day_t = now.t - morning.t;
    let week_t = morning.t - week.t;
    if day_t < DAY_MIN_S || week_t < WEEK_MIN_S {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (app, &total) in &now.busy {
        // [courts], kernel threads and the like are nothing the user can close
        if app.starts_with('[') {
            continue;
        }
        let at = |s: &Snap| s.busy.get(app).copied().unwrap_or(0.0);
        let before = at(morning) - at(week);
        if before <= 0.0 {
            continue;
        }
        let usual = 100.0 * before / week_t;
        let today = 100.0 * (total - at(morning)) / day_t;
        if today >= usual * factor && today - usual >= excess {
            out.push(Alert { app: app.clone(), now: today, usual });
        }
    }
    out.sort_by(|a, b| (b.now - b.usual).total_cmp(&(a.now - a.usual)));
    out
}

pub fn days(state_dir: &str) -> Vec<String> {
    let mut v = dir_names(&format!("{state_dir}/jours"));
    v.retain(|n| n.ends_with(".tsv"));
    v
}

pub fn day_path(state_dir: &str, name: &str) -> String {
    format!("{state_dir}/jours/{name}")
}

fn today() -> String {
    let tm = local(unix_now());
    format!("{:04}-{:02}-{:02}", tm.year, tm.mon, tm.mday)
}

/// Daemon side: one notification per app and per day, remembered in alertes.tsv.
pub fn watch(acc: &Acc, apps: &Apps, paths: &Paths, hz: f64) {
    let names = days(&paths.state_dir);
    let day = today();
    let Some(i) = names.iter().position(|n| n.strip_suffix(".tsv") == Some(&day)) else { return };
    let Some(week) = names.get(i.saturating_sub(7)) else { return };
    let (Some(week), Some(morning)) = (load(&day_path(&paths.state_dir, week), hz), load(&day_path(&paths.state_dir, &names[i]), hz)) else {
        return;
    };
    let log = format!("{}/alertes.tsv", paths.state_dir);
    let done = std::fs::read_to_string(&log).unwrap_or_default();
    for a in compare(&week, &morning, &snap(acc, apps, hz), FACTOR, EXCESS) {
        let key = format!("{day}\t{}\t", a.app);
        if done.lines().any(|l| l.starts_with(&key)) {
            continue;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            let _ = writeln!(f, "{key}{:.1}\t{:.1}", a.now, a.usual);
        }
        notify(&a);
    }
}

fn notify(a: &Alert) {
    let title = format!("{} consomme plus que d'habitude", a.app);
    let body = format!("{:.0} % d'un cœur aujourd'hui sur batterie, {:.0} % d'habitude", a.now, a.usual);
    let _ = Command::new("notify-send")
        .args(["-a", "battrack", "-i", "battery", "-u", "low", "--", &title, &body])
        .stderr(Stdio::null())
        .status();
}

/// `battrack alertes`: what the rule would have said on the days already recorded.
/// Days are judged whole, so a burst that faded before midnight is not counted.
pub fn replay(paths: &Paths, hz: f64, factor: f64, excess: f64) -> String {
    let mut names = days(&paths.state_dir);
    let mut snaps: Vec<Snap> = Vec::new();
    names.retain(|n| load(&day_path(&paths.state_dir, n), hz).map(|s| snaps.push(s)).is_some());
    if let Some(s) = load(&paths.state, hz) {
        snaps.push(s);
    }
    let mut o = format!("seuil : {factor} fois la moyenne et {excess} points d'un cœur en plus\n");
    let (mut judged, mut total) = (0, 0);
    let first = snaps.len().saturating_sub(15).max(1);
    for i in first..snaps.len().saturating_sub(1) {
        let (week, morning, end) = (&snaps[i.saturating_sub(7)], &snaps[i], &snaps[i + 1]);
        let found = compare(week, morning, end, factor, excess);
        judged += 1;
        total += found.len();
        o.push_str(&format!("{}  {:.1} h sur batterie", names[i].trim_end_matches(".tsv"), (end.t - morning.t) / 3600.0));
        for a in found {
            o.push_str(&format!(" · {} {:.0} % (d'habitude {:.0} %)", a.app, a.now, a.usual));
        }
        o.push('\n');
    }
    o.push_str(&format!("{total} alerte(s) en {judged} jour(s)\n"));
    o
}
