use std::fmt::Write as _;

use crate::alert::{day_path, days};
use crate::hw::{Hw, Sys};
use crate::procs::Apps;
use crate::state::Acc;
use crate::util::*;

const DAYS: usize = 14;
/// Below two hours on battery, one odd evening decides the average.
const MIN_S: f64 = 7200.0;
const PROFILES: [(&str, &str, &str); 3] =
    [("low-power", "economie", "Économie"), ("balanced", "equilibre", "Équilibré"), ("performance", "performance", "Performance")];

type Totals = [(f64, f64); 3];

/// Seconds and joules spent on battery in each profile, whatever the EPP.
fn totals(path: &str) -> Option<Totals> {
    let mut acc = Acc::default();
    acc.load(&mut Apps::default(), path, false);
    if acc.since == 0 {
        return None;
    }
    let mut out = Totals::default();
    for (i, m) in acc.modes.iter().enumerate() {
        let profile = m.split('/').next().unwrap_or("");
        if let Some(k) = PROFILES.iter().position(|p| p.0 == profile) {
            out[k].0 += acc.c[0].m_tsys[i];
            out[k].1 += acc.c[0].m_jsys[i];
        }
    }
    Some(out)
}

/// Seconds and average watts per profile over the last days; None when there is too little to tell.
fn recent(paths: &Paths) -> [Option<(f64, f64)>; 3] {
    let Some(now) = totals(&paths.state) else { return [None; 3] };
    let names = days(&paths.state_dir);
    let old = names
        .get(names.len().saturating_sub(DAYS))
        .and_then(|n| totals(&day_path(&paths.state_dir, n)))
        .unwrap_or_default();
    std::array::from_fn(|k| {
        let (t, j) = (now[k].0 - old[k].0, now[k].1 - old[k].1);
        (t >= MIN_S && j > 0.0).then(|| (t, j / t))
    })
}

/// `battrack modes [--brut]`: how long the charge lasts in each power profile.
pub fn modes(paths: &Paths, hw: &Hw, raw: bool) -> String {
    let w = recent(paths);
    let mut o = String::new();
    if raw {
        for (p, v) in PROFILES.iter().zip(w) {
            if let Some((_, w)) = v {
                let _ = writeln!(o, "{}\t{w:.2}", p.1);
            }
        }
        return o;
    }
    let mut s = Sys::default();
    hw.read_bat(&mut s);
    let Some(wh) = s.ewh else { return "pas de batterie\n".into() };
    let _ = writeln!(o, "charge actuelle : {wh:.1} Wh ({} %) · mesures des {DAYS} derniers jours sur batterie", s.pct);
    for (p, v) in PROFILES.iter().zip(w) {
        let _ = match v {
            Some((t, w)) => writeln!(o, "  {} {w:5.1} W   tient {}   ({:.0} h mesurées)", pad(p.2, 12), dur(wh / w * 3600.0), t / 3600.0),
            None => writeln!(o, "  {} pas assez de mesures (moins de 2 h)", pad(p.2, 12)),
        };
    }
    if let (Some((_, eco)), Some((_, eq))) = (w[0], w[1]) {
        let d = (wh / eco - wh / eq) * 3600.0;
        let _ = writeln!(o, "En Économie tu tiens {} de {} qu'en Équilibré.", dur(d.abs()), if d < 0.0 { "moins" } else { "plus" });
        o.push_str("Moyennes de ton usage réel, qui change d'un mode à l'autre : un ordre de grandeur.\n");
    }
    o
}
